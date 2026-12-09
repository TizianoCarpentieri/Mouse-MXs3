use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use hidapi::{HidApi, HidDevice};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{MOUSEEVENTF_HWHEEL, MOUSEEVENTF_MOVE};

use super::actions;
use super::chords::{Chords, BACK, FORWARD};
use super::profiles::{Action, Control, Settings, Trigger};
use super::{send_button, send_mouse, Events, UiEvent};
use crate::flow::Button;
use crate::mouse::controls::{Capture, InputEvent};
use crate::mouse::{Host, Mouse, WheelMode, HOST_SWITCH_HOLD};
use crate::transport::endpoints;

const RETRY: Duration = Duration::from_secs(3);
const HEALTH_CHECK: Duration = Duration::from_secs(15);
const HOLD: Duration = Duration::from_millis(450);
const DISTANCE: u32 = 180;
const MAC_CHANNEL: u8 = 1;

pub enum Command {
    Refresh,
    Dpi(u16),
    Wheel(WheelMode, Option<u8>),
    Switch(u8),
    Settings(Settings),
    Stop,
}

pub struct Snapshot {
    pub summary: String,
    pub dpi: Option<u16>,
    pub values: Vec<u16>,
    pub hosts: Vec<Host>,
    pub capabilities: String,
}

pub struct Job {
    pub steps: Vec<Action>,
    pub window: Option<usize>,
    created: Instant,
}

impl Job {
    pub fn new(steps: Vec<Action>, window: Option<usize>) -> Self {
        Self {
            steps,
            window,
            created: Instant::now(),
        }
    }

    pub fn run(self, stop: &AtomicBool) -> Result<bool> {
        if self.window.is_some_and(|window| {
            actions::foreground() as usize != window
                || self.created.elapsed() > Duration::from_secs(1)
        }) || stop.load(Ordering::Relaxed)
        {
            return Ok(false);
        }
        actions::execute(&self.steps, stop)?;
        Ok(true)
    }
}

#[derive(Default, PartialEq, Eq)]
struct Layout {
    buttons: Vec<(u16, bool)>,
    wheel: bool,
    chords: bool,
}

impl Layout {
    fn is_empty(&self) -> bool {
        self.buttons.is_empty() && !self.wheel
    }
}

struct Connected {
    path: CString,
    mouse: Mouse<HidDevice>,
    capture: Capture,
    chords: Arc<Chords>,
    layout: Layout,
    presses: Vec<Press>,
    last_wheel: Option<Instant>,
    wheel_used: bool,
    health_checked: Instant,
    dpi: u16,
}

struct Press {
    control: Control,
    app: String,
    window: usize,
    since: Instant,
    x: i32,
    y: i32,
    gestures: bool,
    passed: bool,
    consumed: bool,
    distance: u32,
    moved: bool,
}

impl Press {
    fn movement(&mut self, x: i16, y: i16) {
        self.x = self.x.saturating_add(i32::from(x));
        self.y = self.y.saturating_add(i32::from(y));
        self.moved |= self.displacement() >= self.distance;
    }

    fn displacement(&self) -> u32 {
        self.x.unsigned_abs().max(self.y.unsigned_abs())
    }

    fn trigger(&self, now: Instant) -> Option<Trigger> {
        if self.gestures && self.displacement() >= self.distance {
            Some(if self.x.unsigned_abs() > self.y.unsigned_abs() {
                if self.x < 0 {
                    Trigger::Left
                } else {
                    Trigger::Right
                }
            } else if self.y < 0 {
                Trigger::Up
            } else {
                Trigger::Down
            })
        } else if self.moved {
            None
        } else if now.saturating_duration_since(self.since) >= HOLD {
            Some(Trigger::Hold)
        } else {
            Some(Trigger::Click)
        }
    }
}

impl Connected {
    fn open(endpoint: Option<usize>, slot: Option<u8>, chords: Arc<Chords>) -> Result<Self> {
        let api = HidApi::new().context("Inizializzazione HID")?;
        let interfaces = endpoints(&api);
        let (index, mut mouse) = crate::find_mouse(&api, &interfaces, endpoint, slot)?;
        let capture = Capture::discover(&mut mouse)?;
        Ok(Self {
            path: interfaces[index - 1].path.clone(),
            mouse,
            capture,
            chords,
            layout: Layout::default(),
            presses: Vec::new(),
            last_wheel: None,
            wheel_used: false,
            health_checked: Instant::now(),
            dpi: 1000,
        })
    }

