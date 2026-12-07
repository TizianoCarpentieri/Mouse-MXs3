use std::mem::{size_of, zeroed};
use std::os::windows::process::CommandExt;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

use anyhow::{ensure, Result};
use windows_sys::Win32::Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{GetStockObject, DEFAULT_GUI_FONT};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForSystem, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_SYSTEM_AWARE,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    EnableWindow, SendInput, INPUT, INPUT_0, INPUT_MOUSE, MOUSEEVENTF_HWHEEL, MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_LEFTUP, MOUSEEVENTF_MIDDLEDOWN, MOUSEEVENTF_MIDDLEUP, MOUSEEVENTF_MOVE,
    MOUSEEVENTF_RIGHTDOWN, MOUSEEVENTF_RIGHTUP, MOUSEEVENTF_WHEEL, MOUSEEVENTF_XDOWN,
    MOUSEEVENTF_XUP, MOUSEINPUT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::flow::{self, Button, Side};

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
    let input = INPUT {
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
    };
    ensure!(
        unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } == 1,
        "Windows ha rifiutato l'input. Torna a una finestra della sessione utente."
    );
    Ok(())
}

fn set_dpi_awareness() {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
    }
}

const CONNECT: usize = 1;
const DISCONNECT: usize = 2;
const CHECK_MOUSE: usize = 3;
const SET_DPI: usize = 4;
const RATCHET: usize = 5;
const FREE: usize = 6;
const SMART: usize = 7;

enum UiEvent {
    FlowStatus(String),
    FlowEnded(String),
    Hardware(String),
}

struct Ui {
    instance: HINSTANCE,
    destination: HWND,
    pin: HWND,
    flow_status: HWND,
    hardware_status: HWND,
    dpi: HWND,
    connect: HWND,
    disconnect: HWND,
    stop: Arc<AtomicBool>,
    flow: Option<JoinHandle<()>>,
    hardware_running: bool,
    events: mpsc::Receiver<UiEvent>,
    write: mpsc::Sender<UiEvent>,
    dpi_scale: i32,
}

