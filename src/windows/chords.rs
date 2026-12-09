use std::cell::RefCell;
use std::mem::size_of;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use anyhow::{ensure, Result};
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, POINT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use super::actions::{self, key_input};
use super::{mouse_input, send_button, Events, UiEvent};
use crate::flow::Button;

pub const BACK: u8 = 1;
pub const FORWARD: u8 = 2;

#[derive(Default)]
pub struct Chords {
    available: AtomicBool,
    active: AtomicBool,
    // Bits 0-1 are held buttons. Bits 2-3 mark presses used by a chord.
    sides: AtomicU8,
}

impl Chords {
    pub fn available(&self) -> bool {
        self.available.load(Ordering::Acquire)
    }

    pub fn activate(&self, active: bool) {
        self.active
            .store(active && self.available(), Ordering::Release);
        if !active {
            self.sides.store(0, Ordering::Release);
        }
    }

    #[allow(deprecated)] // Keep the project's Rust 1.85 compatibility.
    pub fn buttons(&self, held: u8) -> u8 {
        let old = self
            .sides
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                Some(held | (state & (held << 2)))
            })
            .unwrap();
        (old >> 2) & !held
    }

    pub fn consume_back(&self) -> bool {
        self.active.load(Ordering::Acquire) && self.consume(BACK)
    }

    #[allow(deprecated)] // Keep the project's Rust 1.85 compatibility.
    fn consume(&self, button: u8) -> bool {
        self.sides
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                (state & button != 0).then_some(state | (button << 2))
            })
            .is_ok()
    }
}

enum Effect {
    RightDown,
    RightUp,
    RightClick,
    Switch(i32),
    FinishSwitch,
    Volume(i32),
    Zoom(i32),
    Mute,
}

#[derive(Default)]
enum Right {
    #[default]
    Idle,
    Pending(POINT),
    Drag,
    Switch,
    Consumed,
}

struct Hook {
    state: Arc<Chords>,
    effects: Sender<Effect>,
    right: Right,
    middle_muted: bool,
    switch_delta: i32,
    volume_delta: i32,
}

impl Hook {
    fn emit(&self, effect: Effect) {
        let _ = self.effects.send(effect);
    }

    fn update(&mut self, message: u32, point: POINT, delta: i32) -> bool {
        let active = self.state.active.load(Ordering::Acquire);
        match message {
            WM_RBUTTONDOWN if active => {
                self.right = Right::Pending(point);
                self.switch_delta = 0;
                true
            }
            WM_RBUTTONUP => match std::mem::take(&mut self.right) {
                Right::Pending(_) => {
                    self.emit(Effect::RightClick);
                    true
                }
                Right::Switch => {
                    self.emit(Effect::FinishSwitch);
                    true
                }
                Right::Drag => {
                    self.emit(Effect::RightUp);
                    true
                }
                Right::Consumed => true,
                _ => false,
            },
            WM_MOUSEMOVE => {
                if let Right::Pending(origin) = self.right {
                    if origin.x.abs_diff(point.x).max(origin.y.abs_diff(point.y)) >= 5 {
                        self.right = Right::Drag;
                        self.emit(Effect::RightDown);
                    }
                }
                false
            }
            WM_MBUTTONDOWN if active && self.state.consume_back() => {
                self.middle_muted = true;
                self.emit(Effect::Mute);
                true
            }
            WM_MBUTTONUP => std::mem::take(&mut self.middle_muted),
            WM_MOUSEWHEEL if active && delta != 0 => {
                if matches!(self.right, Right::Pending(_) | Right::Switch) {
                    self.right = Right::Switch;
                    let steps = wheel_steps(&mut self.switch_delta, delta);
                    if steps != 0 {
                        self.emit(Effect::Switch(steps));
                    }
                } else if self.state.consume(BACK) {
                    let steps = wheel_steps(&mut self.volume_delta, delta);
                    if steps != 0 {
                        self.emit(Effect::Volume(steps));
                    }
                } else if self.state.consume(FORWARD) {
                    self.emit(Effect::Zoom(delta));
                } else {
                    return false;
                }
                true
            }
            _ => false,
        }
    }

    fn cancel_switch(&mut self) {
        if matches!(self.right, Right::Switch) {
            self.right = Right::Consumed;
            self.emit(Effect::FinishSwitch);
        }
    }
}

fn wheel_steps(remainder: &mut i32, delta: i32) -> i32 {
    if *remainder != 0 && remainder.signum() != delta.signum() {
        *remainder = 0;
    }
    let count = *remainder + delta;
    *remainder = count % 120;
    (count / 120).clamp(-4, 4)
}

