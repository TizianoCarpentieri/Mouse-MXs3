use std::collections::HashMap;
#[cfg(any(windows, target_os = "macos"))]
use std::collections::VecDeque;
use std::fmt;
use std::time::{Duration, Instant};

use anyhow::{anyhow, bail, Result};

use crate::transport::{Link, Transport};

const LONG_REPORT: u8 = 0x11;
const SHORT_REPORT: u8 = 0x10;
const ROOT: u8 = 0;
const TIMEOUT: Duration = Duration::from_millis(850);

#[derive(Debug)]
pub enum ProtocolError {
    Timeout,
    Rejected { feature: u8, function: u8, code: u8 },
}

impl fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Timeout => write!(f, "Nessuna risposta HID++"),
            Self::Rejected {
                feature,
                function,
                code,
            } => {
                write!(
                    f,
                    "Errore HID++ 0x{code:02X} (indice 0x{feature:02X}, funzione {function})"
                )
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

pub struct Report {
    pub device: u8,
    pub feature: u8,
    pub address: u8,
    payload: [u8; 16],
    payload_len: usize,
}

impl Report {
    fn parse(bytes: &[u8]) -> Option<Self> {
        let size = match *bytes.first()? {
            SHORT_REPORT => 7,
            LONG_REPORT => 20,
            _ => return None,
        };
        let bytes = bytes.get(..size)?;
        let mut payload = [0; 16];
        payload[..size - 4].copy_from_slice(&bytes[4..]);
        Some(Self {
            device: bytes[1],
            feature: bytes[2],
            address: bytes[3],
            payload,
            payload_len: size - 4,
        })
    }

    pub fn payload(&self, minimum: usize) -> Result<&[u8]> {
        if self.payload_len < minimum {
            bail!(
                "Risposta HID++ incompleta per l'indice 0x{:02X}",
                self.feature
            );
        }
        Ok(&self.payload[..self.payload_len])
    }
}

pub struct Session<T> {
    transport: T,
    pub link: Link,
    pub device: u8,
    pub version: (u8, u8),
    software_id: u8,
    features: HashMap<u16, Option<u8>>,
    #[cfg(any(windows, target_os = "macos"))]
    notifications: VecDeque<Report>,
    #[cfg(any(windows, target_os = "macos"))]
    subscribed: Vec<u8>,
}

impl<T: Transport> Session<T> {
    pub fn new(transport: T, link: Link) -> Self {
        Self {
            transport,
            link,
            device: 0xff,
            version: (0, 0),
            software_id: 0x09,
            features: HashMap::new(),
            #[cfg(any(windows, target_os = "macos"))]
            notifications: VecDeque::new(),
            #[cfg(any(windows, target_os = "macos"))]
            subscribed: Vec::new(),
        }
    }

    pub fn ping(&mut self, device: u8) -> Result<()> {
        self.device = device;
        self.features.clear();
        let marker = 0x5a ^ self.software_id ^ device;
        let timeout = match self.link {
            Link::Bluetooth => TIMEOUT,
            Link::Bolt => Duration::from_millis(350),
        };
        let reply = self.exchange(ROOT, 1, &[0, 0, marker], timeout, Some(marker))?;
        let version = reply.payload(3)?;
        if version[0] < 2 {
            bail!(
                "Versione HID++ incompatibile ({}.{})",
                version[0],
                version[1]
            );
        }
        self.version = (version[0], version[1]);
        Ok(())
    }

    pub fn lookup(&mut self, feature: u16) -> Result<Option<u8>> {
        if feature == 0 {
            return Ok(Some(ROOT));
        }
        if let Some(index) = self.features.get(&feature) {
            return Ok(*index);
        }
        let report = self.call(ROOT, 0, &feature.to_be_bytes())?;
        let index = report.payload(1)?[0];
        let index = (index != 0).then_some(index);
        self.features.insert(feature, index);
        Ok(index)
    }

    pub fn feature(&mut self, feature: u16) -> Result<u8> {
        self.lookup(feature)?
            .ok_or_else(|| anyhow!("Funzione HID++ 0x{feature:04X} assente sul dispositivo"))
    }

    pub fn call(&mut self, feature: u8, function: u8, parameters: &[u8]) -> Result<Report> {
        self.exchange(feature, function, parameters, TIMEOUT, None)
    }

    pub fn send(&mut self, feature: u8, function: u8, parameters: &[u8]) -> Result<()> {
        let report = self.request(feature, function, parameters)?;
        self.transport.write(&report)
    }

    pub fn notification(&self, feature: u8, timeout: Duration) -> Result<Option<Report>> {
        let deadline = Instant::now() + timeout;
        while let Some(report) = self.read_until(deadline)? {
            if report.feature == feature && report.address & 0x0f == 0 {
                return Ok(Some(report));
            }
        }
        Ok(None)
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub fn subscribe(&mut self, features: &[u8]) {
        self.notifications.clear();
        self.subscribed.clear();
        self.subscribed.extend_from_slice(features);
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub fn next_event(&mut self, timeout: Duration) -> Result<Option<Report>> {
        if let Some(report) = self.notifications.pop_front() {
            return Ok(Some(report));
        }
        let deadline = Instant::now() + timeout;
        while let Some(report) = self.read_until(deadline)? {
            if self.is_event(&report) {
                return Ok(Some(report));
            }
        }
        Ok(None)
    }

    #[cfg(any(windows, target_os = "macos"))]
    fn is_event(&self, report: &Report) -> bool {
        report.address & 0x0f == 0 && self.subscribed.contains(&report.feature)
    }

    fn request(&mut self, feature: u8, function: u8, parameters: &[u8]) -> Result<[u8; 20]> {
        if function > 0x0f || parameters.len() > 16 {
            bail!("Richiesta HID++ fuori formato");
        }
        self.software_id = (self.software_id % 0x0f) + 1;
        let mut report = [0; 20];
        report[..4].copy_from_slice(&[
            LONG_REPORT,
            self.device,
            feature,
            function << 4 | self.software_id,
        ]);
        report[4..4 + parameters.len()].copy_from_slice(parameters);
        Ok(report)
    }

    fn exchange(
        &mut self,
        feature: u8,
        function: u8,
        parameters: &[u8],
        timeout: Duration,
        marker: Option<u8>,
    ) -> Result<Report> {
        let request = self.request(feature, function, parameters)?;
        self.transport.write(&request)?;
        let address = request[3];
        let deadline = Instant::now() + timeout;
        while let Some(reply) = self.read_until(deadline)? {
            if matches!(reply.feature, 0x8f | 0xff)
                && reply.address == feature
                && reply.payload[0] == address
            {
                return Err(ProtocolError::Rejected {
                    feature,
                    function,
                    code: reply.payload[1],
                }
                .into());
            }
            if reply.feature == feature
                && reply.address == address
                && marker.is_none_or(|value| reply.payload[2] == value)
            {
                return Ok(reply);
            }
            #[cfg(any(windows, target_os = "macos"))]
            if self.is_event(&reply) && self.notifications.len() < 512 {
                self.notifications.push_back(reply);
            }
        }
        Err(ProtocolError::Timeout.into())
    }

    fn read_until(&self, deadline: Instant) -> Result<Option<Report>> {
        let mut buffer = [0; 64];
        while let Some(remaining) = deadline.checked_duration_since(Instant::now()) {
            let size = self.transport.read(&mut buffer, remaining)?;
            if size == 0 {
                break;
            }
            if let Some(report) = Report::parse(&buffer[..size]) {
                let alternate_bluetooth_address =
                    self.link == Link::Bluetooth && report.device == self.device ^ 0xff;
                if report.device == self.device || alternate_bluetooth_address {
                    return Ok(Some(report));
                }
            }
        }
        Ok(None)
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;
    use std::collections::VecDeque;

    use super::*;

    #[derive(Default)]
    struct ScriptedHid {
        writes: RefCell<Vec<Vec<u8>>>,
        reads: RefCell<VecDeque<Vec<u8>>>,
    }

    impl Transport for ScriptedHid {
        fn write(&self, report: &[u8]) -> Result<()> {
            self.writes.borrow_mut().push(report.to_vec());
            Ok(())
        }

        fn read(&self, buffer: &mut [u8], _: Duration) -> Result<usize> {
            if let Some(bytes) = self.reads.borrow_mut().pop_front() {
                buffer[..bytes.len()].copy_from_slice(&bytes);
                return Ok(bytes.len());
            }
            Ok(0)
        }
    }

    #[test]
    fn bluetooth_ping_accepts_alternate_address_and_ignores_unrelated_reports() {
        let transport = ScriptedHid::default();
        let marker = 0x5a ^ 0x09 ^ 0xff;
        transport.reads.borrow_mut().extend([
            vec![0x02, 0xff, 0, 0x1a, 4, 5, marker],
            vec![0x10, 0x00, 0, 0x10, 4, 5, marker],
            vec![0x11, 0x00, 0, 0x1a, 4, 5, marker], // truncated long report
            vec![0x10, 0x00, 0, 0x1a, 4, 5, marker],
        ]);
        let mut session = Session::new(transport, Link::Bluetooth);
        session.ping(0xff).unwrap();
        assert_eq!(session.version, (4, 5));
        let frames = session.transport.writes.borrow();
        assert_eq!(frames[0].len(), 20);
        assert_eq!(&frames[0][..7], &[0x11, 0xff, 0, 0x1a, 0, 0, marker]);
    }

    #[test]
    fn bolt_discards_another_slot_and_decodes_matching_protocol_error() {
        let transport = ScriptedHid::default();
        transport.reads.borrow_mut().extend([
            vec![0x10, 2, 5, 0x1a, 4, 5, 0],
            vec![0x10, 1, 0x8f, 5, 0x1a, 8, 0],
        ]);
        let mut session = Session::new(transport, Link::Bolt);
        session.device = 1;
        let error = session.call(5, 1, &[]).err().unwrap();
        assert!(matches!(
            error.downcast_ref::<ProtocolError>(),
            Some(ProtocolError::Rejected {
                feature: 5,
                function: 1,
                code: 8
            })
        ));
    }

    #[cfg(any(windows, target_os = "macos"))]
    #[test]
    fn preserves_subscribed_notifications_while_reading_hardware_settings() {
        let transport = ScriptedHid::default();
        transport.reads.borrow_mut().extend([
            vec![0x10, 0xff, 9, 0, 0, 0xc3, 0],
            vec![0x10, 0xff, 8, 0x1a, 75, 4, 0],
        ]);
        let mut session = Session::new(transport, Link::Bluetooth);
        session.subscribe(&[9]);
        assert_eq!(session.call(8, 1, &[]).unwrap().payload(1).unwrap()[0], 75);
        assert_eq!(session.next_event(TIMEOUT).unwrap().unwrap().feature, 9);
    }
}