    fn update(&mut self, settings: &Settings) -> Result<String> {
        let mut layout = Layout {
            chords: settings.enabled && settings.chords && self.chords.available(),
            ..Layout::default()
        };
        let mut available = Vec::new();
        let mut unsupported = Vec::new();
        for control in Control::ALL {
            let cid = control.cid();
            let flags = cid
                .and_then(|id| self.capture.buttons.iter().find(|&&(cid, _)| id == cid))
                .map_or(0, |&(_, flags)| flags);
            let supported = if cid.is_some() {
                flags & 0x20 != 0
            } else {
                self.capture.wheel
            };
            let raw = flags & 0x100 != 0;
            if supported {
                available.push(format!(
                    "{}{}",
                    control.label(),
                    if raw { " + gesti" } else { "" }
                ));
            }
            let bindings = settings
                .bindings
                .iter()
                .filter(|binding| binding.control == control);
            let mut used = false;
            let mut gestures = false;
            for binding in bindings {
                if supported && (cid.is_none() || !binding.trigger.is_direction() || raw) {
                    used = true;
                    gestures |= raw && binding.trigger.is_direction();
                } else if !unsupported.contains(&control.label()) {
                    unsupported.push(control.label());
                }
            }
            let chord_button = layout.chords && chord_bit(control) != 0;
            let mode_button = settings.mode_switch && control == Control::Mode;
            if settings.enabled
                && supported
                && (used
                    || chord_button
                    || mode_button
                    || (cid.is_none() && settings.reverse_wheel))
            {
                if let Some(cid) = cid {
                    layout.buttons.push((cid, gestures));
                } else {
                    layout.wheel = true;
                }
            }
        }
        if layout != self.layout {
            self.restore()?;
            self.capture
                .apply(&mut self.mouse, &layout.buttons, layout.wheel)?;
            self.layout = layout;
        }
        self.chords.activate(self.layout.chords);
        let status = if self.layout.is_empty() {
            "Personalizzazione in pausa"
        } else {
            "Personalizzazione attiva"
        };
        let mut message = format!("{status} · {}", self.mouse.session.link.label());
        if !available.is_empty() {
            message.push_str(&format!("\r\nRilevati: {}", available.join(", ")));
        }
        if !unsupported.is_empty() {
            message.push_str(&format!(
                "\r\nAlcune assegnazioni non sono supportate: {}.",
                unsupported.join(", ")
            ));
        }
        Ok(message)
    }

    fn snapshot(&mut self, capabilities: String) -> Snapshot {
        let battery = self.mouse.battery();
        let dpi = self.mouse.dpi();
        let wheel = self.mouse.wheel();
        let values = self.mouse.supported_dpi().unwrap_or_default();
        let hosts = self.mouse.hosts().unwrap_or_default();
        let (major, minor) = self.mouse.session.version;
        if let Ok(value) = dpi.as_ref() {
            self.dpi = *value;
        }
        let summary = format!(
            "MX Master 3S · {} · HID++ {major}.{minor}\r\nBatteria · {}\r\nRisoluzione · {}\r\nMagSpeed · {}",
            self.mouse.session.link.label(),
            battery.unwrap_or_else(|error| format!("{error:#}")),
            dpi.as_ref().map_or_else(|error| format!("{error:#}"), |dpi| format!("{dpi} DPI")),
            wheel.unwrap_or_else(|error| format!("{error:#}"))
        );
        Snapshot {
            summary,
            dpi: dpi.ok(),
            values,
            hosts,
            capabilities,
        }
    }

    fn release_presses(&mut self) {
        self.chords.activate(false);
        for press in self.presses.drain(..) {
            if let Some(button) = native_button(press.control).filter(|_| press.passed) {
                let _ = send_button(button, false);
            }
        }
        self.last_wheel = None;
        self.wheel_used = false;
    }

    fn restore(&mut self) -> Result<()> {
        self.release_presses();
        self.layout = Layout::default();
        self.capture.restore(&mut self.mouse)
    }

