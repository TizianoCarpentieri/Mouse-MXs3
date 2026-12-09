use std::mem::zeroed;
use std::path::PathBuf;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, Sender, SyncSender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use anyhow::{ensure, Context, Result};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT,
    WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    GetStockObject, UpdateWindow, COLOR_WINDOW, DEFAULT_GUI_FONT,
};
use windows_sys::Win32::System::Console::FreeConsole;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::SystemServices::SS_NOPREFIX;
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::actions::{self, ACTION_KINDS};
use super::chords::{Chords, Service};
use super::device::{self, Command, Job, Snapshot};
use super::profiles::{profile_name, settings_path, Action, Binding, Control, Settings, Trigger};
use super::{set_dpi_awareness, wide};
use crate::flow;
use crate::mouse::{Host, WheelMode};

const EVENT: u32 = WM_APP + 1;
const EDITOR: usize = 1;
const HARDWARE: usize = 2;
const FLOW: usize = 3;
const ENABLED: usize = 10;
const DEVICE_CONTROL: usize = 11;
const ACTIVATION: usize = 12;
const PROFILE: usize = 13;
const REVERSE: usize = 14;
const STEP: usize = 15;
const KIND: usize = 16;
const ADD: usize = 17;
const REPLACE: usize = 18;
const REMOVE: usize = 19;
const UP: usize = 20;
const DOWN: usize = 21;
const TEST: usize = 22;
const REFRESH: usize = 30;
const SET_DPI: usize = 31;
const RATCHET: usize = 32;
const FREE: usize = 33;
const SMART: usize = 34;
const SWITCH: usize = 35;
const CHORDS: usize = 36;
const MODE_SWITCH: usize = 37;
const CONNECT: usize = 40;
const DISCONNECT: usize = 41;

pub enum UiEvent {
    Capture(String),
    Snapshot(Snapshot),
    Offline(String),
    DeviceError(String),
    Macro(String),
    FlowStatus(String),
    FlowEnded(String),
}

#[derive(Clone)]
pub struct Events {
    window: usize,
    sender: Sender<UiEvent>,
}

impl Events {
    pub fn send(&self, event: UiEvent) {
        if self.sender.send(event).is_ok() {
            unsafe { PostMessageW(self.window as HWND, EVENT, 0, 0) };
        }
    }
}

struct Instance(HANDLE);

impl Instance {
    fn acquire() -> Result<Self> {
        let name = wide("Local\\MXControl.Desktop");
        let handle = unsafe { CreateMutexW(null(), 0, name.as_ptr()) };
        ensure!(!handle.is_null(), "Impossibile avviare MX Control.");
        let existing = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
        let instance = Self(handle);
        ensure!(!existing, "MX Control è già aperto in questa sessione.");
        Ok(instance)
    }
}

impl Drop for Instance {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.0) };
    }
}

#[derive(Default)]
struct Editor {
    enabled: HWND,
    control: HWND,
    trigger: HWND,
    profile: HWND,
    reverse: HWND,
    steps: HWND,
    kind: HWND,
    value: HWND,
    hint: HWND,
    source: HWND,
    status: HWND,
    capture: HWND,
}

#[derive(Default)]
struct Hardware {
    status: HWND,
    dpi: HWND,
    threshold: HWND,
    hosts: HWND,
    switch: HWND,
    chords: HWND,
    mode_switch: HWND,
    entries: Vec<Host>,
}

#[derive(Default)]
struct Flow {
    destination: HWND,
    pin: HWND,
    status: HWND,
    connect: HWND,
    disconnect: HWND,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
}

struct Ui {
    settings: Settings,
    path: PathBuf,
    editor: Editor,
    hardware: Hardware,
    flow: Flow,
    pages: [Vec<HWND>; 3],
    tabs: [HWND; 3],
    events: Events,
    receiver: Receiver<UiEvent>,
    device: Sender<Command>,
    jobs: SyncSender<Job>,
}

