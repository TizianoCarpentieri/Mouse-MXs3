use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use clap::ValueEnum;

use crate::hidpp::{ProtocolError, Report, Session};
use crate::transport::{Link, Transport};

#[cfg(windows)]
pub mod controls;

const DEVICE_NAME: u16 = 0x0005;
const FEATURE_SET: u16 = 0x0001;
const UNIFIED_BATTERY: u16 = 0x1004;
const CHANGE_HOST: u16 = 0x1814;
const HOSTS_INFO: u16 = 0x1815;
const REPROG_CONTROLS: u16 = 0x1b04;
const SMART_SHIFT: u16 = 0x2110;
const SMART_SHIFT_ENHANCED: u16 = 0x2111;
const ADJUSTABLE_DPI: u16 = 0x2201;
const GESTURE_BUTTON: u16 = 0x00c3;
#[cfg(target_os = "macos")]
const MODE_BUTTON: u16 = 0x00c4;
pub const HOST_SWITCH_HOLD: Duration = Duration::from_millis(550);
const GESTURE_FLAGS: u8 = 0x11;

pub struct Host {
    pub slot: u8,
    pub active: bool,
    pub paired: Option<bool>,
    pub name: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
pub enum WheelMode {
    Ratchet,
    Free,
    Smart,
}

pub enum Gesture {
    Pressed,
    Released,
    Movement { x: i16, y: i16 },
}

pub struct Mouse<T> {
    pub session: Session<T>,
}

impl<T: Transport> Mouse<T> {
    pub fn connect(transport: T, link: Link, bolt_address: Option<u8>) -> Result<Self> {
        let addresses = match bolt_address {
            Some(ref address) => {
                ensure!(link == Link::Bolt, "--bolt-device vale per Logi Bolt");
                std::slice::from_ref(address)
            }
            None => link.addresses(),
        };
        let mut mouse = Self {
            session: Session::new(transport, link),
        };
        let mut available = Vec::new();
        let mut last_error = None;
        for &address in addresses {
            match mouse.session.ping(address) {
                Ok(()) => {}
                Err(error) if error.is::<ProtocolError>() => {
                    last_error = Some(error);
                    continue;
                }
                Err(error) => return Err(error),
            }
            if link == Link::Bluetooth {
                return Ok(mouse);
            }
            match mouse.name() {
                Ok(name) if is_mx_master_3s(&name) => {
                    available.push(address);
                }
                Ok(_) => {}
                Err(error) => last_error = Some(error),
            }
        }
        match available.as_slice() {
            [address] => {
                // Reset feature indices after trying another paired device.
                mouse.session.ping(*address)?;
                Ok(mouse)
            }
            [] => match last_error {
                Some(error) => Err(error).context("Nessun MX Master 3S ha risposto"),
                None => bail!("Nessun MX Master 3S attivo sul ricevitore"),
            },
            _ => bail!(
                "Più MX Master 3S sul ricevitore. Specifica --bolt-device con lo slot scelto."
            ),
        }
    }