thread_local! {
    static HOOK: RefCell<Option<Hook>> = const { RefCell::new(None) };
}

unsafe extern "system" fn mouse_hook(code: i32, message: WPARAM, param: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = &*(param as *const MSLLHOOKSTRUCT);
        if event.flags & LLMHF_INJECTED == 0 {
            let swallowed = HOOK.with(|hook| {
                hook.borrow_mut().as_mut().is_some_and(|hook| {
                    hook.update(
                        message as u32,
                        event.pt,
                        i32::from((event.mouseData >> 16) as i16),
                    )
                })
            });
            if swallowed {
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, message, param)
}

pub struct Service {
    thread_id: u32,
    input: Option<JoinHandle<()>>,
    output: Option<JoinHandle<()>>,
}

impl Service {
    pub fn start(state: Arc<Chords>, events: Events) -> Result<Self> {
        let (ready, result) = mpsc::sync_channel(0);
        let (effects, output) = mpsc::channel();
        let input = thread::spawn(move || {
            let handle = unsafe {
                SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook), GetModuleHandleW(null()), 0)
            };
            let mut message = MSG::default();
            if handle.is_null() {
                let _ = ready.send(None);
                return;
            }
            // Create the thread message queue before reporting readiness.
            unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE) };
            let timer = unsafe { SetTimer(null_mut(), 0, 100, None) };
            HOOK.with(|hook| {
                *hook.borrow_mut() = Some(Hook {
                    state: state.clone(),
                    effects,
                    right: Right::Idle,
                    middle_muted: false,
                    switch_delta: 0,
                    volume_delta: 0,
                });
            });
            state.available.store(true, Ordering::Release);
            let _ = ready.send(Some(unsafe { GetCurrentThreadId() }));
            while unsafe { GetMessageW(&mut message, null_mut(), 0, 0) } > 0 {
                if message.message == WM_TIMER && !state.active.load(Ordering::Acquire) {
                    HOOK.with(|hook| {
                        if let Some(hook) = hook.borrow_mut().as_mut() {
                            hook.cancel_switch();
                        }
                    });
                }
                unsafe { DispatchMessageW(&message) };
            }
            unsafe {
                KillTimer(null_mut(), timer);
                UnhookWindowsHookEx(handle);
            }
            state.available.store(false, Ordering::Release);
            HOOK.with(|hook| {
                if let Some(hook) = hook.borrow_mut().take() {
                    if matches!(hook.right, Right::Drag) {
                        hook.emit(Effect::RightUp);
                    }
                }
            });
        });
        let Some(thread_id) = result.recv().ok().flatten() else {
            let _ = input.join();
            anyhow::bail!("Gli accordi con la rotella non sono disponibili in questa sessione.");
        };
        let output = thread::spawn(move || {
            let mut keys = KeyState::default();
            while let Ok(effect) = output.recv() {
                if let Err(error) = keys.apply(effect) {
                    let _ = keys.finish_switch();
                    events.send(UiEvent::Macro(format!("{error:#}")));
                }
            }
        });
        Ok(Self {
            thread_id,
            input: Some(input),
            output: Some(output),
        })
    }
}

impl Drop for Service {
    fn drop(&mut self) {
        unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0) };
        if let Some(input) = self.input.take() {
            let _ = input.join();
        }
        if let Some(output) = self.output.take() {
            let _ = output.join();
        }
    }
}

#[derive(Default)]
struct KeyState {
    alt: bool,
}

impl KeyState {
    fn finish_switch(&mut self) -> Result<()> {
        if self.alt {
            send(&[key_input(VK_LMENU, true)])?;
            self.alt = false;
        }
        Ok(())
    }

    fn apply(&mut self, effect: Effect) -> Result<()> {
        match effect {
            Effect::RightDown => send_button(Button::Right, true),
            Effect::RightUp => send_button(Button::Right, false),
            Effect::RightClick => send(&[
                mouse_input(MOUSEEVENTF_RIGHTDOWN, 0, 0, 0),
                mouse_input(MOUSEEVENTF_RIGHTUP, 0, 0, 0),
            ]),
            Effect::Switch(steps) => {
                if !self.alt && !key_down(VK_MENU) {
                    send(&[key_input(VK_LMENU, false)])?;
                    self.alt = true;
                }
                let reverse = steps < 0 && !key_down(VK_SHIFT);
                for _ in 0..steps.unsigned_abs() {
                    let tab = [key_input(VK_TAB, false), key_input(VK_TAB, true)];
                    if reverse {
                        held_key(VK_LSHIFT, &tab)?;
                    } else {
                        send(&tab)?;
                    }
                }
                Ok(())
            }
            Effect::FinishSwitch => self.finish_switch(),
            Effect::Volume(steps) => {
                let shortcut = if steps > 0 { "VolUp" } else { "VolDown" };
                for _ in 0..steps.unsigned_abs() {
                    actions::press(shortcut)?;
                }
                Ok(())
            }
            Effect::Zoom(delta) => {
                let wheel = [mouse_input(MOUSEEVENTF_WHEEL, 0, 0, delta as u32)];
                if key_down(VK_CONTROL) {
                    send(&wheel)
                } else {
                    held_key(VK_LCONTROL, &wheel)
                }
            }
            Effect::Mute => actions::press("Mute"),
        }
    }
}