pub fn show(endpoint: Option<usize>, slot: Option<u8>) -> Result<()> {
    // Device selectors can be passed when opening the GUI from a terminal.
    unsafe { FreeConsole() };
    if let Err(error) = run(endpoint, slot) {
        unsafe {
            MessageBoxW(
                null_mut(),
                wide(&format!("{error:#}")).as_ptr(),
                wide("MX Control").as_ptr(),
                MB_OK | MB_ICONERROR,
            );
        }
        return Err(error);
    }
    Ok(())
}

fn run(endpoint: Option<usize>, slot: Option<u8>) -> Result<()> {
    let _instance = Instance::acquire()?;
    let path = settings_path()?;
    let settings = Settings::load(&path)?;
    set_dpi_awareness();
    let module = unsafe { GetModuleHandleW(null()) };
    ensure!(!module.is_null(), "Modulo Windows non disponibile");
    let name = wide("MXControlWindow");
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: module,
        lpszClassName: name.as_ptr(),
        hCursor: unsafe { LoadCursorW(null_mut(), IDC_ARROW) },
        hbrBackground: (COLOR_WINDOW + 1) as _,
        ..unsafe { zeroed() }
    };
    ensure!(
        unsafe { RegisterClassW(&class) } != 0,
        "Impossibile registrare la finestra MX Control"
    );
    let (sender, receiver) = mpsc::channel();
    let (device, commands) = mpsc::channel();
    let (jobs, work) = mpsc::sync_channel::<Job>(1);
    let mut ui = Box::new(Ui {
        settings,
        path,
        editor: Editor::default(),
        hardware: Hardware::default(),
        flow: Flow::default(),
        pages: Default::default(),
        tabs: Default::default(),
        events: Events { window: 0, sender },
        receiver,
        device,
        jobs,
    });
    let scale = unsafe { GetDpiForSystem() }.max(96) as i32;
    let window = unsafe {
        CreateWindowExW(
            0,
            name.as_ptr(),
            wide("MX Control · Windows").as_ptr(),
            WS_OVERLAPPEDWINDOW & !(WS_MAXIMIZEBOX | WS_THICKFRAME),
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            units(655, scale),
            units(594, scale),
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
    ui.events.window = window as usize;
    ui.create(window, module, scale);
    let events = ui.events.clone();
    let current = ui.settings.clone();
    let job_sender = ui.jobs.clone();
    let chord_state = Arc::new(Chords::default());
    let service = match Service::start(chord_state.clone(), events.clone()) {
        Ok(service) => Some(service),
        Err(error) => {
            events.send(UiEvent::Macro(format!("{error:#}")));
            unsafe { EnableWindow(ui.hardware.chords, 0) };
            None
        }
    };
    let mouse = thread::spawn(move || {
        device::run(
            endpoint,
            slot,
            current,
            commands,
            events,
            job_sender,
            chord_state,
        )
    });
    let events = ui.events.clone();
    let stop = Arc::new(AtomicBool::new(false));
    let cancel = stop.clone();
    let executor = thread::spawn(move || {
        while let Ok(job) = work.recv() {
            if cancel.load(Ordering::Relaxed) {
                break;
            }
            match job.run(&cancel) {
                Ok(true) => events.send(UiEvent::Macro("Macro eseguita.".into())),
                Ok(false) => {}
                Err(error) => events.send(UiEvent::Macro(format!("{error:#}"))),
            }
        }
    });
    unsafe {
        ShowWindow(window, SW_SHOWNORMAL);
        UpdateWindow(window);
    }
    let mut message = MSG::default();
    let result = loop {
        let result = unsafe { GetMessageW(&mut message, null_mut(), 0, 0) };
        if result <= 0 {
            break result;
        }
        unsafe {
            if IsDialogMessageW(window, &message) == 0 {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    };
    stop.store(true, Ordering::Relaxed);
    let _ = ui.device.send(Command::Stop);
    ui.flow.stop.store(true, Ordering::Relaxed);
    if let Some(worker) = ui.flow.worker.take() {
        let _ = worker.join();
    }
    drop(ui);
    let _ = mouse.join();
    drop(service);
    let _ = executor.join();
    ensure!(result != -1, "Coda messaggi Windows non disponibile");
    Ok(())
}

impl Ui {
    fn create(&mut self, parent: HWND, module: HINSTANCE, scale: i32) {
        let form = |widgets| Form {
            parent,
            module,
            scale,
            widgets,
        };
        let mut tabs = Vec::new();
        let mut header = form(&mut tabs);
        self.tabs = [
            header.button("Tasti e macro", EDITOR, [20, 15, 185, 30]),
            header.button("Mouse e rotelle", HARDWARE, [215, 15, 185, 30]),
            header.button("Flow da Mac", FLOW, [410, 15, 185, 30]),
        ];
        let [editor, hardware, flow] = &mut self.pages;
        self.editor = Editor::create(form(editor));
        self.hardware = Hardware::create(form(hardware));
        self.flow = Flow::create(form(flow));
        self.page(EDITOR);
        check(self.editor.enabled, self.settings.enabled);
        check(self.editor.reverse, self.settings.reverse_wheel);
        check(self.hardware.chords, self.settings.chords);
        check(self.hardware.mode_switch, self.settings.mode_switch);
        self.editor.profiles(&self.settings, "");
        self.editor.select_control();
        self.editor.load(&self.settings, None);
    }

    fn page(&self, page: usize) {
        for (index, widgets) in self.pages.iter().enumerate() {
            let active = index + 1 == page;
            for &widget in widgets {
                unsafe { ShowWindow(widget, if active { SW_SHOW } else { SW_HIDE }) };
            }
            unsafe { EnableWindow(self.tabs[index], i32::from(!active)) };
        }
    }

    fn save(&mut self, updated: Settings) -> Result<()> {
        updated.save(&self.path)?;
        self.device
            .send(Command::Settings(updated.clone()))
            .context("Servizio mouse arrestato")?;
        self.settings = updated;
        Ok(())
    }

    fn command(&mut self, id: usize, note: u32) -> Result<()> {
        match (id, note) {
            (EDITOR..=FLOW, BN_CLICKED) => self.page(id),
            (ENABLED | REVERSE | CHORDS | MODE_SWITCH, BN_CLICKED) => {
                let mut next = self.settings.clone();
                next.enabled = checked(self.editor.enabled);
                next.reverse_wheel = checked(self.editor.reverse);
                next.chords = checked(self.hardware.chords);
                next.mode_switch = checked(self.hardware.mode_switch);
                if let Err(error) = self.save(next) {
                    check(self.editor.enabled, self.settings.enabled);
                    check(self.editor.reverse, self.settings.reverse_wheel);
                    check(self.hardware.chords, self.settings.chords);
                    check(self.hardware.mode_switch, self.settings.mode_switch);
                    return Err(error);
                }
            }
            (DEVICE_CONTROL, CBN_SELCHANGE) => {
                self.editor.select_control();
                self.editor.load(&self.settings, None);
            }
            (ACTIVATION, CBN_SELCHANGE) | (PROFILE, CBN_SELCHANGE | CBN_EDITCHANGE) => {
                self.editor.load(&self.settings, None);
            }
            (STEP, LBN_SELCHANGE) => self.editor.load_step(&self.settings),
            (KIND, CBN_SELCHANGE) => self.editor.help(),
            (ADD..=DOWN, BN_CLICKED) => self.edit_macro(id)?,
            (TEST, BN_CLICKED) => {
                let (control, trigger, app) = self.editor.selection()?;
                let binding = self
                    .settings
                    .binding(control, trigger, &app)
                    .context("Aggiungi almeno un’azione.")?;
                self.jobs
                    .try_send(Job::new(binding.actions.clone(), None))
                    .ok()
                    .context("Una macro è già in attesa.")?;
            }
            (REFRESH..=SWITCH, BN_CLICKED) => {
                let command = self.hardware.command(id)?;
                label(self.hardware.status, "Lettura del mouse…");
                self.device
                    .send(command)
                    .context("Servizio mouse arrestato")?;
            }
            (CONNECT, BN_CLICKED) => self.flow.connect(&self.events),
            (DISCONNECT, BN_CLICKED) => self.flow.stop.store(true, Ordering::Relaxed),
            _ => {}
        }
        Ok(())
    }

    fn edit_macro(&mut self, id: usize) -> Result<()> {
        let (control, trigger, app) = self.editor.selection()?;
        let mut actions = self
            .settings
            .exact(control, trigger, &app)
            .map_or_else(Vec::new, |binding| binding.actions.clone());
        let index = selection(self.editor.steps, LB_GETCURSEL);
        let selected = match id {
            ADD => {
                ensure!(
                    actions.len() < 24,
                    "Una macro può contenere fino a 24 azioni."
                );
                actions.push(self.editor.action()?);
                Some(actions.len() - 1)
            }
            _ => {
                let index = index
                    .filter(|&index| index < actions.len())
                    .context("Seleziona un’azione nella lista.")?;
                match id {
                    REPLACE => {
                        actions[index] = self.editor.action()?;
                        Some(index)
                    }
                    REMOVE => {
                        actions.remove(index);
                        (!actions.is_empty()).then(|| index.min(actions.len() - 1))
                    }
                    UP if index > 0 => {
                        actions.swap(index, index - 1);
                        Some(index - 1)
                    }
                    DOWN if index + 1 < actions.len() => {
                        actions.swap(index, index + 1);
                        Some(index + 1)
                    }
                    _ => return Ok(()),
                }
            }
        };
        let mut next = self.settings.clone();
        next.set(Binding {
            control,
            trigger,
            app: app.clone(),
            actions,
        });
        self.save(next)?;
        self.editor.profiles(&self.settings, &app);
        self.editor.load(&self.settings, selected);
        label(self.editor.status, "Assegnazione salvata.");
        Ok(())
    }

    fn poll(&mut self) {
        while let Ok(event) = self.receiver.try_recv() {
            match event {
                UiEvent::Capture(text) => label(self.editor.capture, &text),
                UiEvent::Snapshot(snapshot) => {
                    label(self.editor.capture, &snapshot.capabilities);
                    self.hardware.snapshot(snapshot);
                }
                UiEvent::Offline(text) => {
                    label(self.editor.capture, &format!("MX Master 3S · {text}"));
                    self.hardware.clear(&text);
                }
                UiEvent::DeviceError(text) => {
                    label(self.hardware.status, &text);
                    label(self.editor.capture, &text);
                }
                UiEvent::Macro(text) => label(self.editor.status, &text),
                UiEvent::FlowStatus(text) => label(self.flow.status, &text),
                UiEvent::FlowEnded(text) => {
                    if let Some(worker) = self.flow.worker.take() {
                        let _ = worker.join();
                    }
                    label(self.flow.status, &text);
                    unsafe {
                        EnableWindow(self.flow.connect, 1);
                        EnableWindow(self.flow.disconnect, 0);
                    }
                }
            }
        }
    }
}

impl Editor {
    fn create(mut f: Form<'_>) -> Self {
        let enabled = f.checkbox("Attiva le personalizzazioni", ENABLED, [20, 63, 275, 24]);
        let reverse = f.checkbox(
            "Inverti la rotellina del pollice",
            REVERSE,
            [318, 63, 280, 24],
        );
        let capture = f.text("Ricerca del mouse Bluetooth o Bolt…", [20, 93, 580, 68]);
        f.text("Controllo", [20, 169, 180, 18]);
        f.text("Attivazione", [216, 169, 178, 18]);
        f.text("Profilo app · nome .exe", [412, 169, 190, 18]);
        let control = f.combo(DEVICE_CONTROL, false, [20, 190, 184, 230]);
        let trigger = f.combo(ACTIVATION, false, [216, 190, 184, 230]);
        let profile = f.combo(PROFILE, true, [412, 190, 183, 230]);
        items(control, Control::ALL.map(|control| control.label()));
        select(control, CB_SETCURSEL, 0);
        let source = f.text("", [20, 229, 575, 20]);
        let steps = f.add(
            "LISTBOX",
            "",
            WS_TABSTOP | WS_BORDER | WS_VSCROLL | LBS_NOTIFY as u32,
            STEP,
            [20, 253, 465, 125],
        );
        f.button("Sposta su", UP, [497, 253, 98, 27]);
        f.button("Sposta giù", DOWN, [497, 285, 98, 27]);
        f.button("Rimuovi", REMOVE, [497, 317, 98, 27]);
        f.button("Prova", TEST, [497, 349, 98, 27]);
        let kind = f.combo(KIND, false, [20, 397, 131, 160]);
        items(kind, ACTION_KINDS);
        select(kind, CB_SETCURSEL, 0);
        let value = f.edit("", 0, [161, 397, 434, 25]);
        let hint = f.text("", [20, 432, 575, 20]);
        f.button("Aggiungi azione", ADD, [20, 463, 149, 27]);
        f.button("Sostituisci azione", REPLACE, [179, 463, 149, 27]);
        let status = f.text("", [20, 506, 575, 36]);
        let editor = Self {
            enabled,
            control,
            trigger,
            profile,
            reverse,
            steps,
            kind,
            value,
            hint,
            source,
            status,
            capture,
        };
        editor.help();
        editor
    }

    fn select_control(&self) {
        let control = self.control();
        items(
            self.trigger,
            control.triggers().iter().map(|trigger| trigger.label()),
        );
        select(self.trigger, CB_SETCURSEL, 0);
    }

    fn control(&self) -> Control {
        selection(self.control, CB_GETCURSEL)
            .and_then(|index| Control::ALL.get(index))
            .copied()
            .unwrap_or(Control::Thumb)
    }

    fn profiles(&self, settings: &Settings, current: &str) {
        let mut apps: Vec<_> = settings
            .bindings
            .iter()
            .map(|binding| binding.app.as_str())
            .filter(|app| !app.is_empty())
            .collect();
        apps.sort_unstable();
        apps.dedup();
        items(self.profile, std::iter::once("Tutte le app").chain(apps));
        label(
            self.profile,
            if current.is_empty() {
                "Tutte le app"
            } else {
                current
            },
        );
    }

    fn selection(&self) -> Result<(Control, Trigger, String)> {
        let control = self.control();
        let trigger = selection(self.trigger, CB_GETCURSEL)
            .and_then(|index| control.triggers().get(index))
            .copied()
            .context("Scegli un’attivazione.")?;
        let profile = field(self.profile);
        let app = if profile == "Tutte le app" {
            String::new()
        } else {
            profile_name(&profile)?
        };
        Ok((control, trigger, app))
    }

    fn load(&self, settings: &Settings, selected: Option<usize>) {
        unsafe { SendMessageW(self.steps, LB_RESETCONTENT, 0, 0) };
        label(self.value, "");
        label(self.status, "");
        let Ok((control, trigger, app)) = self.selection() else {
            label(
                self.source,
                "Nome del file eseguibile, per esempio explorer.exe.",
            );
            return;
        };
        let binding = settings.exact(control, trigger, &app);
        if let Some(binding) = binding {
            for action in &binding.actions {
                add_item(self.steps, LB_ADDSTRING, &action.description());
            }
            label(self.source, "Azioni eseguite nell’ordine della lista");
        } else if settings.binding(control, trigger, &app).is_some() {
            label(
                self.source,
                "Usa il profilo Tutte le app. Aggiungi un’azione per personalizzare.",
            );
        } else {
            label(self.source, "Nessuna azione assegnata");
        }
        if let Some(index) = selected {
            select(self.steps, LB_SETCURSEL, index);
            self.load_step(settings);
        }
    }

    fn load_step(&self, settings: &Settings) {
        let Ok((control, trigger, app)) = self.selection() else {
            return;
        };
        if let Some(action) = selection(self.steps, LB_GETCURSEL)
            .and_then(|index| settings.exact(control, trigger, &app)?.actions.get(index))
        {
            let (kind, value) = match action {
                Action::Shortcut(value) => (0, value.to_owned()),
                Action::Open(value) => (1, value.to_owned()),
                Action::Wait(ms) => (2, ms.to_string()),
            };
            select(self.kind, CB_SETCURSEL, kind);
            label(self.value, &value);
            self.help();
        }
    }

    fn help(&self) {
        let text = match selection(self.kind, CB_GETCURSEL) {
            Some(1) => "Indirizzo http/https o percorso completo di un’app, file o cartella.",
            Some(2) => "Durata da 0 a 10000 millisecondi.",
            _ => "Per esempio Ctrl+C, Win+Tab, Alt+F4, Win+Ctrl+Left o Mute.",
        };
        label(self.hint, text);
    }

    fn action(&self) -> Result<Action> {
        let kind = selection(self.kind, CB_GETCURSEL).context("Scegli un tipo di azione.")?;
        actions::parse(kind, &field(self.value))
    }
}

impl Hardware {
    fn create(mut f: Form<'_>) -> Self {
        f.button("Aggiorna stato", REFRESH, [20, 64, 144, 30]);
        let status = f.text("Ricerca del mouse Bluetooth o Bolt…", [20, 107, 575, 105]);
        f.text("Risoluzione hardware", [20, 227, 236, 19]);
        let dpi = f.combo(0, true, [20, 252, 144, 284]);
        f.button("Imposta DPI", SET_DPI, [175, 250, 124, 29]);
        f.text("Rotella MagSpeed", [20, 303, 200, 19]);
        f.button("Scatti", RATCHET, [20, 328, 104, 29]);
        f.button("Libera", FREE, [134, 328, 104, 29]);
        f.button("SmartShift", SMART, [248, 328, 104, 29]);
        let threshold = f.edit("20", ES_NUMBER as u32, [365, 329, 49, 26]);
        f.text("Soglia 1–49", [425, 334, 115, 18]);
        f.text("Canali Easy-Switch", [20, 392, 285, 19]);
        let hosts = f.combo(0, false, [20, 416, 394, 160]);
        let switch = f.button("Cambia canale", SWITCH, [425, 414, 170, 29]);
        let chords = f.checkbox(
            "Accordi con la rotella principale",
            CHORDS,
            [20, 467, 325, 24],
        );
        let mode_switch = f.checkbox(
            "MagSpeed premuto a lungo per passare al Mac (canale 1)",
            MODE_SWITCH,
            [20, 499, 575, 24],
        );
        unsafe { EnableWindow(switch, 0) };
        Self {
            status,
            dpi,
            threshold,
            hosts,
            switch,
            chords,
            mode_switch,
            entries: Vec::new(),
        }
    }

    fn command(&self, id: usize) -> Result<Command> {
        Ok(match id {
            SET_DPI => Command::Dpi(
                field(self.dpi)
                    .trim()
                    .parse()
                    .context("Inserisci un numero di DPI.")?,
            ),
            RATCHET => Command::Wheel(WheelMode::Ratchet, None),
            FREE => Command::Wheel(WheelMode::Free, None),
            SMART => Command::Wheel(
                WheelMode::Smart,
                Some(
                    field(self.threshold)
                        .parse()
                        .context("Inserisci una soglia tra 1 e 49.")?,
                ),
            ),
            SWITCH => {
                let host = selection(self.hosts, CB_GETCURSEL)
                    .and_then(|index| self.entries.get(index))
                    .context("Scegli un canale.")?;
                Command::Switch(host.slot)
            }
            _ => Command::Refresh,
        })
    }

    fn snapshot(&mut self, snapshot: Snapshot) {
        label(self.status, &snapshot.summary);
        let values: Vec<_> = snapshot.values.iter().map(u16::to_string).collect();
        items(self.dpi, values.iter().map(String::as_str));
        label(
            self.dpi,
            &snapshot
                .dpi
                .map_or_else(String::new, |value| value.to_string()),
        );
        self.entries = snapshot.hosts;
        let hosts: Vec<_> = self.entries.iter().map(Host::to_string).collect();
        items(self.hosts, hosts.iter().map(String::as_str));
        if let Some(index) = self.entries.iter().position(|host| host.active) {
            select(self.hosts, CB_SETCURSEL, index);
        }
        unsafe { EnableWindow(self.switch, i32::from(!hosts.is_empty())) };
    }

    fn clear(&mut self, text: &str) {
        label(self.status, text);
        items(self.dpi, []);
        items(self.hosts, []);
        self.entries.clear();
        unsafe { EnableWindow(self.switch, 0) };
    }
}

impl Flow {
    fn create(mut f: Form<'_>) -> Self {
        f.text(
            "Avvia Flow sul Mac e inserisci l’indirizzo e il PIN che appaiono.",
            [20, 70, 575, 25],
        );
        f.text("Indirizzo Mac (o codice MX1-…)", [20, 115, 330, 18]);
        f.text("PIN", [428, 115, 150, 18]);
        let destination = f.edit("", 0, [20, 139, 392, 27]);
        let pin = f.edit("", ES_NUMBER as u32, [428, 139, 167, 27]);
        let connect = f.button("Collega al Mac", CONNECT, [20, 185, 145, 30]);
        let disconnect = f.button("Disconnetti", DISCONNECT, [177, 185, 115, 30]);
        unsafe { EnableWindow(disconnect, 0) };
        let status = f.text(
            "In attesa dell’indirizzo e del PIN del Mac.",
            [20, 245, 575, 110],
        );
        Self {
            destination,
            pin,
            status,
            connect,
            disconnect,
            ..Self::default()
        }
    }

    fn connect(&mut self, events: &Events) {
        if self.worker.is_some() {
            return;
        }
        let destination = field(self.destination);
        let pin = field(self.pin);
        if destination.trim().is_empty() {
            label(self.status, "Scrivi l’indirizzo Mac mostrato in Flow.");
            return;
        }
        self.stop.store(false, Ordering::Relaxed);
        let stop = self.stop.clone();
        let events = events.clone();
        label(self.status, "Collegamento al Mac…");
        unsafe {
            EnableWindow(self.connect, 0);
            EnableWindow(self.disconnect, 1);
        }
        self.worker = Some(thread::spawn(move || {
            let result = flow::join(&destination, &pin, &stop, |message| {
                events.send(UiEvent::FlowStatus(message.to_owned()));
            });
            let message = result.map_or_else(
                |error| format!("{error:#}"),
                |()| "Collegamento chiuso.".into(),
            );
            events.send(UiEvent::FlowEnded(message));
        }));
    }
}

struct Form<'a> {
    parent: HWND,
    module: HINSTANCE,
    scale: i32,
    widgets: &'a mut Vec<HWND>,
}

impl Form<'_> {
    fn add(&mut self, class: &str, title: &str, style: u32, id: usize, rect: [i32; 4]) -> HWND {
        let [x, y, w, h] = rect.map(|value| units(value, self.scale));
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
                self.parent,
                id as _,
                self.module,
                null(),
            )
        };
        self.widgets.push(window);
        unsafe {
            SendMessageW(
                window,
                WM_SETFONT,
                GetStockObject(DEFAULT_GUI_FONT) as usize,
                1,
            )
        };
        window
    }

    fn text(&mut self, title: &str, rect: [i32; 4]) -> HWND {
        self.add("STATIC", title, SS_NOPREFIX, 0, rect)
    }

    fn button(&mut self, title: &str, id: usize, rect: [i32; 4]) -> HWND {
        self.add("BUTTON", title, WS_TABSTOP, id, rect)
    }

    fn checkbox(&mut self, title: &str, id: usize, rect: [i32; 4]) -> HWND {
        self.add(
            "BUTTON",
            title,
            WS_TABSTOP | BS_AUTOCHECKBOX as u32,
            id,
            rect,
        )
    }

    fn edit(&mut self, title: &str, style: u32, rect: [i32; 4]) -> HWND {
        self.add(
            "EDIT",
            title,
            WS_TABSTOP | ES_AUTOHSCROLL as u32 | style,
            0,
            rect,
        )
    }

    fn combo(&mut self, id: usize, editable: bool, rect: [i32; 4]) -> HWND {
        let kind = if editable {
            CBS_DROPDOWN | CBS_AUTOHSCROLL
        } else {
            CBS_DROPDOWNLIST
        };
        self.add(
            "COMBOBOX",
            "",
            WS_TABSTOP | WS_VSCROLL | kind as u32,
            id,
            rect,
        )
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
    let notify = (wparam >> 16) as u32;
    let id = wparam & 0xffff;
    // Text updates send synchronous EDIT notifications. Only dispatch interactive
    // controls here to avoid reentering the state while it is already borrowed.
    let command = message == WM_COMMAND
        && lparam != 0
        && match id {
            DEVICE_CONTROL | ACTIVATION | KIND => notify == CBN_SELCHANGE,
            PROFILE => matches!(notify, CBN_SELCHANGE | CBN_EDITCHANGE),
            STEP => notify == LBN_SELCHANGE,
            EDITOR..=FLOW
            | ENABLED
            | REVERSE
            | CHORDS
            | MODE_SWITCH
            | ADD..=TEST
            | REFRESH..=SWITCH
            | CONNECT
            | DISCONNECT => notify == BN_CLICKED,
            _ => false,
        };
    if command || message == EVENT {
        let state = GetWindowLongPtrW(window, GWLP_USERDATA) as *mut Ui;
        if let Some(ui) = state.as_mut() {
            if command {
                if let Err(error) = ui.command(id, notify) {
                    let target = if (REFRESH..=MODE_SWITCH).contains(&id) {
                        ui.hardware.status
                    } else {
                        ui.editor.status
                    };
                    label(target, &format!("{error:#}"));
                }
            } else {
                ui.poll();
            }
            return 0;
        }
    }
    if message == WM_DESTROY {
        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
        PostQuitMessage(0);
        return 0;
    }
    DefWindowProcW(window, message, wparam, lparam)
}

