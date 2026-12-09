use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Control {
    Thumb,
    Back,
    Forward,
    Middle,
    Mode,
    ThumbWheel,
}

impl Control {
    pub const ALL: [Self; 6] = [
        Self::Thumb,
        Self::Back,
        Self::Forward,
        Self::Middle,
        Self::Mode,
        Self::ThumbWheel,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Thumb => "Sotto il pollice",
            Self::Back => "Laterale Indietro",
            Self::Forward => "Laterale Avanti",
            Self::Middle => "Clic della rotella",
            Self::Mode => "Sopra la rotella",
            Self::ThumbWheel => "Rotellina del pollice",
        }
    }

    pub fn cid(self) -> Option<u16> {
        match self {
            Self::Thumb => Some(0x00c3),
            Self::Back => Some(0x0053),
            Self::Forward => Some(0x0056),
            Self::Middle => Some(0x0052),
            Self::Mode => Some(0x00c4),
            Self::ThumbWheel => None,
        }
    }

    pub fn triggers(self) -> &'static [Trigger] {
        if self == Self::ThumbWheel {
            &[Trigger::Left, Trigger::Right]
        } else {
            &[
                Trigger::Click,
                Trigger::Hold,
                Trigger::Up,
                Trigger::Down,
                Trigger::Left,
                Trigger::Right,
            ]
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Trigger {
    Click,
    Hold,
    Up,
    Down,
    Left,
    Right,
}

impl Trigger {
    pub fn label(self) -> &'static str {
        match self {
            Self::Click => "Clic breve",
            Self::Hold => "Pressione lunga",
            Self::Up => "↑ Su",
            Self::Down => "↓ Giù",
            Self::Left => "← Sinistra",
            Self::Right => "→ Destra",
        }
    }

    pub fn is_direction(self) -> bool {
        !matches!(self, Self::Click | Self::Hold)
    }
}

#[derive(Clone, Debug, Deserialize, Eq, PartialEq, Serialize)]
#[serde(tag = "azione", content = "valore", rename_all = "snake_case")]
pub enum Action {
    Shortcut(String),
    Open(String),
    Wait(u64),
}

impl Action {
    pub fn description(&self) -> String {
        match self {
            Self::Shortcut(value) => format!("Scorciatoia  ·  {value}"),
            Self::Open(value) => format!("Apri  ·  {value}"),
            Self::Wait(ms) => format!("Attendi  ·  {ms} ms"),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct Binding {
    pub control: Control,
    pub trigger: Trigger,
    pub app: String,
    pub actions: Vec<Action>,
}

impl Binding {
    pub fn matches(&self, control: Control, trigger: Trigger, app: &str) -> bool {
        self.control == control && self.trigger == trigger && self.app.eq_ignore_ascii_case(app)
    }
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Settings {
    pub enabled: bool,
    pub reverse_wheel: bool,
    pub bindings: Vec<Binding>,
}

impl Default for Settings {
    fn default() -> Self {
        let bindings = [
            (Trigger::Click, "Win+Tab"),
            (Trigger::Hold, "Win+D"),
            (Trigger::Up, "Win+Up"),
            (Trigger::Down, "Win+M"),
            (Trigger::Left, "Win+Ctrl+Left"),
            (Trigger::Right, "Win+Ctrl+Right"),
        ]
        .into_iter()
        .map(|(trigger, shortcut)| Binding {
            control: Control::Thumb,
            trigger,
            app: String::new(),
            actions: vec![Action::Shortcut(shortcut.into())],
        })
        .collect();
        Self {
            enabled: false,
            reverse_wheel: false,
            bindings,
        }
    }
}

impl Settings {
    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => {
                serde_json::from_slice(&data).context("Il profilo Windows contiene dati non validi")
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error).context("Lettura del profilo Windows"),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        fs::create_dir_all(path.parent().context("Cartella profilo non disponibile")?)?;
        let pending = path.with_extension("tmp");
        fs::write(&pending, serde_json::to_vec_pretty(self)?)?;
        fs::rename(pending, path).context("Salvataggio del profilo Windows")
    }

    pub fn exact(&self, control: Control, trigger: Trigger, app: &str) -> Option<&Binding> {
        self.bindings
            .iter()
            .find(|binding| binding.matches(control, trigger, app))
    }

    pub fn binding(&self, control: Control, trigger: Trigger, app: &str) -> Option<&Binding> {
        self.exact(control, trigger, app)
            .or_else(|| self.exact(control, trigger, ""))
    }

    pub fn set(&mut self, binding: Binding) {
        self.bindings
            .retain(|entry| !entry.matches(binding.control, binding.trigger, &binding.app));
        if !binding.actions.is_empty() {
            self.bindings.push(binding);
        }
    }
}

pub fn settings_path() -> Result<PathBuf> {
    let local = std::env::var_os("LOCALAPPDATA").context("Cartella AppData non disponibile")?;
    Ok(PathBuf::from(local).join("MX Control").join("windows.json"))
}

pub fn profile_name(value: &str) -> Result<String> {
    let name = value.trim();
    ensure!(
        name.is_empty()
            || (name.to_ascii_lowercase().ends_with(".exe")
                && name.len() > 4
                && !name.contains(['\\', '/', ':', '*', '?', '"', '<', '>', '|', '\0'])),
        "Inserisci il nome dell’eseguibile, per esempio explorer.exe."
    );
    Ok(name.to_ascii_lowercase())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_profile_overrides_only_its_assigned_trigger() {
        let mut settings = Settings::default();
        let action = Action::Shortcut("Ctrl+F".into());
        let mut override_binding = Binding {
            control: Control::Thumb,
            trigger: Trigger::Click,
            app: "notepad.exe".into(),
            actions: vec![action.clone()],
        };
        settings.set(override_binding.clone());
        assert_eq!(
            settings
                .binding(Control::Thumb, Trigger::Click, "Notepad.EXE")
                .unwrap()
                .actions,
            [action]
        );
        assert!(settings
            .binding(Control::Thumb, Trigger::Click, "explorer.exe")
            .unwrap()
            .app
            .is_empty());
        assert!(settings
            .binding(Control::Thumb, Trigger::Hold, "notepad.exe")
            .unwrap()
            .app
            .is_empty());
        override_binding.actions.clear();
        settings.set(override_binding);
        assert!(settings
            .binding(Control::Thumb, Trigger::Click, "notepad.exe")
            .unwrap()
            .app
            .is_empty());
    }
}
