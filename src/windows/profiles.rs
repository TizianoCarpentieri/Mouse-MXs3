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
    #[serde(default = "on_by_default")]
    pub chords: bool,
    #[serde(default = "on_by_default")]
    pub mode_switch: bool,
    #[serde(default = "on_by_default")]
    pub launch_at_login: bool,
    pub bindings: Vec<Binding>,
    #[serde(default)]
    defaults_revision: u8,
}

const DEFAULTS_REVISION: u8 = 1;

fn on_by_default() -> bool {
    true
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
        .map(|(trigger, shortcut)| shortcut_binding(Control::Thumb, trigger, "", shortcut))
        .collect();
        let mut settings = Self {
            enabled: true,
            reverse_wheel: false,
            chords: true,
            mode_switch: true,
            launch_at_login: true,
            bindings,
            defaults_revision: 0,
        };
        settings.add_default_bindings();
        settings
    }
}

impl Settings {
    fn add_default_bindings(&mut self) -> bool {
        if self.defaults_revision >= DEFAULTS_REVISION {
            return false;
        }

        for (control, shortcut) in [(Control::Back, "Win+E"), (Control::Forward, "Win+Shift+S")] {
            if !self
                .bindings
                .iter()
                .any(|binding| binding.control == control)
            {
                self.bindings
                    .push(shortcut_binding(control, Trigger::Hold, "", shortcut));
            }
        }
        if !self
            .bindings
            .iter()
            .any(|binding| binding.control == Control::ThumbWheel)
        {
            for app in ["msedge.exe", "chrome.exe", "firefox.exe"] {
                self.bindings.extend([
                    shortcut_binding(Control::ThumbWheel, Trigger::Left, app, "Ctrl+PageUp"),
                    shortcut_binding(Control::ThumbWheel, Trigger::Right, app, "Ctrl+PageDown"),
                ]);
            }
        }
        self.defaults_revision = DEFAULTS_REVISION;
        true
    }

    pub fn load(path: &Path) -> Result<Self> {
        match fs::read(path) {
            Ok(data) => {
                let mut settings: Self = serde_json::from_slice(&data)
                    .context("Il profilo Windows contiene dati non validi")?;
                if settings.add_default_bindings() {
                    // A read-only profile can still use the defaults for this session.
                    let _ = settings.save(path);
                }
                Ok(settings)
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

fn shortcut_binding(control: Control, trigger: Trigger, app: &str, shortcut: &str) -> Binding {
    Binding {
        control,
        trigger,
        app: app.into(),
        actions: vec![Action::Shortcut(shortcut.into())],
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
    fn defaults_use_the_side_wheel_in_browsers_and_keep_horizontal_scroll_elsewhere() {
        let settings = Settings::default();
        assert!(settings.enabled);
        let wheel = Control::ThumbWheel;
        for app in ["msedge.exe", "chrome.exe", "firefox.exe"] {
            assert_eq!(
                settings.binding(wheel, Trigger::Left, app).unwrap().actions,
                [Action::Shortcut("Ctrl+PageUp".into())]
            );
            assert_eq!(
                settings
                    .binding(wheel, Trigger::Right, app)
                    .unwrap()
                    .actions,
                [Action::Shortcut("Ctrl+PageDown".into())]
            );
        }
        assert!(settings
            .binding(wheel, Trigger::Right, "excel.exe")
            .is_none());
        assert!(settings
            .binding(Control::Middle, Trigger::Click, "")
            .is_none());
        assert!(settings
            .binding(Control::Back, Trigger::Click, "")
            .is_none());
    }

    #[test]
    fn upgrade_respects_custom_bindings_pause_and_removal_of_new_presets() {
        let mut settings: Settings = serde_json::from_str(
            r#"{
            "enabled": false,
            "reverse_wheel": true,
            "bindings": [
                {"control": "thumb_wheel", "trigger": "right", "app": "",
                 "actions": [{"azione": "shortcut", "valore": "VolUp"}]},
                {"control": "back", "trigger": "click", "app": "",
                 "actions": [{"azione": "shortcut", "valore": "Alt+Tab"}]}
            ]
        }"#,
        )
        .unwrap();
        assert!(settings.add_default_bindings());
        assert!(!settings.enabled);
        assert!(settings.reverse_wheel);
        assert!(settings.launch_at_login);
        assert!(settings.exact(Control::Back, Trigger::Hold, "").is_none());
        assert!(settings
            .exact(Control::ThumbWheel, Trigger::Right, "chrome.exe")
            .is_none());
        assert_eq!(
            settings
                .binding(Control::ThumbWheel, Trigger::Right, "chrome.exe")
                .unwrap()
                .actions,
            [Action::Shortcut("VolUp".into())]
        );
        assert!(settings
            .exact(Control::Forward, Trigger::Hold, "")
            .is_some());
        settings
            .bindings
            .retain(|binding| binding.control != Control::Forward);
        assert!(!settings.add_default_bindings());
        assert!(settings
            .exact(Control::Forward, Trigger::Hold, "")
            .is_none());
    }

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

    #[test]
    fn launch_at_login_defaults_on_and_preserves_manual_disable() {
        assert!(Settings::default().launch_at_login);
        let disabled: Settings = serde_json::from_str(
            r#"{
            "enabled": true,
            "reverse_wheel": false,
            "launch_at_login": false,
            "bindings": []
        }"#,
        )
        .unwrap();
        assert!(!disabled.launch_at_login);
    }
}
