use std::env;
use std::path::Path;
use std::ptr::{null, null_mut};

use anyhow::{bail, Context, Result};
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
};

use super::wide;

const RUN_KEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "MXControl";

pub fn sync(enabled: bool) -> Result<()> {
    if enabled {
        let exe = env::current_exe().context("Percorso dell’eseguibile non disponibile")?;
        let command = launch_command(&exe);
        write_run_value(&command)
    } else {
        delete_run_value()
    }
}

fn launch_command(exe: &Path) -> String {
    format!("\"{}\" --background", normalize_exe_path(exe))
}

fn normalize_exe_path(exe: &Path) -> String {
    let raw = exe.to_string_lossy();
    if let Some(unc) = raw.strip_prefix("\\\\?\\UNC\\") {
        return format!("\\\\{unc}");
    }
    if let Some(local) = raw.strip_prefix("\\\\?\\") {
        return local.to_owned();
    }
    raw.into_owned()
}

fn read_run_value(key: HKEY) -> Option<String> {
    let name = wide(VALUE_NAME);
    let mut kind = 0u32;
    let mut bytes = 0u32;
    let query = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            null(),
            &mut kind,
            null_mut(),
            &mut bytes,
        )
    };
    if query != ERROR_SUCCESS || kind != REG_SZ || bytes < 2 || bytes % 2 != 0 {
        return None;
    }
    let mut buffer = vec![0u16; (bytes / 2) as usize];
    let status = unsafe {
        RegQueryValueExW(
            key,
            name.as_ptr(),
            null(),
            &mut kind,
            buffer.as_mut_ptr().cast(),
            &mut bytes,
        )
    };
    if status != ERROR_SUCCESS || kind != REG_SZ {
        return None;
    }
    let len = buffer
        .iter()
        .position(|&unit| unit == 0)
        .unwrap_or(buffer.len());
    Some(String::from_utf16_lossy(&buffer[..len]))
}

fn write_run_value(command: &str) -> Result<()> {
    let subkey = wide(RUN_KEY);
    let mut key: HKEY = null_mut();
    let status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_QUERY_VALUE | KEY_SET_VALUE,
            null(),
            &mut key,
            null_mut(),
        )
    };
    if status != ERROR_SUCCESS {
        bail!("Impossibile aggiornare l’avvio automatico utente (codice {status}).");
    }
    let result = (|| {
        if read_run_value(key).as_deref() == Some(command) {
            return Ok(());
        }
        let name = wide(VALUE_NAME);
        let value = wide(command);
        let status = unsafe {
            RegSetValueExW(
                key,
                name.as_ptr(),
                0,
                REG_SZ,
                value.as_ptr().cast(),
                (value.len() * std::mem::size_of::<u16>()) as u32,
            )
        };
        if status != ERROR_SUCCESS {
            bail!("Impossibile salvare l’avvio automatico utente (codice {status}).");
        }
        Ok(())
    })();
    unsafe { RegCloseKey(key) };
    result
}

fn delete_run_value() -> Result<()> {
    let subkey = wide(RUN_KEY);
    let mut key: HKEY = null_mut();
    let status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            subkey.as_ptr(),
            0,
            KEY_SET_VALUE,
            &mut key,
        )
    };
    if status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if status != ERROR_SUCCESS {
        bail!("Impossibile aprire la chiave di avvio automatico (codice {status}).");
    }
    let name = wide(VALUE_NAME);
    let delete_status = unsafe { RegDeleteValueW(key, name.as_ptr()) };
    unsafe { RegCloseKey(key) };
    if delete_status != ERROR_SUCCESS && delete_status != ERROR_FILE_NOT_FOUND {
        bail!("Impossibile rimuovere l’avvio automatico utente (codice {delete_status}).");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn launch_command_quotes_spaces_and_strips_verbatim_prefix() {
        let local = Path::new(r"\\?\C:\Users\Mario Rossi\MX Control\mx-control-windows-x64.exe");
        assert_eq!(
            launch_command(local),
            r#""C:\Users\Mario Rossi\MX Control\mx-control-windows-x64.exe" --background"#
        );

        let unc = Path::new(r"\\?\UNC\server\share\mx-control.exe");
        assert_eq!(
            launch_command(unc),
            r#""\\server\share\mx-control.exe" --background"#
        );

        let plain = Path::new(r"D:\Tools\mx-control.exe");
        assert_eq!(
            launch_command(plain),
            r#""D:\Tools\mx-control.exe" --background"#
        );
    }
}
