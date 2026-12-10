mod actions;
mod autostart;
mod chords;
mod device;
mod icon;
mod profiles;
mod ui;

pub use ui::show;
use ui::{Events, UiEvent};

use std::mem::size_of;

use anyhow::{ensure, Result};
use windows_sys::Win32::Foundation::{INVALID_HANDLE_VALUE, POINT};
use windows_sys::Win32::System::Console::{
    AttachConsole, GetStdHandle, SetStdHandle, ATTACH_PARENT_PROCESS, STD_ERROR_HANDLE,
    STD_INPUT_HANDLE, STD_OUTPUT_HANDLE,
};
use windows_sys::Win32::UI::HiDpi::{
    SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::flow::{Button, Side};

pub fn attach_parent_console() {
    // When launched with a command, keep any input and output redirects.
    let handles = [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE]
        .map(|kind| (kind, unsafe { GetStdHandle(kind) }));
    if unsafe { AttachConsole(ATTACH_PARENT_PROCESS) } != 0 {
        for (kind, handle) in handles {
            if !handle.is_null() && handle != INVALID_HANDLE_VALUE {
                unsafe { SetStdHandle(kind, handle) };
            }
        }
    }
}

pub struct RemoteMouse {
    entry: Option<Side>,
    held: Vec<Button>,
    width: i32,
    height: i32,
    outward: u16,
}

impl RemoteMouse {
    pub fn new() -> Self {
        set_dpi_awareness();
        Self {
            entry: None,
            held: Vec::new(),
            width: 0,
            height: 0,
            outward: 0,
        }
    }

    pub fn enter(&mut self, mac_side: Side, y: u16) -> Result<()> {
        self.release();
        self.width = unsafe { GetSystemMetrics(SM_CXSCREEN) };
        self.height = unsafe { GetSystemMetrics(SM_CYSCREEN) };
        ensure!(
            self.width > 16 && self.height > 16,
            "Schermo principale Windows non disponibile"
        );
        let x = if mac_side == Side::Right {
            6
        } else {
            self.width - 7
        };
        let y = (u64::from(y) * (self.height - 1) as u64 / u64::from(u16::MAX)) as i32;
        ensure!(
            unsafe { SetCursorPos(x, y) } != 0,
            "Desktop Windows non attivo"
        );
        self.entry = Some(mac_side);
        self.outward = 0;
        Ok(())
    }

    pub fn movement(&mut self, dx: i16, dy: i16) -> Result<Option<u16>> {
        let Some(side) = self.entry else {
            return Ok(None);
        };
        let mut position = POINT::default();
        ensure!(
            unsafe { GetCursorPos(&mut position) } != 0,
            "Desktop Windows non disponibile"
        );
        let towards_mac = match side {
            Side::Right => position.x <= 1 && dx < 0,
            Side::Left => position.x >= self.width - 2 && dx > 0,
        };
        if towards_mac && self.held.is_empty() {
            self.outward = self.outward.saturating_add(dx.unsigned_abs());
            if self.outward >= 32 {
                let y = (position.y.clamp(0, self.height - 1) as u64 * u64::from(u16::MAX)
                    / (self.height - 1) as u64) as u16;
                self.release();
                return Ok(Some(y));
            }
        } else {
            self.outward = 0;
        }
        send_mouse(MOUSEEVENTF_MOVE, i32::from(dx), i32::from(dy), 0)?;
        Ok(None)
    }

    pub fn button(&mut self, button: Button, down: bool) -> Result<()> {
        if self.entry.is_none() || self.held.contains(&button) == down {
            return Ok(());
        }
        send_button(button, down)?;
        if down {
            self.held.push(button);
        } else {
            self.held.retain(|&press| press != button);
        }
        Ok(())
    }

    pub fn wheel(&self, x: i16, y: i16) -> Result<()> {
        if self.entry.is_some() {
            if x != 0 {
                send_mouse(MOUSEEVENTF_HWHEEL, 0, 0, i32::from(x) as u32)?;
            }
            if y != 0 {
                send_mouse(MOUSEEVENTF_WHEEL, 0, 0, i32::from(y) as u32)?;
            }
        }
        Ok(())
    }

    pub fn release(&mut self) {
        for button in self.held.drain(..) {
            let _ = send_button(button, false);
        }
        self.entry = None;
    }
}

impl Drop for RemoteMouse {
    fn drop(&mut self) {
        self.release();
    }
}

fn send_button(button: Button, down: bool) -> Result<()> {
    let (press, release, data) = match button {
        Button::Left => (MOUSEEVENTF_LEFTDOWN, MOUSEEVENTF_LEFTUP, 0),
        Button::Right => (MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, 0),
        Button::Middle => (MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, 0),
        Button::Back => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 1),
        Button::Forward => (MOUSEEVENTF_XDOWN, MOUSEEVENTF_XUP, 2),
    };
    send_mouse(if down { press } else { release }, 0, 0, data)
}

fn send_mouse(flags: u32, dx: i32, dy: i32, data: u32) -> Result<()> {
    let input = mouse_input(flags, dx, dy, data);
    ensure!(
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } == 1,
        "Windows ha rifiutato l'input. Torna a una finestra della sessione utente."
    );
    Ok(())
}

fn mouse_input(flags: u32, dx: i32, dy: i32, data: u32) -> INPUT {
    INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: 0,
            },
        },
    }
}

fn set_dpi_awareness() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}
