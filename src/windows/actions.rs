use std::mem::size_of;
use std::path::Path;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use anyhow::{bail, ensure, Context, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HWND};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::*;
use windows_sys::Win32::UI::Shell::ShellExecuteW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetForegroundWindow, GetWindowThreadProcessId, SW_SHOWNORMAL,
};

use super::profiles::Action;
use super::wide;

pub const ACTION_KINDS: [&str; 3] = ["Scorciatoia", "Apri risorsa", "Attendi (ms)"];

pub fn parse(kind: usize, value: &str) -> Result<Action> {
    let value = value.trim();
    let action = match kind {
        0 => Action::Shortcut(value.into()),
        1 => Action::Open(value.into()),
        2 => Action::Wait(
            value
                .parse()
                .context("Inserisci i millisecondi di attesa.")?,
        ),
        _ => bail!("Scegli un tipo di azione."),
    };
    validate(&action)?;
    Ok(action)
}

fn validate(action: &Action) -> Result<()> {
    match action {
        Action::Shortcut(value) => {
            shortcut(value)?;
        }
        Action::Open(value) => {
            let url = value.starts_with("https://") || value.starts_with("http://");
            ensure!(
                !value.chars().any(char::is_control) && (url || Path::new(value).is_absolute()),
                "Inserisci un percorso assoluto o un indirizzo http/https."
            );
        }
        Action::Wait(ms) => ensure!(*ms <= 10_000, "L’attesa va da 0 a 10000 ms."),
    }
    Ok(())
}

pub fn execute(steps: &[Action], cancelled: &AtomicBool) -> Result<()> {
    for step in steps {
        validate(step)?;
    }
    for step in steps {
        if cancelled.load(Ordering::Relaxed) {
            break;
        }
        match step {
            Action::Shortcut(value) => press(value)?,
            Action::Open(value) => {
                let path = wide(value);
                let result = unsafe {
                    ShellExecuteW(
                        null_mut(),
                        null(),
                        path.as_ptr(),
                        null(),
                        null(),
                        SW_SHOWNORMAL,
                    )
                };
                ensure!(result as isize > 32, "Windows non ha aperto la risorsa.");
            }
            Action::Wait(ms) => {
                let mut remaining = *ms;
                while remaining > 0 && !cancelled.load(Ordering::Relaxed) {
                    let slice = remaining.min(50);
                    std::thread::sleep(Duration::from_millis(slice));
                    remaining -= slice;
                }
            }
        }
    }
    Ok(())
}

pub fn foreground() -> HWND {
    unsafe { GetForegroundWindow() }
}

pub fn app_name(window: HWND) -> Option<String> {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut path = [0; 1024];
        let mut len = path.len() as u32;
        let read = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if read == 0 {
            return None;
        }
        let image = String::from_utf16_lossy(&path[..len as usize]);
        Path::new(&image)
            .file_name()?
            .to_str()
            .map(str::to_ascii_lowercase)
    }
}