    fn name(&mut self) -> Result<String> {
        let feature = self.session.feature(DEVICE_NAME)?;
        let length = usize::from(self.session.call(feature, 0, &[])?.payload(1)?[0]);
        let mut bytes = Vec::with_capacity(length);
        while bytes.len() < length {
            let reply = self.session.call(feature, 1, &[bytes.len() as u8])?;
            let fragment = reply.payload(1)?;
            bytes.extend_from_slice(&fragment[..fragment.len().min(length - bytes.len())]);
        }
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    pub fn features(&mut self) -> Result<Vec<(u8, u16)>> {
        let feature = self.session.feature(FEATURE_SET)?;
        let count = self.session.call(feature, 0, &[])?.payload(1)?[0];
        let mut features = vec![(0, 0)];
        for index in 1..=count {
            let reply = self.session.call(feature, 1, &[index])?;
            features.push((index, be16(reply.payload(2)?)));
        }
        Ok(features)
    }

    pub fn battery(&mut self) -> Result<String> {
        let feature = self.session.feature(UNIFIED_BATTERY)?;
        let reply = self.session.call(feature, 1, &[])?;
        let data = reply.payload(3)?;
        let level = match (data[0], data[1]) {
            (percent @ 1..=100, _) => format!("{percent}%"),
            (_, 8) => "piena".into(),
            (_, 4) => "buona".into(),
            (_, 2) => "bassa".into(),
            (_, 1) => "critica".into(),
            (0, 0) => "0%".into(),
            _ => "livello sconosciuto".into(),
        };
        let state = match data[2] {
            0 => "in uso",
            1 => "in carica",
            2 => "quasi carica",
            3 => "carica completa",
            4 => "carica lenta",
            5 => "batteria non valida",
            6 => "errore di temperatura",
            _ => "stato di carica sconosciuto",
        };
        Ok(format!("{level} ({state})"))
    }

    pub fn dpi(&mut self) -> Result<u16> {
        let feature = self.session.feature(ADJUSTABLE_DPI)?;
        let reply = self.session.call(feature, 2, &[0])?;
        let data = reply.payload(5)?;
        let current = be16(&data[1..]);
        Ok(if current == 0 {
            be16(&data[3..])
        } else {
            current
        })
    }

    pub fn supported_dpi(&mut self) -> Result<Vec<u16>> {
        let feature = self.session.feature(ADJUSTABLE_DPI)?;
        let reply = self.session.call(feature, 1, &[0])?;
        parse_dpi_list(&reply.payload(3)?[1..])
    }

    pub fn set_dpi(&mut self, dpi: u16) -> Result<()> {
        authorize_dpi(&self.supported_dpi()?, dpi)?;
        let feature = self.session.feature(ADJUSTABLE_DPI)?;
        let [hi, lo] = dpi.to_be_bytes();
        self.session.call(feature, 3, &[0, hi, lo])?;
        let current = self.dpi()?;
        ensure!(
            current == dpi,
            "Il mouse riporta {current} DPI dopo la richiesta di {dpi} DPI"
        );
        Ok(())
    }

    fn wheel_feature(&mut self) -> Result<(u8, u8)> {
        match self.session.lookup(SMART_SHIFT_ENHANCED)? {
            Some(index) => Ok((index, 1)),
            None => Ok((self.session.feature(SMART_SHIFT)?, 0)),
        }
    }

    pub fn wheel(&mut self) -> Result<String> {
        let (feature, get) = self.wheel_feature()?;
        let reply = self.session.call(feature, get, &[])?;
        let data = reply.payload(2)?;
        Ok(wheel_label(data[0], data[1]))
    }

    pub fn toggle_wheel(&mut self) -> Result<()> {
        let (feature, get) = self.wheel_feature()?;
        let reply = self.session.call(feature, get, &[])?;
        let next = if reply.payload(1)?[0] == 1 { 2 } else { 1 };
        // A zero threshold preserves the configured SmartShift sensitivity.
        self.session.call(feature, get + 1, &[next, 0])?;
        Ok(())
    }

    pub fn set_wheel(&mut self, mode: WheelMode, threshold: Option<u8>) -> Result<String> {
        let (feature, get) = self.wheel_feature()?;
        let (mode, threshold) = wheel_setting(mode, threshold)?;
        self.session.call(feature, get + 1, &[mode, threshold])?;
        let reply = self.session.call(feature, get, &[])?;
        let data = reply.payload(2)?;
        ensure!(
            data[0] == mode && (threshold == 0 || data[1] == threshold),
            "Il mouse riporta {} dopo l'impostazione di {}",
            wheel_label(data[0], data[1]),
            wheel_label(mode, threshold)
        );
        Ok(wheel_label(data[0], data[1]))
    }

    pub fn hosts(&mut self) -> Result<Vec<Host>> {
        let feature = self.session.feature(CHANGE_HOST)?;
        let reply = self.session.call(feature, 0, &[])?;
        let data = reply.payload(2)?;
        let (count, current) = (data[0], data[1]);
        ensure!(
            (1..=3).contains(&count) && current < count,
            "Stato Easy-Switch fuori formato"
        );

        let info = self.session.lookup(HOSTS_INFO)?;
        let has_names = match info {
            Some(index) => self.session.call(index, 0, &[])?.payload(1)?[0] & 1 != 0,
            None => false,
        };
        let mut hosts = Vec::new();
        for index in 0..count {
            let (paired, name) = match info.filter(|_| has_names) {
                Some(feature) => self.host_details(feature, index)?,
                None => ((index == current).then_some(true), None),
            };
            hosts.push(Host {
                slot: index + 1,
                active: index == current,
                paired,
                name,
            });
        }
        Ok(hosts)
    }

    fn host_details(&mut self, feature: u8, host: u8) -> Result<(Option<bool>, Option<String>)> {
        let reply = self.session.call(feature, 1, &[host])?;
        let data = reply.payload(5)?;
        ensure!(
            data[0] == host,
            "Risposta riferita a un canale Easy-Switch diverso"
        );
        let paired = data[1] != 0;
        let length = usize::from(data[4]);
        let mut bytes = Vec::with_capacity(length);
        while paired && bytes.len() < length {
            let offset = bytes.len() as u8;
            let reply = self.session.call(feature, 3, &[host, offset])?;
            let data = reply.payload(3)?;
            ensure!(
                data[..2] == [host, offset],
                "Frammento del nome Easy-Switch fuori sequenza"
            );
            bytes.extend_from_slice(&data[2..data.len().min(2 + length - bytes.len())]);
        }
        let name = String::from_utf8_lossy(&bytes)
            .trim_matches('\0')
            .to_owned();
        Ok((Some(paired), (!name.is_empty()).then_some(name)))
    }

    pub fn switch(&mut self, slot: u8) -> Result<bool> {
        let hosts = self.hosts()?;
        let Some(host) = hosts.iter().find(|host| host.slot == slot) else {
            bail!("Canale Easy-Switch {slot} inesistente");
        };
        ensure!(
            host.paired != Some(false),
            "Il canale {slot} è libero. Abbina prima il secondo computer."
        );
        if host.active {
            return Ok(false);
        }
        self.send_host_change(slot)?;
        Ok(true)
    }

    pub fn send_host_change(&mut self, slot: u8) -> Result<()> {
        ensure!(
            (1..=3).contains(&slot),
            "Canale Easy-Switch fuori intervallo"
        );
        let feature = self.session.feature(CHANGE_HOST)?;
        // The connection can close as soon as the mouse receives the request.
        self.session.send(feature, 1, &[slot - 1])
    }

    #[cfg(target_os = "macos")]
    pub fn watch_mode_shift(&mut self, slot: u8, stopped: impl Fn() -> bool) -> Result<bool> {
        let feature = self.session.feature(REPROG_CONTROLS)?;
        ensure!(
            self.button_capabilities(feature)?
                .iter()
                .any(|&(cid, flags)| cid == MODE_BUTTON && flags & 0x20 != 0),
            "Il tasto MagSpeed non espone la diversione HID++"
        );
        self.session.feature(CHANGE_HOST)?;
        let original = self.reporting(feature, MODE_BUTTON)? & 1;
        let result = self
            .set_reporting(feature, MODE_BUTTON, 1, 1)
            .and_then(|()| self.wait_mode_shift(feature, stopped));
        self.session.subscribe(&[]);
        self.set_reporting(feature, MODE_BUTTON, 1, original)
            .context("Ripristino del tasto MagSpeed")?;
        if result? {
            self.send_host_change(slot)?;
            return Ok(true);
        }
        Ok(false)
    }

    #[cfg(target_os = "macos")]
    fn wait_mode_shift(&mut self, feature: u8, stopped: impl Fn() -> bool) -> Result<bool> {
        self.session.subscribe(&[feature]);
        let mut pressed = None;
        let mut last_check = Instant::now();
        println!("MagSpeed · clic breve per la rotella, pressione lunga per cambiare canale.");
        while !stopped() {
            if let Some(report) = self.session.next_event(Duration::from_millis(100))? {
                if report.address >> 4 == 0 {
                    let down = report.payload(8)?[..8]
                        .chunks_exact(2)
                        .any(|data| be16(data) == MODE_BUTTON);
                    match (down, pressed) {
                        (true, None) => pressed = Some(Instant::now()),
                        (false, Some(start)) => {
                            pressed = None;
                            if start.elapsed() >= HOST_SWITCH_HOLD {
                                return Ok(!stopped());
                            }
                            if !stopped() {
                                self.toggle_wheel()?;
                            }
                        }
                        _ => {}
                    }
                }
            }
            if last_check.elapsed() >= Duration::from_secs(12) {
                self.battery()?;
                last_check = Instant::now();
            }
        }
        Ok(false)
    }

    pub fn watch_gesture(
        &mut self,
        duration: Duration,
        mut stopped: impl FnMut() -> bool,
        mut event: impl FnMut(Gesture),
    ) -> Result<()> {
        let feature = self.session.feature(REPROG_CONTROLS)?;
        let mut supported = false;
        for (cid, flags) in self.button_capabilities(feature)? {
            if cid == GESTURE_BUTTON {
                supported = flags & 0x120 == 0x120;
                break;
            }
        }
        ensure!(supported, "Il tasto gesti non espone diversione e RawXY");

        let old_flags = self.reporting(feature, GESTURE_BUTTON)? & GESTURE_FLAGS;
        let capture = self
            .set_reporting(feature, GESTURE_BUTTON, GESTURE_FLAGS, GESTURE_FLAGS)
            .and_then(|()| {
                let deadline = Instant::now() + duration;
                let mut held = false;
                while !stopped() {
                    let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                        break;
                    };
                    if let Some(report) = self
                        .session
                        .notification(feature, remaining.min(Duration::from_millis(100)))?
                    {
                        if let Some(gesture) = gesture_event(&report, &mut held)? {
                            event(gesture);
                        }
                    }
                }
                Ok(())
            });
        let restore = self.set_reporting(feature, GESTURE_BUTTON, GESTURE_FLAGS, old_flags);
        match (capture, restore) {
            (Ok(()), Ok(())) => Ok(()),
            (Err(error), Ok(())) => Err(error),
            (Ok(()), Err(error)) => Err(error).context("Ripristino del tasto gesti non confermato"),
            (Err(capture), Err(restore)) => {
                bail!("{capture:#}. Ripristino del tasto gesti non confermato: {restore:#}")
            }
        }
    }