    fn input(
        &mut self,
        event: InputEvent,
        settings: &Settings,
        jobs: &SyncSender<Job>,
    ) -> Result<bool> {
        let now = Instant::now();
        match event {
            InputEvent::Buttons(ids) => {
                let held = u8::from(ids.contains(&Control::Back.cid().unwrap())) * BACK
                    | u8::from(ids.contains(&Control::Forward.cid().unwrap())) * FORWARD;
                let consumed = self.chords.buttons(held);
                let mut index = 0;
                while index < self.presses.len() {
                    let press = &self.presses[index];
                    if press.control.cid().is_some_and(|id| ids.contains(&id)) {
                        index += 1;
                        continue;
                    }
                    let press = self.presses.remove(index);
                    if press.consumed || consumed & chord_bit(press.control) != 0 {
                        continue;
                    }
                    if press.passed {
                        if let Some(button) = native_button(press.control) {
                            send_button(button, false)?;
                        }
                    } else if let Some(trigger) = press.trigger(now) {
                        if let Some(binding) = settings.binding(press.control, trigger, &press.app)
                        {
                            let _ = jobs
                                .try_send(Job::new(binding.actions.clone(), Some(press.window)));
                        } else if press.control == Control::Mode
                            && settings.mode_switch
                            && trigger == Trigger::Hold
                            && now.duration_since(press.since) >= HOST_SWITCH_HOLD
                        {
                            return Ok(true);
                        } else if !trigger.is_direction()
                            && (press.control == Control::Mode
                                || actions::foreground() as usize == press.window)
                        {
                            self.original(press.control)?;
                        }
                    }
                }
                for &(cid, raw) in &self.layout.buttons {
                    if !ids.contains(&cid)
                        || self
                            .presses
                            .iter()
                            .any(|press| press.control.cid() == Some(cid))
                    {
                        continue;
                    }
                    let Some(control) = Control::ALL
                        .into_iter()
                        .find(|control| control.cid() == Some(cid))
                    else {
                        continue;
                    };
                    let (window, app) = context(settings, control);
                    let has = |trigger| settings.binding(control, trigger, &app).is_some();
                    let gestures = raw
                        && control
                            .triggers()
                            .iter()
                            .any(|&trigger| trigger.is_direction() && has(trigger));
                    let consumed = control == Control::Middle && self.chords.consume_back();
                    let chord_button = self.layout.chords && chord_bit(control) != 0;
                    let mut passed = false;
                    if consumed {
                        actions::press("Mute")?;
                    } else if !chord_button
                        && !gestures
                        && !has(Trigger::Click)
                        && !has(Trigger::Hold)
                    {
                        if let Some(button) = native_button(control) {
                            send_button(button, true)?;
                            passed = true;
                        }
                    }
                    self.presses.push(Press {
                        control,
                        window,
                        app,
                        since: now,
                        x: 0,
                        y: 0,
                        gestures,
                        passed,
                        consumed,
                        distance: (u32::from(self.dpi) * DISTANCE / 1000).max(40),
                        moved: false,
                    });
                }
            }
            InputEvent::Movement(x, y) => {
                let mut track = false;
                for press in self.presses.iter_mut().filter(|press| press.gestures) {
                    track = true;
                    press.movement(x, y);
                }
                if !track && !self.presses.is_empty() {
                    send_mouse(MOUSEEVENTF_MOVE, i32::from(x), i32::from(y), 0)?;
                }
            }
            InputEvent::Wheel { delta, phase } => {
                if phase <= 1
                    || self
                        .last_wheel
                        .is_none_or(|last| now.duration_since(last) >= Duration::from_millis(240))
                {
                    self.wheel_used = false;
                }
                self.last_wheel = Some(now);
                if delta == 0 {
                    return Ok(false);
                }
                let delta = if settings.reverse_wheel {
                    -delta
                } else {
                    delta
                };
                let trigger = if delta < 0 {
                    Trigger::Left
                } else {
                    Trigger::Right
                };
                let (window, app) = context(settings, Control::ThumbWheel);
                if let Some(binding) = settings.binding(Control::ThumbWheel, trigger, &app) {
                    if !self.wheel_used {
                        let _ = jobs.try_send(Job::new(binding.actions.clone(), Some(window)));
                        self.wheel_used = true;
                    }
                } else {
                    let scroll = self.capture.native_scroll_delta(delta);
                    if scroll != 0 {
                        send_mouse(MOUSEEVENTF_HWHEEL, 0, 0, scroll as u32)?;
                    }
                }
            }
        }
        Ok(false)
    }

    fn original(&mut self, control: Control) -> Result<()> {
        if let Some(button) = native_button(control) {
            send_button(button, true)?;
            send_button(button, false)?;
        } else if control == Control::Thumb {
            actions::press("Win+Tab")?;
        } else if control == Control::Mode {
            self.mouse.toggle_wheel()?;
        }
        Ok(())
    }
}

