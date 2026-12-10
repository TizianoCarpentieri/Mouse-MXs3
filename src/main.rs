#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod flow;
mod hidpp;
#[cfg(target_os = "macos")]
mod macos;
mod mouse;
mod transport;
#[cfg(windows)]
mod windows;

use std::io::{self, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::OnceLock;
use std::time::Duration;

use anyhow::{anyhow, bail, Context, Result};
use clap::{CommandFactory, Parser, Subcommand};
use hidapi::{HidApi, HidDevice};

use mouse::{Gesture, Mouse, WheelMode};
use transport::{endpoints, Endpoint, Link};

#[derive(Parser)]
#[command(
    name = "mx-control",
    version,
    about = "Controllo locale per Logitech MX Master 3S"
)]
struct Cli {
    /// Numero dell'interfaccia mostrato da list.
    #[arg(long, global = true)]
    endpoint: Option<usize>,
    /// Posizione del mouse nel ricevitore Bolt (1–6).
    #[arg(long, global = true, value_parser = clap::value_parser!(u8).range(1..=6))]
    bolt_device: Option<u8>,
    /// Avvia silenziosamente nell'area di notifica senza aprire la finestra.
    #[cfg(windows)]
    #[arg(long, hide = true)]
    background: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Dopo l'abbinamento, passa dal bordo del Mac al PC sulla rete locale.
    Flow {
        #[command(subcommand)]
        command: FlowCommand,
    },
    /// Elenca il mouse Bluetooth e i ricevitori Bolt rilevati.
    List,
    /// Mostra connessione, batteria, DPI e rotella.
    Status,
    /// Elenca le funzioni annunciate dal firmware.
    Features,
    /// Legge la batteria dal mouse.
    Battery,
    /// Legge o imposta la risoluzione hardware.
    Dpi {
        value: Option<u16>,
        /// Mostra i valori supportati dal mouse.
        #[arg(long, conflicts_with = "value")]
        valori: bool,
    },
    /// Legge o imposta la modalità MagSpeed.
    Wheel {
        #[arg(value_enum)]
        mode: Option<WheelMode>,
        /// Soglia SmartShift da 1 a 49.
        #[arg(long, requires = "mode", value_parser = clap::value_parser!(u8).range(1..=49))]
        soglia: Option<u8>,
    },
    /// Elenca i canali Easy-Switch.
    Hosts,
    /// Chiede al mouse di passare a un canale già abbinato.
    Switch {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=3))]
        slot: u8,
    },
    /// Mostra pressione, rilascio e movimento durante il tasto gesti.
    Gesture {
        #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u8).range(1..=60))]
        secondi: u8,
    },
    #[cfg(target_os = "macos")]
    #[command(hide = true)]
    ModeListen {
        #[arg(value_parser = clap::value_parser!(u8).range(1..=3))]
        slot: u8,
    },
    #[cfg(target_os = "macos")]
    /// Legge o imposta la velocità del puntatore in macOS (0–3).
    Cursore { valore: Option<f64> },
    #[cfg(target_os = "macos")]
    /// Legge o imposta la velocità di scorrimento in macOS (0–3).
    Scroll { valore: Option<f64> },
}

#[derive(Subcommand)]
enum FlowCommand {
    /// Avvia il servizio locale del Mac per la finestra Flow.
    #[cfg(target_os = "macos")]
    Host {
        #[arg(long)]
        ip: std::net::Ipv4Addr,
    },
    /// Abbina questo PC al Mac usando il codice Flow.
    #[cfg(windows)]
    Join,
}

static INTERRUPTED: AtomicBool = AtomicBool::new(false);
static SIGNAL_HANDLER: OnceLock<Result<(), ctrlc::Error>> = OnceLock::new();