pub fn show() -> Result<()> {
    set_dpi_awareness();
    let module = unsafe { GetModuleHandleW(null()) };
    ensure!(!module.is_null(), "Modulo Windows non disponibile");
    let name = wide("MXControlWindow");
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: module,
        lpszClassName: name.as_ptr(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: 6 as _,
        ..unsafe { zeroed() }
    };
    ensure!(
        unsafe { RegisterClassW(&class) } != 0,
        "Impossibile registrare la finestra MX Control"
    );

    let (write, events) = mpsc::channel();
    let mut ui = Box::new(Ui {
        instance: module,
        destination: null_mut(),
        pin: null_mut(),
        flow_status: null_mut(),
        hardware_status: null_mut(),
        dpi: null_mut(),
        connect: null_mut(),
        disconnect: null_mut(),
        stop: Arc::new(AtomicBool::new(false)),
        flow: None,
        hardware_running: false,
        write,
        events,
        dpi_scale: unsafe { GetDpiForSystem() }.max(96) as i32,
    });
    let title = wide("MX Control · Windows");
    let window = unsafe {
        CreateWindowExW(
            0,
            name.as_ptr(),
            title.as_ptr(),
            WS_OVERLAPPEDWINDOW & !(WS_MAXIMIZEBOX | WS_THICKFRAME),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            ui.units(565),
            ui.units(447),
            null_mut(),
            null_mut(),
            module,
            (&mut *ui as *mut Ui).cast(),
        )
    };
    ensure!(
        !window.is_null(),
        "Impossibile aprire la finestra MX Control"
    );
    ui.create_controls(window);
    unsafe {
        ShowWindow(window, SW_SHOWNORMAL);
    }
    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
        ensure!(result != -1, "Coda messaggi Windows non disponibile");
        if result == 0 {
            break;
        }
        unsafe {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
    Ok(())
}

impl Ui {
    fn units(&self, points: i32) -> i32 {
        points * self.dpi_scale / 96
    }

    fn control(
        &self,
        parent: HWND,
        class: &str,
        title: &str,
        style: u32,
        id: usize,
        rect: [i32; 4],
    ) -> HWND {
        let [x, y, w, h] = rect.map(|value| self.units(value));
        let border = if class == "EDIT" { WS_EX_CLIENTEDGE } else { 0 };
        let window = unsafe {
            CreateWindowExW(
                border,
                wide(class).as_ptr(),
                wide(title).as_ptr(),
                style | WS_CHILD | WS_VISIBLE,
                x,
                y,
                w,
                h,
                parent,
                id as _,
                self.instance,
                null(),
            )
        };
        unsafe {
            SendMessageW(
                window,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                1,
            );
        }
        window
    }

    fn create_controls(&mut self, window: HWND) {
        self.control(
            window,
            "STATIC",
            "Passaggio dal Mac al PC",
            0,
            0,
            [20, 17, 510, 20],
        );
        self.control(
            window,
            "STATIC",
            "Avvia Flow sul Mac e scrivi l'indirizzo e il PIN che appaiono.",
            0,
            0,
            [20, 43, 510, 20],
        );
        self.control(
            window,
            "STATIC",
            "Indirizzo Mac (o codice MX1-…)",
            0,
            0,
            [20, 66, 330, 18],
        );
        self.control(window, "STATIC", "PIN", 0, 0, [380, 66, 150, 18]);
        self.destination = self.control(
            window,
            "EDIT",
            "",
            WS_TABSTOP | ES_AUTOHSCROLL as u32,
            0,
            [20, 86, 345, 25],
        );
        self.pin = self.control(
            window,
            "EDIT",
            "",
            WS_TABSTOP | ES_NUMBER as u32,
            0,
            [380, 86, 150, 25],
        );
        self.connect = self.control(
            window,
            "BUTTON",
            "Collega al Mac",
            WS_TABSTOP,
            CONNECT,
            [20, 120, 145, 28],
        );
        self.disconnect = self.control(
            window,
            "BUTTON",
            "Disconnetti",
            WS_TABSTOP,
            DISCONNECT,
            [175, 120, 115, 28],
        );
        self.flow_status = self.control(
            window,
            "STATIC",
            "In attesa dell'indirizzo e del PIN del Mac.",
            0,
            0,
            [20, 156, 510, 46],
        );
        self.control(
            window,
            "STATIC",
            "Mouse abbinato direttamente a Windows",
            0,
            0,
            [20, 207, 510, 20],
        );
        self.control(
            window,
            "BUTTON",
            "Stato mouse",
            WS_TABSTOP,
            CHECK_MOUSE,
            [20, 235, 105, 28],
        );
        self.dpi = self.control(
            window,
            "EDIT",
            "1000",
            WS_TABSTOP | ES_NUMBER as u32,
            0,
            [135, 235, 66, 27],
        );
        self.control(
            window,
            "BUTTON",
            "Imposta DPI",
            WS_TABSTOP,
            SET_DPI,
            [210, 235, 100, 28],
        );
        self.control(
            window,
            "BUTTON",
            "Scatti",
            WS_TABSTOP,
            RATCHET,
            [20, 272, 93, 28],
        );
        self.control(
            window,
            "BUTTON",
            "Libera",
            WS_TABSTOP,
            FREE,
            [123, 272, 93, 28],
        );
        self.control(
            window,
            "BUTTON",
            "SmartShift",
            WS_TABSTOP,
            SMART,
            [226, 272, 93, 28],
        );
        self.hardware_status = self.control(
            window,
            "STATIC",
            "Disponibile se il mouse è sul canale Windows.",
            0,
            0,
            [20, 310, 510, 83],
        );
        unsafe {
            EnableWindow(self.disconnect, 0);
            SetTimer(window, 1, 100, None);
        }
    }

    fn command(&mut self, command: usize) {
        match command {
            CONNECT if self.flow.is_none() => {
                let destination = field(self.destination);
                let pin = field(self.pin);
                if destination.trim().is_empty() {
                    label(self.flow_status, "Scrivi l'indirizzo Mac mostrato in Flow.");
                    return;
                }
                self.stop.store(false, Ordering::Relaxed);
                let stop = self.stop.clone();
                let write = self.write.clone();
                label(self.flow_status, "Collegamento al Mac…");
                unsafe {
                    EnableWindow(self.connect, 0);
                    EnableWindow(self.disconnect, 1);
                }
                self.flow = Some(thread::spawn(move || {
                    let result = flow::join(&destination, &pin, &stop, |message| {
                        let _ = write.send(UiEvent::FlowStatus(message.to_owned()));
                    });
                    let message = result.map_or_else(
                        |error| format!("{error:#}"),
                        |()| "Collegamento chiuso.".into(),
                    );
                    let _ = write.send(UiEvent::FlowEnded(message));
                }));
            }
            DISCONNECT => self.stop.store(true, Ordering::Relaxed),
            CHECK_MOUSE => self.run_hardware(vec!["status".into()]),
            SET_DPI => {
                let dpi = field(self.dpi);
                if let Ok(value) = dpi.parse::<u16>() {
                    self.run_hardware(vec!["dpi".into(), value.to_string()]);
                } else {
                    label(self.hardware_status, "Inserisci un numero di DPI.");
                }
            }
            RATCHET => self.run_hardware(vec!["wheel".into(), "ratchet".into()]),
            FREE => self.run_hardware(vec!["wheel".into(), "free".into()]),
            SMART => self.run_hardware(vec!["wheel".into(), "smart".into()]),
            _ => {}
        }
    }

    fn run_hardware(&mut self, arguments: Vec<String>) {
        if self.hardware_running {
            return;
        }
        self.hardware_running = true;
        let write = self.write.clone();
        label(self.hardware_status, "Lettura del mouse…");
        thread::spawn(move || {
            let output = std::env::current_exe().and_then(|path| {
                std::process::Command::new(path)
                    .args(arguments)
                    .creation_flags(CREATE_NO_WINDOW)
                    .output()
            });
            let message = match output {
                Ok(result) if result.status.success() => {
                    String::from_utf8_lossy(&result.stdout).trim().to_owned()
                }
                Ok(result) => String::from_utf8_lossy(&result.stderr).trim().to_owned(),
                Err(error) => error.to_string(),
            };
            let _ = write.send(UiEvent::Hardware(message));
        });
    }

    fn poll(&mut self) {
        while let Ok(event) = self.events.try_recv() {
            match event {
                UiEvent::FlowStatus(text) => label(self.flow_status, &text),
                UiEvent::FlowEnded(text) => {
                    if let Some(worker) = self.flow.take() {
                        let _ = worker.join();
                    }
                    label(self.flow_status, &text);
                    unsafe {
                        EnableWindow(self.connect, 1);
                        EnableWindow(self.disconnect, 0);
                    }
                }
                UiEvent::Hardware(text) => {
                    self.hardware_running = false;
                    label(self.hardware_status, &text);
                }
            }
        }
    }
}

impl Drop for Ui {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(worker) = self.flow.take() {
            let _ = worker.join();
        }
    }
}

unsafe extern "system" fn window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    let button = message == WM_COMMAND && (wparam >> 16) as u32 == BN_CLICKED && lparam != 0;
    if !button && message != WM_TIMER && message != WM_DESTROY {
        return DefWindowProcW(window, message, wparam, lparam);
    }
    let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Ui;
    if let Some(ui) = state.as_mut() {
        match message {
            WM_COMMAND => {
                ui.command(wparam & 0xffff);
                return 0;
            }
            WM_TIMER => {
                ui.poll();
                return 0;
            }
            WM_DESTROY => {
                KillTimer(window, 1);
                ui.stop.store(true, Ordering::Relaxed);
                PostQuitMessage(0);
                return 0;
            }
            _ => {}
        }
    }
    DefWindowProcW(window, message, wparam, lparam)
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn label(window: HWND, text: &str) {
    unsafe {
        SetWindowTextW(window, wide(text).as_ptr());
    }
}

fn field(window: HWND) -> String {
    let mut buffer = [0; 128];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length as usize])
}