fn chord_bit(control: Control) -> u8 {
    match control {
        Control::Back => BACK,
        Control::Forward => FORWARD,
        _ => 0,
    }
}

fn native_button(control: Control) -> Option<Button> {
    match control {
        Control::Back => Some(Button::Back),
        Control::Forward => Some(Button::Forward),
        Control::Middle => Some(Button::Middle),
        _ => None,
    }
}

fn context(settings: &Settings, control: Control) -> (usize, String) {
    let window = actions::foreground();
    let app = if settings
        .bindings
        .iter()
        .any(|binding| binding.control == control && !binding.app.is_empty())
    {
        actions::app_name(window).unwrap_or_default()
    } else {
        String::new()
    };
    (window as usize, app)
}

impl Drop for Connected {
    fn drop(&mut self) {
        let _ = self.restore();
    }
}

pub fn run(
    endpoint: Option<usize>,
    slot: Option<u8>,
    mut settings: Settings,
    commands: Receiver<Command>,
    events: Events,
    jobs: SyncSender<Job>,
    chords: Arc<Chords>,
) {
    let mut device: Option<Connected> = None;
    let mut recovery: Option<Connected> = None;
    let mut retry_at = Instant::now();
    let mut opening = true;
    loop {
        let command = if device
            .as_ref()
            .is_some_and(|connected| !connected.layout.is_empty())
        {
            commands.try_recv().map(Some).or_else(|error| match error {
                mpsc::TryRecvError::Empty => Ok(None),
                mpsc::TryRecvError::Disconnected => Err(()),
            })
        } else if opening && Instant::now() >= retry_at {
            Ok(None)
        } else {
            commands
                .recv_timeout(Duration::from_millis(250))
                .map(Some)
                .or_else(|error| match error {
                    mpsc::RecvTimeoutError::Timeout => Ok(None),
                    mpsc::RecvTimeoutError::Disconnected => Err(()),
                })
        };
        let Ok(command) = command else {
            break;
        };
        match command {
            Some(Command::Stop) => break,
            Some(Command::Settings(value)) => {
                settings = value;
                if let Some(mut connected) = device.take() {
                    match connected.update(&settings) {
                        Ok(status) => {
                            events.send(UiEvent::Capture(status));
                            device = Some(connected);
                        }
                        Err(error) => {
                            events.send(UiEvent::DeviceError(format!("{error:#}")));
                            recovery = Some(connected);
                            retry_at = Instant::now() + RETRY;
                        }
                    }
                } else {
                    retry_at = Instant::now();
                }
                opening = settings.enabled || recovery.is_some();
            }
            Some(command) => {
                if matches!(command, Command::Refresh)
                    && device
                        .as_ref()
                        .is_some_and(|connected| connected.layout.is_empty())
                {
                    device = None;
                }
                if let Some(mut connected) = device.take() {
                    let result = handle_command(&mut connected, command, &settings, &events);
                    match result {
                        Ok(true) => device = Some(connected),
                        Ok(false) => {
                            opening = settings.enabled;
                            retry_at = Instant::now() + RETRY;
                        }
                        Err(error) => {
                            events.send(UiEvent::DeviceError(format!("{error:#}")));
                            if connected.layout.is_empty() {
                                opening = true;
                                if connected.capture.needs_restore() {
                                    recovery = Some(connected);
                                }
                                retry_at = Instant::now() + RETRY;
                            } else {
                                device = Some(connected);
                            }
                        }
                    }
                } else {
                    if !matches!(command, Command::Refresh) {
                        events.send(UiEvent::DeviceError(
                            "Mouse non collegato. Rilevamento in corso…".into(),
                        ));
                    }
                    retry_at = Instant::now();
                    opening = true;
                }
            }
            None => {}
        }
        if let Some(connected) = device
            .as_mut()
            .filter(|connected| !connected.layout.is_empty())
        {
            let result = connected
                .capture
                .read(&mut connected.mouse, Duration::from_millis(20));
            let result = result.and_then(|event| {
                if let Some(event) = event {
                    match connected.input(event, &settings, &jobs) {
                        Ok(true) => {
                            connected.restore()?;
                            connected.mouse.send_host_change(MAC_CHANNEL)?;
                            return Ok(true);
                        }
                        Ok(false) => {}
                        Err(error) => events.send(UiEvent::Macro(format!("{error:#}"))),
                    }
                }
                if connected.health_checked.elapsed() >= HEALTH_CHECK {
                    connected.mouse.battery()?;
                    connected.health_checked = Instant::now();
                }
                Ok(false)
            });
            if matches!(result, Ok(true)) {
                events.send(UiEvent::Offline(format!(
                    "Passaggio al canale Easy-Switch {MAC_CHANNEL} richiesto."
                )));
                device = None;
                opening = true;
                retry_at = Instant::now() + RETRY;
            } else if let Err(error) = result {
                events.send(UiEvent::Offline(format!("Mouse scollegato · {error:#}")));
                let mut lost = device.take().unwrap();
                lost.release_presses();
                if lost.capture.needs_restore() {
                    recovery = Some(lost);
                }
                opening = true;
                retry_at = Instant::now() + RETRY;
            }
        }
        if device.is_none() && opening && Instant::now() >= retry_at {
            let result =
                Connected::open(endpoint, slot, chords.clone()).and_then(|mut connected| {
                    if let Some(old) = recovery.as_mut() {
                        anyhow::ensure!(
                            old.path == connected.path
                                && old.mouse.session.device == connected.mouse.session.device,
                            "Ricollega il mouse precedente per ripristinarne i controlli."
                        );
                        old.capture.restore(&mut connected.mouse)?;
                        recovery = None;
                    }
                    let capabilities = match connected.update(&settings) {
                        Ok(status) => status,
                        Err(error) => {
                            recovery = Some(connected);
                            return Err(error);
                        }
                    };
                    events.send(UiEvent::Snapshot(connected.snapshot(capabilities)));
                    Ok(connected)
                });
            match result {
                Ok(connected) => device = Some(connected),
                Err(error) => events.send(UiEvent::Offline(format!("{error:#}"))),
            }
            retry_at = Instant::now() + RETRY;
            opening = settings.enabled || recovery.is_some();
        }
    }
}

