use std::time::Duration;

use anyhow::{ensure, Context, Result};

use super::{be16, Mouse, REPROG_CONTROLS};
use crate::transport::Transport;

const THUMB_WHEEL: u16 = 0x2150;
const DIVERT: u8 = 0x01;
const RAW_XY: u8 = 0x10;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum InputEvent {
    Buttons([u16; 4]),
    Movement(i16, i16),
    Wheel { delta: i32, phase: u8 },
}

pub struct Capture {
    button_feature: Option<u8>,
    wheel_feature: Option<u8>,
    pub buttons: Vec<(u16, u16)>,
    pub wheel: bool,
    wheel_direction: i32,
    wheel_resolution: (i64, i64),
    saved_buttons: Vec<(u16, u8, u8)>,
    saved_wheel: Option<[u8; 2]>,
}

impl Capture {
    pub fn discover<T: Transport>(mouse: &mut Mouse<T>) -> Result<Self> {
        let button_feature = mouse.session.lookup(REPROG_CONTROLS)?;
        let buttons = match button_feature {
            Some(feature) => mouse.button_capabilities(feature)?,
            None => Vec::new(),
        };
        let wheel_feature = mouse.session.lookup(THUMB_WHEEL)?;
        Ok(Self {
            button_feature,
            wheel_feature,
            buttons,
            wheel: wheel_feature.is_some(),
            wheel_direction: 1,
            wheel_resolution: (1, 120),
            saved_buttons: Vec::new(),
            saved_wheel: None,
        })
    }

    pub fn apply<T: Transport>(
        &mut self,
        mouse: &mut Mouse<T>,
        buttons: &[(u16, bool)],
        wheel: bool,
    ) -> Result<()> {
        let mut features = Vec::new();
        if let Some(feature) = self.button_feature.filter(|_| !buttons.is_empty()) {
            features.push(feature);
            for &(cid, gestures) in buttons {
                let raw_capable = self
                    .buttons
                    .iter()
                    .any(|&(id, flags)| id == cid && flags & 0x100 != 0);
                let mask = DIVERT | if raw_capable { RAW_XY } else { 0 };
                let old = mouse.reporting(feature, cid)? & mask;
                let flags = DIVERT | if gestures { RAW_XY } else { 0 };
                if old != flags {
                    self.saved_buttons.push((cid, mask, old));
                    mouse.set_reporting(feature, cid, mask, flags)?;
                }
            }
        }
        if let Some(feature) = self.wheel_feature.filter(|_| wheel) {
            features.push(feature);
            let info = mouse.session.call(feature, 0, &[])?;
            let info = info.payload(5)?;
            self.wheel_direction = if info[4] & 1 == 0 { -1 } else { 1 };
            self.wheel_resolution = (
                i64::from(be16(info)).max(1),
                i64::from(be16(&info[2..])).max(1),
            );
            let data = wheel_settings(mouse, feature)?;
            if data[0] == 0 {
                self.saved_wheel = Some(data);
                set_wheel_settings(mouse, feature, [1, data[1]])?;
            }
        }
        mouse.session.subscribe(&features);
        Ok(())
    }

    pub fn restore<T: Transport>(&mut self, mouse: &mut Mouse<T>) -> Result<()> {
        mouse.session.subscribe(&[]);
        let mut error = None;
        if let Some(feature) = self.button_feature {
            self.saved_buttons.retain(|&(cid, mask, flags)| {
                match mouse.set_reporting(feature, cid, mask, flags) {
                    Ok(()) => false,
                    Err(cause) => {
                        error = Some(cause);
                        true
                    }
                }
            });
        }
        if let (Some(feature), Some(saved)) = (self.wheel_feature, self.saved_wheel) {
            match set_wheel_settings(mouse, feature, saved) {
                Ok(()) => self.saved_wheel = None,
                Err(cause) => error = Some(cause),
            }
        }
        match error {
            Some(error) => Err(error).context("Ripristino dei controlli HID++ da completare"),
            None => Ok(()),
        }
    }

    pub fn needs_restore(&self) -> bool {
        !self.saved_buttons.is_empty() || self.saved_wheel.is_some()
    }

    pub fn native_scroll_delta(&self, delta: i32) -> i32 {
        let (native, diverted) = self.wheel_resolution;
        (i64::from(delta) * native * 120 / diverted).clamp(-1200, 1200) as i32
    }

    pub fn read<T: Transport>(
        &self,
        mouse: &mut Mouse<T>,
        timeout: Duration,
    ) -> Result<Option<InputEvent>> {
        let Some(report) = mouse.session.next_event(timeout)? else {
            return Ok(None);
        };
        let function = report.address >> 4;
        let event = match (Some(report.feature) == self.button_feature, function) {
            (true, 0) => {
                let bytes = report.payload(8)?;
                InputEvent::Buttons(std::array::from_fn(|index| be16(&bytes[index * 2..])))
            }
            (true, 1) => {
                let data = report.payload(4)?;
                InputEvent::Movement(signed(data), signed(&data[2..]))
            }
            (false, 0) if Some(report.feature) == self.wheel_feature => {
                let data = report.payload(5)?;
                InputEvent::Wheel {
                    delta: i32::from(signed(data)) * self.wheel_direction,
                    phase: data[4],
                }
            }
            _ => return Ok(None),
        };
        Ok(Some(event))
    }
}

fn wheel_settings<T: Transport>(mouse: &mut Mouse<T>, feature: u8) -> Result<[u8; 2]> {
    let reply = mouse.session.call(feature, 1, &[])?;
    let data = reply.payload(2)?;
    Ok([data[0], data[1]])
}

fn set_wheel_settings<T: Transport>(
    mouse: &mut Mouse<T>,
    feature: u8,
    settings: [u8; 2],
) -> Result<()> {
    mouse.session.call(feature, 2, &settings)?;
    ensure!(
        wheel_settings(mouse, feature)? == settings,
        "La rotellina non ha confermato la configurazione"
    );
    Ok(())
}

fn signed(data: &[u8]) -> i16 {
    i16::from_be_bytes([data[0], data[1]])
}
