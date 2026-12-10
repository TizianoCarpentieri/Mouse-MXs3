use windows_sys::Win32::Foundation::HINSTANCE;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateIconFromResourceEx, DestroyIcon, GetSystemMetrics, LoadImageW, HICON, IMAGE_ICON,
    LR_DEFAULTCOLOR, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON,
};

const EMBEDDED_ICO: &[u8] = include_bytes!("../../assets/mx-control.ico");
const RESOURCE_ID: usize = 1;

pub struct Icon(HICON);

impl Icon {
    pub fn small(module: HINSTANCE) -> Option<Self> {
        let width = unsafe { GetSystemMetrics(SM_CXSMICON) }.max(16);
        let height = unsafe { GetSystemMetrics(SM_CYSMICON) }.max(16);
        Self::load(module, width, height)
    }

    pub fn large(module: HINSTANCE) -> Option<Self> {
        let width = unsafe { GetSystemMetrics(SM_CXICON) }.max(32);
        let height = unsafe { GetSystemMetrics(SM_CYICON) }.max(32);
        Self::load(module, width, height)
    }

    pub fn handle(&self) -> HICON {
        self.0
    }

    fn load(module: HINSTANCE, width: i32, height: i32) -> Option<Self> {
        let from_resource = unsafe {
            LoadImageW(
                module,
                RESOURCE_ID as *const u16,
                IMAGE_ICON,
                width,
                height,
                LR_DEFAULTCOLOR,
            )
        } as HICON;
        if !from_resource.is_null() {
            return Some(Self(from_resource));
        }
        let target = width.max(height) as u32;
        let frame = select_ico_frame(EMBEDDED_ICO, target)?;
        let created = unsafe {
            CreateIconFromResourceEx(
                frame.as_ptr(),
                frame.len() as u32,
                1,
                0x0003_0000,
                width,
                height,
                LR_DEFAULTCOLOR,
            )
        };
        if created.is_null() {
            None
        } else {
            Some(Self(created))
        }
    }
}

impl Drop for Icon {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { DestroyIcon(self.0) };
        }
    }
}

fn select_ico_frame(ico: &[u8], target: u32) -> Option<&[u8]> {
    if ico.len() < 6 {
        return None;
    }
    let reserved = u16::from_le_bytes([ico[0], ico[1]]);
    let kind = u16::from_le_bytes([ico[2], ico[3]]);
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if reserved != 0 || kind != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return None;
    }
    let mut best: Option<(u32, bool, &[u8])> = None;
    for index in 0..count {
        let entry = &ico[6 + index * 16..6 + (index + 1) * 16];
        let width = if entry[0] == 0 {
            256
        } else {
            u32::from(entry[0])
        };
        let size = u32::from_le_bytes([entry[8], entry[9], entry[10], entry[11]]) as usize;
        let offset = u32::from_le_bytes([entry[12], entry[13], entry[14], entry[15]]) as usize;
        let slice = ico.get(offset..offset.checked_add(size)?)?;
        let distance = width.abs_diff(target);
        let larger = width >= target;
        let replace = match best {
            None => true,
            Some((best_dist, best_larger, _)) => {
                distance < best_dist || (distance == best_dist && larger && !best_larger)
            }
        };
        if replace {
            best = Some((distance, larger, slice));
        }
    }
    best.map(|(_, _, slice)| slice)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embedded_ico_contains_png_frames_for_tray_and_window_sizes() {
        for size in [16, 20, 24, 32, 48, 64, 128, 256] {
            let frame = select_ico_frame(EMBEDDED_ICO, size).expect("frame ICO mancante");
            assert!(
                frame.starts_with(b"\x89PNG\r\n\x1a\n"),
                "frame {size} non è PNG valido"
            );
        }
    }
}