impl Drop for KeyState {
    fn drop(&mut self) {
        let _ = self.finish_switch();
    }
}

fn held_key(key: u16, middle: &[INPUT]) -> Result<()> {
    let mut batch = Vec::with_capacity(middle.len() + 2);
    batch.push(key_input(key, false));
    batch.extend_from_slice(middle);
    batch.push(key_input(key, true));
    let result = send(&batch);
    if result.is_err() {
        let _ = send(&[key_input(key, true)]);
    }
    result
}

fn send(inputs: &[INPUT]) -> Result<()> {
    ensure!(
        unsafe {
            SendInput(
                inputs.len() as u32,
                inputs.as_ptr(),
                size_of::<INPUT>() as i32,
            )
        } == inputs.len() as u32,
        "Windows ha rifiutato l’accordo nella finestra attiva."
    );
    Ok(())
}

fn key_down(code: u16) -> bool {
    unsafe { GetAsyncKeyState(i32::from(code)) < 0 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_an_ordinary_right_click_and_finishes_a_switch_on_release() {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Chords::default());
        state.available.store(true, Ordering::Relaxed);
        state.activate(true);
        let mut hook = Hook {
            state,
            effects: tx,
            right: Right::Idle,
            middle_muted: false,
            switch_delta: 0,
            volume_delta: 0,
        };
        let point = POINT::default();
        assert!(hook.update(WM_RBUTTONDOWN, point, 0));
        assert!(hook.update(WM_RBUTTONUP, point, 0));
        assert!(matches!(rx.try_recv(), Ok(Effect::RightClick)));
        assert!(hook.update(WM_RBUTTONDOWN, point, 0));
        assert!(hook.update(WM_MOUSEWHEEL, point, 60));
        assert!(rx.try_recv().is_err());
        assert!(hook.update(WM_MOUSEWHEEL, point, 60));
        assert!(matches!(rx.try_recv(), Ok(Effect::Switch(1))));
        assert!(hook.update(WM_RBUTTONUP, point, 0));
        assert!(matches!(rx.try_recv(), Ok(Effect::FinishSwitch)));
    }

    #[test]
    fn side_chords_route_volume_mute_and_zoom_and_leave_other_scrolling_alone() {
        let (tx, rx) = mpsc::channel();
        let state = Arc::new(Chords::default());
        state.available.store(true, Ordering::Relaxed);
        state.activate(true);
        let mut hook = Hook {
            state: state.clone(),
            effects: tx,
            right: Right::Idle,
            middle_muted: false,
            switch_delta: 0,
            volume_delta: 0,
        };
        let point = POINT::default();
        assert!(!hook.update(WM_MOUSEWHEEL, point, 120));
        state.buttons(BACK);
        assert!(hook.update(WM_MOUSEWHEEL, point, -120));
        assert!(matches!(rx.try_recv(), Ok(Effect::Volume(-1))));
        assert!(hook.update(WM_MBUTTONDOWN, point, 0));
        assert!(matches!(rx.try_recv(), Ok(Effect::Mute)));
        assert_eq!(state.buttons(FORWARD), BACK);
        assert!(hook.update(WM_MBUTTONUP, point, 0));
        assert!(hook.update(WM_MOUSEWHEEL, point, 37));
        assert!(matches!(rx.try_recv(), Ok(Effect::Zoom(37))));
        assert_eq!(state.buttons(0), FORWARD);
    }

    #[test]
    fn consumes_only_the_side_press_used_as_modifier() {
        let state = Chords::default();
        state.available.store(true, Ordering::Relaxed);
        state.activate(true);
        assert_eq!(state.buttons(BACK | FORWARD), 0);
        assert!(state.consume_back());
        assert_eq!(state.buttons(BACK), 0);
        assert_eq!(state.buttons(0), BACK);
        assert!(!state.consume_back());
    }
}