    fn button_capabilities(&mut self, feature: u8) -> Result<Vec<(u16, u16)>> {
        let count = self.session.call(feature, 0, &[])?.payload(1)?[0];
        (0..count)
            .map(|index| {
                let reply = self.session.call(feature, 1, &[index])?;
                let data = reply.payload(9)?;
                Ok((be16(data), u16::from_le_bytes([data[4], data[8]])))
            })
            .collect()
    }

    fn reporting(&mut self, feature: u8, cid: u16) -> Result<u8> {
        let reply = self.session.call(feature, 2, &cid.to_be_bytes())?;
        let data = reply.payload(3)?;
        ensure!(be16(data) == cid, "Risposta riferita a un tasto diverso");
        Ok(data[2])
    }

    fn set_reporting(&mut self, feature: u8, cid: u16, mask: u8, flags: u8) -> Result<()> {
        let [hi, lo] = cid.to_be_bytes();
        // Change only the selected bits. A zero remap preserves the current mapping.
        self.session
            .call(feature, 3, &[hi, lo, flags | (mask << 1), 0, 0])?;
        ensure!(
            self.reporting(feature, cid)? & mask == flags,
            "Il mouse non ha confermato la configurazione del tasto 0x{cid:04X}"
        );
        Ok(())
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let status = match (self.active, self.paired) {
            (true, _) => "attivo",
            (_, Some(true)) => "abbinato",
            (_, Some(false)) => "libero",
            _ => "abbinamento non rilevato",
        };
        write!(f, "{}  {status}", self.slot)?;
        if let Some(name) = &self.name {
            write!(f, "  {name}")?;
        }
        Ok(())
    }
}

fn is_mx_master_3s(name: &str) -> bool {
    let name = name.trim_matches(|c: char| c == '\0' || c.is_whitespace());
    [
        "MX Master 3S",
        "MX Master 3S for Mac",
        "MX Master 3S Bluetooth Edition",
    ]
    .iter()
    .any(|model| name.eq_ignore_ascii_case(model))
}

fn be16(bytes: &[u8]) -> u16 {
    u16::from_be_bytes([bytes[0], bytes[1]])
}

fn parse_dpi_list(bytes: &[u8]) -> Result<Vec<u16>> {
    let mut entries = bytes.chunks_exact(2).map(be16);
    let mut values = Vec::new();
    while let Some(entry) = entries.next() {
        if entry == 0 {
            break;
        }
        if entry & 0xe000 == 0xe000 {
            let step = entry & 0x1fff;
            let start = *values
                .last()
                .context("Intervallo DPI senza valore iniziale")?;
            let end = entries
                .next()
                .context("Intervallo DPI senza valore finale")?;
            ensure!(
                step > 0 && end > start && end < 0xe000,
                "Intervallo DPI del mouse fuori formato"
            );
            ensure!(
                (end - start) % step == 0,
                "Passo DPI del mouse fuori formato"
            );
            values.extend(((start + step)..=end).step_by(usize::from(step)));
        } else {
            values.push(entry);
        }
    }
    ensure!(
        !values.is_empty(),
        "Il mouse non ha restituito valori DPI configurabili"
    );
    values.sort_unstable();
    values.dedup();
    Ok(values)
}

fn authorize_dpi(values: &[u16], dpi: u16) -> Result<()> {
    ensure!(
        values.contains(&dpi),
        "{dpi} DPI non è tra i valori supportati. Consulta `dpi --valori`."
    );
    Ok(())
}

fn wheel_setting(mode: WheelMode, threshold: Option<u8>) -> Result<(u8, u8)> {
    match (mode, threshold) {
        (WheelMode::Ratchet, None) => Ok((2, 255)),
        (WheelMode::Free, None) => Ok((1, 0)),
        (WheelMode::Smart, threshold) => {
            let threshold = threshold.unwrap_or(20);
            ensure!(
                (1..=49).contains(&threshold),
                "La soglia SmartShift va da 1 a 49"
            );
            Ok((2, threshold))
        }
        _ => bail!("Usa --soglia con la modalità smart"),
    }
}

fn wheel_label(mode: u8, threshold: u8) -> String {
    match (mode, threshold) {
        (1, _) => "scorrimento libero".into(),
        (2, 255) => "scatti fissi".into(),
        (2, _) => format!("SmartShift (soglia {threshold})"),
        _ => format!("modalità {mode}, soglia {threshold}"),
    }
}

fn gesture_event(report: &Report, held: &mut bool) -> Result<Option<Gesture>> {
    match report.address >> 4 {
        0 => {
            let buttons = report.payload(8)?[..8].chunks_exact(2).map(be16);
            let pressed = buttons.into_iter().any(|cid| cid == GESTURE_BUTTON);
            let changed = pressed != *held;
            *held = pressed;
            Ok(changed.then_some(if pressed {
                Gesture::Pressed
            } else {
                Gesture::Released
            }))
        }
        1 if *held => {
            let data = report.payload(4)?;
            let x = i16::from_be_bytes([data[0], data[1]]);
            let y = i16::from_be_bytes([data[2], data[3]]);
            Ok(Some(Gesture::Movement { x, y }))
        }
        _ => Ok(None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn host_change_sends_the_zero_based_slot_without_reading_host_state() {
        use std::cell::{Cell, RefCell};

        #[derive(Default)]
        struct HostWire {
            written: RefCell<Vec<Vec<u8>>>,
            replied: Cell<bool>,
        }
        impl Transport for &HostWire {
            fn write(&self, report: &[u8]) -> Result<()> {
                self.written.borrow_mut().push(report.to_vec());
                Ok(())
            }

            fn read(&self, buffer: &mut [u8], _: Duration) -> Result<usize> {
                if self.replied.replace(true) {
                    return Ok(0);
                }
                let response = [0x10, 0xff, 0, 0x0a, 0x42, 0, 0];
                buffer[..response.len()].copy_from_slice(&response);
                Ok(response.len())
            }
        }

        let wire = HostWire::default();
        let mut mouse = Mouse {
            session: Session::new(&wire, Link::Bluetooth),
        };
        mouse.send_host_change(2).unwrap();
        mouse.send_host_change(1).unwrap();
        assert!(mouse.send_host_change(0).is_err());
        let requests = wire.written.borrow();
        assert_eq!(requests.len(), 3);
        assert_eq!(&requests[0][..6], &[0x11, 0xff, 0, 0x0a, 0x18, 0x14]);
        assert_eq!(&requests[1][..5], &[0x11, 0xff, 0x42, 0x1b, 1]);
        assert_eq!(&requests[2][..5], &[0x11, 0xff, 0x42, 0x1c, 0]);
    }

    #[test]
    fn expands_the_mouse_dpi_step_marker() {
        let report = [0x00, 0xc8, 0xe0, 0x32, 0x1f, 0x40, 0, 0, 0, 0];
        let values = parse_dpi_list(&report).unwrap();
        assert_eq!(values.len(), 157);
        assert_eq!(values.first(), Some(&200));
        assert_eq!(values.last(), Some(&8000));
        assert!(authorize_dpi(&values, 1200).is_ok());
        assert!(authorize_dpi(&values, 1234).is_err());
        assert!(parse_dpi_list(&[0x00, 0xc8, 0xe0, 0x00, 0x1f, 0x40]).is_err());
    }

    #[test]
    fn wheel_modes_use_distinct_hardware_parameters() {
        assert_eq!(wheel_setting(WheelMode::Ratchet, None).unwrap(), (2, 255));
        assert_eq!(wheel_setting(WheelMode::Free, None).unwrap(), (1, 0));
        assert_eq!(wheel_setting(WheelMode::Smart, Some(18)).unwrap(), (2, 18));
        assert!(wheel_setting(WheelMode::Smart, Some(50)).is_err());
        assert!(wheel_setting(WheelMode::Free, Some(18)).is_err());
    }
}