fn units(value: i32, scale: i32) -> i32 {
    value * scale / 96
}

fn label(window: HWND, text: &str) {
    unsafe { SetWindowTextW(window, wide(text).as_ptr()) };
}

fn field(window: HWND) -> String {
    let mut buffer = vec![0; unsafe { GetWindowTextLengthW(window) }.max(0) as usize + 1];
    let length = unsafe { GetWindowTextW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn add_item(window: HWND, message: u32, title: &str) {
    unsafe { SendMessageW(window, message, 0, wide(title).as_ptr() as LPARAM) };
}

fn items<'a>(window: HWND, values: impl IntoIterator<Item = &'a str>) {
    unsafe { SendMessageW(window, CB_RESETCONTENT, 0, 0) };
    for value in values {
        add_item(window, CB_ADDSTRING, value);
    }
}

fn selection(window: HWND, message: u32) -> Option<usize> {
    usize::try_from(unsafe { SendMessageW(window, message, 0, 0) }).ok()
}

fn select(window: HWND, message: u32, index: usize) {
    unsafe { SendMessageW(window, message, index, 0) };
}

fn checked(window: HWND) -> bool {
    unsafe { SendMessageW(window, BM_GETCHECK, 0, 0) == 1 }
}

fn check(window: HWND, value: bool) {
    unsafe { SendMessageW(window, BM_SETCHECK, usize::from(value), 0) };
}