fn main() -> ExitCode {
    #[cfg(windows)]
    if std::env::args_os().skip(1).any(|arg| arg != "--background") {
        windows::attach_parent_console();
    }
    let cli = Cli::parse();
    #[cfg(windows)]
    if cli.command.is_none() {
        return if windows::show(cli.endpoint, cli.bolt_device, cli.background).is_ok() {
            ExitCode::SUCCESS
        } else {
            ExitCode::FAILURE
        };
    }

    let result = if cli.command.is_none() && io::stdin().is_terminal() {
        interactive(&cli)
    } else if let Some(command) = &cli.command {
        execute(&cli, command)
    } else {
        Cli::command().print_help().map_err(Into::into)
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Errore. {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn execute(cli: &Cli, command: &Command) -> Result<()> {
    if let Command::Flow { command } = command {
        return match command {
            #[cfg(target_os = "macos")]
            FlowCommand::Host { ip } => flow::host(*ip),
            #[cfg(windows)]
            FlowCommand::Join => flow::join_console(),
        };
    }
    #[cfg(target_os = "macos")]
    match command {
        Command::ModeListen { slot } => return listen_for_host_switch(cli, *slot),
        Command::Cursore { valore } | Command::Scroll { valore } => {
            if cli.endpoint.is_some() || cli.bolt_device.is_some() {
                bail!("`cursore` e `scroll` operano sul solo MX Master 3S Bluetooth e non usano selettori HID++");
            }
            let control = if matches!(command, Command::Cursore { .. }) {
                macos::Control::Pointer
            } else {
                macos::Control::Scroll
            };
            return control.run(*valore);
        }
        _ => {}
    }

    let api = HidApi::new().context("Inizializzazione HID")?;
    let interfaces = endpoints(&api);
    if matches!(command, Command::List) {
        if interfaces.is_empty() {
            println!("Nessun MX Master 3S Bluetooth o ricevitore Logi Bolt rilevato.");
        }
        for (index, endpoint) in interfaces.iter().enumerate() {
            println!(
                "{}  {} · {} · HID {:04X}:{:04X}{}",
                index + 1,
                endpoint.name,
                endpoint.link.label(),
                endpoint.usage_page,
                endpoint.usage,
                endpoint_note(endpoint)
            );
        }
        return Ok(());
    }

    let mut mouse = open_mouse(cli, &api, &interfaces)?;
    match *command {
        Command::Status => {
            let session = &mouse.session;
            let (major, minor) = session.version;
            println!(
                "MX Master 3S · {} · HID++ {major}.{minor}",
                session.link.label()
            );
            println!("Batteria {}", mouse.battery()?);
            println!("Risoluzione {} DPI", mouse.dpi()?);
            println!("Rotella {}", mouse.wheel()?);
        }
        Command::Features => {
            for (index, id) in mouse.features()? {
                println!("{index:02X}  0x{id:04X}");
            }
        }
        Command::Battery => println!("{}", mouse.battery()?),
        Command::Dpi { value, valori } => {
            if valori {
                let values = mouse.supported_dpi()?;
                println!(
                    "{}",
                    values
                        .iter()
                        .map(u16::to_string)
                        .collect::<Vec<_>>()
                        .join(", ")
                );
            } else if let Some(dpi) = value {
                mouse.set_dpi(dpi)?;
                println!("Risoluzione impostata a {dpi} DPI");
            } else {
                println!("{} DPI", mouse.dpi()?);
            }
        }
        Command::Wheel { mode, soglia } => {
            let status = match mode {
                Some(mode) => mouse.set_wheel(mode, soglia)?,
                None => mouse.wheel()?,
            };
            println!("Rotella {status}");
        }
        Command::Hosts => {
            for host in mouse.hosts()? {
                println!("{host}");
            }
        }
        Command::Switch { slot } => {
            if mouse.switch(slot)? {
                println!("Richiesta di passaggio al canale {slot} inviata al mouse.");
            } else {
                println!("Il mouse è già sul canale {slot}.");
            }
        }
        Command::Gesture { secondi } => {
            SIGNAL_HANDLER
                .get_or_init(|| ctrlc::set_handler(|| INTERRUPTED.store(true, Ordering::Relaxed)))
                .as_ref()
                .map_err(|error| anyhow!("Gestione di Ctrl+C non disponibile. {error}"))?;
            INTERRUPTED.store(false, Ordering::Relaxed);
            println!("Premi il tasto sotto il pollice e muovi il mouse. Durata {secondi} s. Ctrl+C per terminare.");
            mouse.watch_gesture(
                Duration::from_secs(u64::from(secondi)),
                || INTERRUPTED.load(Ordering::Relaxed),
                |event| match event {
                    Gesture::Pressed => println!("Tasto gesti premuto"),
                    Gesture::Released => println!("Tasto gesti rilasciato"),
                    Gesture::Movement { x, y } => println!("Movimento  x={x:+}  y={y:+}"),
                },
            )?;
            println!("Impostazione del tasto ripristinata.");
        }
        Command::List | Command::Flow { .. } => unreachable!(),
        #[cfg(target_os = "macos")]
        Command::ModeListen { .. } | Command::Cursore { .. } | Command::Scroll { .. } => {
            unreachable!()
        }
    }
    Ok(())
}

#[cfg(target_os = "macos")]
fn listen_for_host_switch(cli: &Cli, slot: u8) -> Result<()> {
    use std::io::Read;
    use std::sync::Arc;
    use std::thread;

    let stop = Arc::new(AtomicBool::new(false));
    let input_stop = stop.clone();
    thread::spawn(move || {
        let _ = io::stdin().read(&mut [0]);
        input_stop.store(true, Ordering::Relaxed);
    });
    let stopped = || stop.load(Ordering::Relaxed);
    let mut last_error = String::new();
    while !stopped() {
        let result = (|| {
            let api = HidApi::new().context("Inizializzazione HID")?;
            let mut mouse = open_mouse(cli, &api, &endpoints(&api))?;
            mouse.watch_mode_shift(slot, stopped)
        })();
        match result {
            Ok(true) => {
                println!("Richiesto il passaggio al canale Easy-Switch {slot}.");
                last_error.clear();
            }
            Ok(false) => break,
            Err(error) => {
                let message = format!("{error:#}");
                if message != last_error && !stopped() {
                    println!("MagSpeed in attesa · {message}");
                    last_error = message;
                }
            }
        }
        for _ in 0..20 {
            if stopped() {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    Ok(())
}

fn endpoint_note(endpoint: &Endpoint) -> &'static str {
    #[cfg(target_os = "macos")]
    if endpoint.link == Link::Bluetooth && !transport::permissions::allowed() {
        return " · configurazione HID++ protetta da macOS";
    }
    let _ = endpoint;
    ""
}

fn open_mouse(cli: &Cli, api: &HidApi, interfaces: &[Endpoint]) -> Result<Mouse<HidDevice>> {
    find_mouse(api, interfaces, cli.endpoint, cli.bolt_device).map(|(_, mouse)| mouse)
}

fn find_mouse(
    api: &HidApi,
    interfaces: &[Endpoint],
    endpoint: Option<usize>,
    bolt_device: Option<u8>,
) -> Result<(usize, Mouse<HidDevice>)> {
    if let Some(id) = endpoint {
        let interface = id
            .checked_sub(1)
            .and_then(|index| interfaces.get(index))
            .context("Interfaccia inesistente. Consulta `list`.")?;
        return Ok((id, open_endpoint(api, interface, bolt_device)?));
    }

    let mut errors = Vec::new();
    let mut connected = None;
    for (index, interface) in interfaces.iter().enumerate() {
        if bolt_device.is_some() && interface.link != Link::Bolt {
            continue;
        }
        match open_endpoint(api, interface, bolt_device) {
            Ok(mouse) => {
                if let Some((previous, _)) = connected {
                    bail!(
                        "Più interfacce attive ({previous}, {}). Selezionane una con --endpoint.",
                        index + 1
                    );
                }
                connected = Some((index + 1, mouse));
            }
            Err(error) => errors.push(format!("{} {} ({error:#})", index + 1, interface.name)),
        }
    }
    if let Some(connected) = connected {
        return Ok(connected);
    }
    if errors.is_empty() {
        bail!("Nessun dispositivo corrispondente. Consulta `list`.");
    }
    bail!("{}", errors.join("\n"))
}

fn open_endpoint(
    api: &HidApi,
    endpoint: &Endpoint,
    bolt_device: Option<u8>,
) -> Result<Mouse<HidDevice>> {
    #[cfg(target_os = "macos")]
    if endpoint.link == Link::Bluetooth && !transport::permissions::allowed() {
        bail!("HID++ Bluetooth richiede Monitoraggio input su questo Mac. Usa `cursore` e `scroll` per i controlli disponibili");
    }
    Mouse::connect(endpoint.open(api)?, endpoint.link, bolt_device)
}

fn interactive(cli: &Cli) -> Result<()> {
    println!("MX Control · Logitech MX Master 3S");
    println!(
        "Scrivi un comando e premi Invio. `help` mostra la sintassi, `esci` chiude il programma."
    );
    println!("Comandi hardware   list, status, battery, dpi, wheel, hosts, switch, gesture");
    #[cfg(target_os = "macos")]
    println!("Comandi macOS      cursore, scroll");
    let mut line = String::new();
    loop {
        print!("mx-control> ");
        io::stdout().flush()?;
        line.clear();
        if io::stdin().read_line(&mut line)? == 0 || line.trim() == "esci" {
            return Ok(());
        }
        if line.trim().is_empty() {
            continue;
        }
        match Cli::try_parse_from(std::iter::once("mx-control").chain(line.split_whitespace())) {
            Ok(mut input) => {
                input.endpoint = input.endpoint.or(cli.endpoint);
                input.bolt_device = input.bolt_device.or(cli.bolt_device);
                if let Some(command) = &input.command {
                    if let Err(error) = execute(&input, command) {
                        eprintln!("Errore. {error:#}");
                    }
                }
            }
            Err(error) => error.print()?,
        }
    }
}