fn shortcut(value: &str) -> Result<(Vec<u16>, u16)> {
    let mut pieces = value.split('+').map(str::trim).peekable();
    let mut modifiers = Vec::new();
    while let Some(piece) = pieces.next() {
        let token = piece.to_ascii_uppercase();
        if pieces.peek().is_none() {
            let key = match token.as_str() {
                "LEFT" | "SINISTRA" => VK_LEFT,
                "RIGHT" | "DESTRA" => VK_RIGHT,
                "UP" | "SU" => VK_UP,
                "DOWN" | "GIÙ" => VK_DOWN,
                "TAB" => VK_TAB,
                "ENTER" | "INVIO" => VK_RETURN,
                "ESC" => VK_ESCAPE,
                "SPACE" | "SPAZIO" => VK_SPACE,
                "BACKSPACE" => VK_BACK,
                "DELETE" | "CANC" => VK_DELETE,
                "HOME" => VK_HOME,
                "END" | "FINE" => VK_END,
                "PAGEUP" => VK_PRIOR,
                "PAGEDOWN" => VK_NEXT,
                "INSERT" => VK_INSERT,
                "VOLUP" => VK_VOLUME_UP,
                "VOLDOWN" => VK_VOLUME_DOWN,
                "MUTE" => VK_VOLUME_MUTE,
                "PLAYPAUSE" => VK_MEDIA_PLAY_PAUSE,
                "NEXTTRACK" => VK_MEDIA_NEXT_TRACK,
                "PREVTRACK" => VK_MEDIA_PREV_TRACK,
                key if key.len() == 1 && key.as_bytes()[0].is_ascii_alphanumeric() => {
                    u16::from(key.as_bytes()[0])
                }
                key if key.starts_with('F') => {
                    let number = key[1..]
                        .parse::<u16>()
                        .ok()
                        .filter(|n| (1..=24).contains(n));
                    VK_F1 + number.context("Usa un tasto funzione da F1 a F24.")? - 1
                }
                _ => bail!("Tasto «{piece}» sconosciuto. Esempi: Ctrl+C, Win+Tab, F4."),
            };
            return Ok((modifiers, key));
        }
        let modifier = match token.as_str() {
            "CTRL" => VK_CONTROL,
            "ALT" => VK_MENU,
            "SHIFT" => VK_SHIFT,
            "WIN" => VK_LWIN,
            _ => bail!("Modificatore «{piece}» sconosciuto. Usa Ctrl, Alt, Shift o Win."),
        };
        ensure!(!modifiers.contains(&modifier), "Modificatore ripetuto.");
        modifiers.push(modifier);
    }
    bail!("Inserisci una scorciatoia.")
}

pub fn press(value: &str) -> Result<()> {
    let (mut modifiers, key) = shortcut(value)?;
    let pressed = |code| unsafe { GetAsyncKeyState(i32::from(code)) < 0 };
    modifiers.retain(|&modifier| !pressed(modifier) && !(modifier == VK_LWIN && pressed(VK_RWIN)));
    ensure!(!pressed(key), "Rilascia il tasto della scorciatoia.");
    modifiers.push(key);
    let inputs: Vec<_> = modifiers
        .iter()
        .map(|&code| key_input(code, false))
        .chain(modifiers.iter().rev().map(|&code| key_input(code, true)))
        .collect();
    let count = unsafe {
        SendInput(
            inputs.len() as u32,
            inputs.as_ptr(),
            size_of::<INPUT>() as i32,
        )
    } as usize;
    if count != inputs.len() {
        let pressed_count = count.min(modifiers.len());
        let released_count = count.saturating_sub(modifiers.len());
        let release: Vec<_> = modifiers[..pressed_count - released_count]
            .iter()
            .rev()
            .map(|&code| key_input(code, true))
            .collect();
        if !release.is_empty() {
            unsafe {
                SendInput(
                    release.len() as u32,
                    release.as_ptr(),
                    size_of::<INPUT>() as i32,
                )
            };
        }
        bail!("Windows ha rifiutato la scorciatoia nella finestra attiva.");
    }
    Ok(())
}

pub(super) fn key_input(code: u16, up: bool) -> INPUT {
    let extended = matches!(code, VK_LWIN | VK_PRIOR..=VK_DOWN | VK_INSERT | VK_DELETE | VK_VOLUME_MUTE..=VK_MEDIA_PLAY_PAUSE);
    INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: code,
                dwFlags: (if extended { KEYEVENTF_EXTENDEDKEY } else { 0 })
                    | (if up { KEYEVENTF_KEYUP } else { 0 }),
                ..KEYBDINPUT::default()
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_shortcuts_and_rejects_non_modifiers_in_chords() {
        assert_eq!(
            shortcut(" Win + Ctrl + Left ").unwrap(),
            (vec![VK_LWIN, VK_CONTROL], VK_LEFT)
        );
        assert_eq!(shortcut("F24").unwrap().1, VK_F24);
        for invalid in ["Ctrl+", "Ctrl+Ctrl+C", "C+X", "F25", "MadeUp"] {
            assert!(shortcut(invalid).is_err(), "{invalid}");
        }
    }
}
