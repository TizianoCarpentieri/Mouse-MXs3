use std::collections::HashSet;
use std::ffi::CString;
use std::time::Duration;

use anyhow::{bail, Context, Result};
use hidapi::{DeviceInfo, HidApi, HidDevice};

const LOGITECH: u16 = 0x046d;
const MX_MASTER_3S: u16 = 0xb034;
const LOGI_BOLT: u16 = 0xc548;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Link {
    Bluetooth,
    Bolt,
}

impl Link {
    pub fn label(self) -> &'static str {
        match self {
            Self::Bluetooth => "Bluetooth LE",
            Self::Bolt => "Logi Bolt",
        }
    }

    pub fn addresses(self) -> &'static [u8] {
        match self {
            Self::Bluetooth => &[0xff, 0],
            Self::Bolt => &[1, 2, 3, 4, 5, 6],
        }
    }
}

pub struct Endpoint {
    pub name: String,
    pub link: Link,
    pub usage_page: u16,
    pub usage: u16,
    pub(crate) path: CString,
}

impl Endpoint {
    pub fn open(&self, api: &HidApi) -> Result<HidDevice> {
        api.open_path(&self.path).with_context(|| {
            format!(
                "Apertura HID di {} ({}) non riuscita",
                self.name,
                self.link.label()
            )
        })
    }
}

pub fn endpoints(api: &HidApi) -> Vec<Endpoint> {
    let mut devices: Vec<(&DeviceInfo, Link)> = api
        .device_list()
        .filter_map(|info| {
            let link = match (info.vendor_id(), info.product_id()) {
                (LOGITECH, MX_MASTER_3S) => Link::Bluetooth,
                (LOGITECH, LOGI_BOLT) => Link::Bolt,
                _ => return None,
            };
            let vendor_collection = matches!(info.usage_page(), 0xff00 | 0xff43);
            // IOKit can use one device path for all collections of a BLE descriptor.
            let shared_bluetooth_device = cfg!(target_os = "macos")
                && link == Link::Bluetooth
                && info.usage_page() == 1
                && info.usage() == 2;
            (vendor_collection || shared_bluetooth_device).then_some((info, link))
        })
        .collect();
    devices.sort_by(|(left, _), (right, _)| {
        right
            .usage_page()
            .cmp(&left.usage_page())
            .then_with(|| left.path().cmp(right.path()))
    });

    let mut seen = HashSet::new();
    devices
        .into_iter()
        .filter(|(info, _)| seen.insert(info.path()))
        .map(|(info, link)| Endpoint {
            name: info
                .product_string()
                .unwrap_or(match link {
                    Link::Bluetooth => "MX Master 3S",
                    Link::Bolt => "Ricevitore Logi Bolt",
                })
                .to_owned(),
            link,
            usage_page: info.usage_page(),
            usage: info.usage(),
            path: info.path().to_owned(),
        })
        .collect()
}

pub trait Transport {
    fn write(&self, report: &[u8]) -> Result<()>;
    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize>;
}

impl Transport for HidDevice {
    fn write(&self, report: &[u8]) -> Result<()> {
        let written = HidDevice::write(self, report).context("Scrittura HID")?;
        // HIDAPI's Windows native backend returns zero for synchronous success.
        if cfg!(target_os = "windows") && written == 0 {
            return Ok(());
        }
        if written < report.len() {
            bail!("Scrittura HID parziale ({written}/{} byte)", report.len());
        }
        Ok(())
    }

    fn read(&self, buffer: &mut [u8], timeout: Duration) -> Result<usize> {
        let milliseconds = timeout.as_millis().clamp(1, i32::MAX as u128) as i32;
        self.read_timeout(buffer, milliseconds)
            .context("Lettura HID")
    }
}

#[cfg(target_os = "macos")]
pub mod permissions {
    const LISTEN_EVENT: u32 = 1;

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOHIDCheckAccess(request: u32) -> u32;
    }

    pub fn allowed() -> bool {
        // LISTEN_EVENT and the zero return value are declared by IOKit.
        unsafe { IOHIDCheckAccess(LISTEN_EVENT) == 0 }
    }
}