fn handle_command(
    device: &mut Connected,
    command: Command,
    settings: &Settings,
    events: &Events,
) -> Result<bool> {
    match command {
        Command::Refresh => {}
        Command::Dpi(value) => device.mouse.set_dpi(value)?,
        Command::Wheel(mode, threshold) => {
            device.mouse.set_wheel(mode, threshold)?;
        }
        Command::Switch(slot) => {
            device.restore()?;
            if device.mouse.switch(slot)? {
                events.send(UiEvent::Offline(format!(
                    "Passaggio al canale Easy-Switch {slot} richiesto."
                )));
                return Ok(false);
            }
        }
        Command::Settings(_) | Command::Stop => unreachable!(),
    }
    let capabilities = device.update(settings)?;
    events.send(UiEvent::Snapshot(device.snapshot(capabilities)));
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distinguishes_long_press_from_dominant_direction() {
        let now = Instant::now();
        let mut press = Press {
            control: Control::Thumb,
            app: String::new(),
            window: 0,
            since: now,
            x: 0,
            y: 0,
            gestures: true,
            passed: false,
            consumed: false,
            distance: DISTANCE,
            moved: false,
        };
        assert_eq!(press.trigger(now), Some(Trigger::Click));
        assert_eq!(press.trigger(now + HOLD), Some(Trigger::Hold));
        press.movement(-(DISTANCE as i16), 90);
        assert_eq!(press.trigger(now + HOLD), Some(Trigger::Left));
        press.movement(DISTANCE as i16, -90);
        assert_eq!(press.trigger(now + HOLD), None);
    }

    #[test]
    #[ignore = "richiede un MX Master 3S collegato senza un'altra istanza di MX Control"]
    fn temporarily_diverts_and_restores_the_connected_mouse() -> Result<()> {
        let mut device = Connected::open(None, None, Arc::default())?;
        let mut settings = Settings::default();
        settings.reverse_wheel = true;
        for control in [
            Control::Back,
            Control::Forward,
            Control::Middle,
            Control::Mode,
        ] {
            settings.bindings.push(super::super::profiles::Binding {
                control,
                trigger: Trigger::Left,
                app: String::new(),
                actions: vec![Action::Shortcut("Win+Tab".into())],
            });
        }
        let capabilities = device.update(&settings)?;
        println!("{capabilities}");
        assert!(device.layout.buttons.contains(&(0x00c3, true)));
        assert!(device.layout.wheel);
        device.restore()?;
        assert!(!device.capture.needs_restore());
        Ok(())
    }
}
