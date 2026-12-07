use std::process::Command;

use anyhow::{bail, ensure, Context, Result};

const MATCHING: &str =
    r#"{"VendorID":1133,"ProductID":45108,"PrimaryUsagePage":1,"PrimaryUsage":2}"#;
const SCALE: f64 = 65_536.0;

pub enum Control {
    Pointer,
    Scroll,
}

impl Control {
    fn key(&self) -> &'static str {
        match self {
            Self::Pointer => "HIDPointerAcceleration",
            Self::Scroll => "HIDScrollAcceleration",
        }
    }

    fn label(&self) -> &'static str {
        match self {
            Self::Pointer => "Velocità del puntatore",
            Self::Scroll => "Velocità di scorrimento",
        }
    }

    pub fn run(self, value: Option<f64>) -> Result<()> {
        let current = self.read()?;
        if let Some(value) = value {
            ensure!((0.0..=3.0).contains(&value), "Inserisci un valore da 0 a 3");
            let fixed = (value * SCALE).round() as i64;
            let properties = format!(r#"{{"{}":{fixed}}}"#, self.key());
            hidutil(&["--set", &properties])?;
            let applied = self.read()?;
            ensure!(
                applied == fixed,
                "macOS riporta {:.5} dopo la richiesta di {value}",
                applied as f64 / SCALE
            );
            println!(
                "{} MX Master 3S (macOS, sessione corrente) {:.5} → {:.5}",
                self.label(),
                current as f64 / SCALE,
                applied as f64 / SCALE
            );
        } else {
            println!(
                "{} MX Master 3S (macOS) {:.5}",
                self.label(),
                current as f64 / SCALE
            );
        }
        Ok(())
    }

    fn read(&self) -> Result<i64> {
        let output = hidutil(&["--get", self.key()])?;
        let values: Vec<&str> = output
            .lines()
            .filter_map(|line| {
                let mut columns = line.split_whitespace();
                let id = columns.next()?;
                let key = columns.next()?;
                (key == self.key() && u64::from_str_radix(id, 16).is_ok())
                    .then(|| columns.next())
                    .flatten()
            })
            .collect();
        match values.as_slice() {
            [value] => value
                .parse::<i64>()
                .or_else(|_| value.parse::<u64>().map(|number| number as i64))
                .context("macOS non espone il valore per l'MX Master 3S"),
            [] => bail!("Nessun MX Master 3S Bluetooth connesso a macOS"),
            _ => bail!("Più dispositivi corrispondono alla ricerca. Collega un solo MX Master 3S."),
        }
    }
}

fn hidutil(args: &[&str]) -> Result<String> {
    let output = Command::new("/usr/bin/hidutil")
        .args(["property", "--matching", MATCHING])
        .args(args)
        .output()
        .context("Avvio di hidutil")?;
    let stdout = String::from_utf8_lossy(&output.stdout);
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let detail = if stderr.trim().is_empty() {
            stdout.trim()
        } else {
            stderr.trim()
        };
        bail!("hidutil ha restituito {}. {detail}", output.status);
    }
    Ok(stdout.into_owned())
}
