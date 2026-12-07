#[cfg(target_os = "macos")]
use std::io::BufRead;
use std::io::{self, Read, Write};
#[cfg(any(target_os = "macos", test))]
use std::net::TcpListener;
use std::net::{Ipv4Addr, SocketAddrV4, TcpStream};
#[cfg(windows)]
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(any(target_os = "macos", test))]
use std::sync::mpsc;
#[cfg(any(target_os = "macos", test))]
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, ensure, Context, Result};
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use serde::{Deserialize, Serialize};
use spake2::{Ed25519Group, Identity, Password, Spake2};

const PATTERN: &str = "Noise_NNpsk0_25519_ChaChaPoly_BLAKE2s";
const PROLOGUE: &[u8] = b"MX Control Flow v1";
const PORT: u16 = 48_186;
const PIN_MARKER: &[u8] = b"MXP2";
const PIN_DIGITS: usize = 6;
#[cfg(target_os = "macos")]
const PIN_TRIES: u8 = 8;
const MAX_FRAME: usize = 512;
const FRAME_OVERHEAD: usize = 16;
const TICK: Duration = Duration::from_millis(12);
#[cfg(any(target_os = "macos", test))]
const HEARTBEAT: Duration = Duration::from_millis(500);
const DEAD_PEER: Duration = Duration::from_secs(2);

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Left,
    Right,
    Middle,
    Back,
    Forward,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case", deny_unknown_fields)]
pub enum Message {
    Enter { side: Side, y: u16 },
    Move { dx: i16, dy: i16 },
    Click { button: Button, down: bool },
    Wheel { x: i16, y: i16 },
    Leave,
    Return { y: u16 },
    Ping,
    Pong,
}

impl Message {
    #[cfg(any(target_os = "macos", test))]
    fn is_input(&self) -> bool {
        matches!(
            self,
            Self::Move { .. } | Self::Click { .. } | Self::Wheel { .. }
        )
    }

    fn valid(&self) -> bool {
        match *self {
            Self::Move { dx, dy } => dx.abs_diff(0) <= 4096 && dy.abs_diff(0) <= 4096,
            Self::Wheel { x, y } => x.abs_diff(0) <= 1200 && y.abs_diff(0) <= 1200,
            _ => true,
        }
    }
}

#[cfg(target_os = "macos")]
#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum HostStatus {
    Invitation {
        code: String,
        address: SocketAddrV4,
        manual_address: String,
        pin: String,
    },
    PinLocked,
    Connected,
    Disconnected,
    Returned {
        y: u16,
    },
}

struct Pairing {
    address: SocketAddrV4,
    key: [u8; 32],
}

impl Pairing {
    #[cfg(target_os = "macos")]
    fn new(address: SocketAddrV4) -> Result<Self> {
        let mut key = [0; 32];
        getrandom::getrandom(&mut key)
            .map_err(|error| anyhow::anyhow!("Entropia di sistema: {error}"))?;
        Ok(Self { address, key })
    }

    #[cfg(any(target_os = "macos", test))]
    fn code(&self) -> String {
        let mut bytes = [0; 38];
        bytes[..4].copy_from_slice(&self.address.ip().octets());
        bytes[4..6].copy_from_slice(&self.address.port().to_be_bytes());
        bytes[6..].copy_from_slice(&self.key);
        format!("MX1-{}", URL_SAFE_NO_PAD.encode(bytes))
    }

    #[cfg(any(windows, test))]
    fn from_code(input: &str) -> Result<Self> {
        let input = input.trim();
        let encoded = input
            .strip_prefix("MX1-")
            .context("Codice non valido. Incolla il codice MX1-… mostrato sul Mac.")?;
        ensure!(
            encoded.len() == 51,
            "Lunghezza del codice di collegamento non valida"
        );
        let bytes = URL_SAFE_NO_PAD
            .decode(encoded)
            .context("Codice di collegamento non valido")?;
        ensure!(bytes.len() == 38, "Codice di collegamento incompleto");
        let address = SocketAddrV4::new(
            Ipv4Addr::new(bytes[0], bytes[1], bytes[2], bytes[3]),
            u16::from_be_bytes([bytes[4], bytes[5]]),
        );
        ensure!(
            address.port() != 0 && usable_ip(*address.ip()),
            "Indirizzo di collegamento non valido"
        );
        let mut key = [0; 32];
        key.copy_from_slice(&bytes[6..]);
        Ok(Self { address, key })
    }
}

#[cfg(any(windows, test))]
enum Credentials {
    Long([u8; 32]),
    Pin(String),
}

#[cfg(any(windows, test))]
fn destination(input: &str, pin: &str) -> Result<(SocketAddrV4, Credentials)> {
    let input = input.trim();
    if input.starts_with("MX1-") {
        let pairing = Pairing::from_code(input)?;
        return Ok((pairing.address, Credentials::Long(pairing.key)));
    }
    let address = input
        .parse::<SocketAddrV4>()
        .or_else(|_| {
            input
                .parse::<Ipv4Addr>()
                .map(|ip| SocketAddrV4::new(ip, PORT))
        })
        .context("Scrivi l'indirizzo Mac come appare nella scheda Flow")?;
    ensure!(
        address.port() != 0 && usable_ip(*address.ip()),
        "Indirizzo Mac non valido"
    );
    let pin = pin.split_whitespace().collect::<String>();
    ensure!(
        pin.len() == PIN_DIGITS && pin.bytes().all(|digit| digit.is_ascii_digit()),
        "Scrivi le sei cifre del PIN mostrato sul Mac, compresi eventuali zeri iniziali"
    );
    Ok((address, Credentials::Pin(pin)))
}

#[cfg(target_os = "macos")]
fn new_pin() -> Result<String> {
    const RANGE: u32 = 1_000_000;
    loop {
        let mut bytes = [0; 4];
        getrandom::getrandom(&mut bytes)
            .map_err(|error| anyhow::anyhow!("Entropia di sistema: {error}"))?;
        let value = u32::from_ne_bytes(bytes);
        if value < u32::MAX / RANGE * RANGE {
            return Ok(format!("{:0PIN_DIGITS$}", value % RANGE));
        }
    }
}

fn usable_ip(ip: Ipv4Addr) -> bool {
    !ip.is_unspecified() && !ip.is_multicast() && !ip.is_broadcast()
}

struct Channel {
    socket: TcpStream,
    noise: snow::TransportState,
    inbound: Vec<u8>,
}

impl Channel {
    fn prepare_socket(socket: &TcpStream) -> Result<()> {
        socket.set_nodelay(true)?;
        socket.set_read_timeout(Some(DEAD_PEER))?;
        socket.set_write_timeout(Some(DEAD_PEER))?;
        Ok(())
    }

    #[cfg(test)]
    fn handshake(socket: TcpStream, key: &[u8; 32], initiating: bool) -> Result<Self> {
        Self::prepare_socket(&socket)?;
        Self::negotiate(socket, key, initiating, None)
    }

    #[cfg(any(windows, test))]
    fn dial(mut socket: TcpStream, credentials: Credentials) -> Result<Self> {
        Self::prepare_socket(&socket)?;
        let key = match credentials {
            Credentials::Long(key) => key,
            Credentials::Pin(pin) => {
                let (state, share) = pin_exchange(&pin, true);
                let frame = [PIN_MARKER, &share].concat();
                write_frame(&mut socket, &frame)?;
                let response = read_frame(&mut socket)?;
                pin_key(state, &response)?
            }
        };
        Self::negotiate(socket, &key, true, None)
    }

    #[cfg(any(target_os = "macos", test))]
    fn accept(
        mut socket: TcpStream,
        pairing: &Pairing,
        pin: &str,
        pin_attempts: &mut u8,
        max_attempts: u8,
    ) -> Result<Self> {
        Self::prepare_socket(&socket)?;
        let first = read_frame(&mut socket)?;
        let pin_share = first
            .strip_prefix(PIN_MARKER)
            .filter(|share| share.len() == 33);
        if let Some(client_share) = pin_share {
            ensure!(
                *pin_attempts < max_attempts,
                "Avvia di nuovo Flow per ottenere un nuovo PIN"
            );
            *pin_attempts += 1;
            let (state, response) = pin_exchange(pin, false);
            let key = pin_key(state, client_share)?;
            write_frame(&mut socket, &response)?;
            // Noise confirms possession of the SPAKE2 key before enabling input.
            let channel = Self::negotiate(socket, &key, false, None)?;
            *pin_attempts = 0;
            Ok(channel)
        } else {
            Self::negotiate(socket, &pairing.key, false, Some(first))
        }
    }

    fn negotiate(
        mut socket: TcpStream,
        key: &[u8; 32],
        initiating: bool,
        first: Option<Vec<u8>>,
    ) -> Result<Self> {
        let builder = snow::Builder::new(PATTERN.parse()?)
            .prologue(PROLOGUE)
            .psk(0, key);
        let mut handshake = if initiating {
            builder.build_initiator()?
        } else {
            builder.build_responder()?
        };
        let mut output = [0; MAX_FRAME];
        if initiating {
            let size = handshake.write_message(&[], &mut output)?;
            write_frame(&mut socket, &output[..size])?;
        }
        let input = match first {
            Some(frame) => frame,
            None => read_frame(&mut socket)?,
        };
        handshake
            .read_message(&input, &mut output)
            .context("Il codice dei due computer non coincide")?;
        if !initiating {
            let size = handshake.write_message(&[], &mut output)?;
            write_frame(&mut socket, &output[..size])?;
        }
        socket.set_read_timeout(Some(TICK))?;
        socket.set_write_timeout(Some(Duration::from_millis(350)))?;
        Ok(Self {
            socket,
            noise: handshake.into_transport_mode()?,
            inbound: Vec::new(),
        })
    }

    fn send(&mut self, message: &Message) -> Result<()> {
        ensure!(message.valid(), "Valori mouse fuori intervallo");
        let plaintext = serde_json::to_vec(message)?;
        let mut frame = [0; MAX_FRAME];
        let size = self.noise.write_message(&plaintext, &mut frame)?;
        write_frame(&mut self.socket, &frame[..size])
    }

    fn receive(&mut self) -> Result<Option<Message>> {
        if let Some(message) = self.take_frame()? {
            return Ok(Some(message));
        }
        let mut buffer = [0; MAX_FRAME + 2];
        match self.socket.read(&mut buffer) {
            Ok(0) => bail!("Il computer remoto ha chiuso il collegamento"),
            Ok(received) => {
                self.inbound.extend_from_slice(&buffer[..received]);
                self.take_frame()
            }
            Err(error)
                if matches!(
                    error.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                Ok(None)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn take_frame(&mut self) -> Result<Option<Message>> {
        let Some(header) = self.inbound.get(..2) else {
            return Ok(None);
        };
        let size = usize::from(u16::from_be_bytes([header[0], header[1]]));
        ensure!(
            (FRAME_OVERHEAD..=MAX_FRAME).contains(&size),
            "Pacchetto fuori formato"
        );
        if self.inbound.len() < 2 + size {
            return Ok(None);
        }
        let mut plaintext = [0; MAX_FRAME];
        let decoded = self
            .noise
            .read_message(&self.inbound[2..2 + size], &mut plaintext)?;
        self.inbound.drain(..2 + size);
        let message: Message = serde_json::from_slice(&plaintext[..decoded])?;
        ensure!(message.valid(), "Valori mouse fuori intervallo");
        Ok(Some(message))
    }
}

fn pin_exchange(pin: &str, initiating: bool) -> (Spake2<Ed25519Group>, Vec<u8>) {
    let password = Password::new(pin.as_bytes());
    let windows = Identity::new(b"MX Control PIN Windows v1");
    let mac = Identity::new(b"MX Control PIN macOS v1");
    if initiating {
        Spake2::start_a(&password, &windows, &mac)
    } else {
        Spake2::start_b(&password, &windows, &mac)
    }
}

fn pin_key(state: Spake2<Ed25519Group>, share: &[u8]) -> Result<[u8; 32]> {
    let key = state
        .finish(share)
        .map_err(|error| anyhow::anyhow!("Scambio del PIN Flow non riuscito: {error}"))?;
    key.try_into()
        .map_err(|_| anyhow::anyhow!("Chiave di sessione Flow fuori formato"))
}

fn read_frame(socket: &mut TcpStream) -> Result<Vec<u8>> {
    let mut length = [0; 2];
    socket.read_exact(&mut length)?;
    let length = usize::from(u16::from_be_bytes(length));
    ensure!((1..=MAX_FRAME).contains(&length), "Handshake fuori formato");
    let mut frame = vec![0; length];
    socket.read_exact(&mut frame)?;
    Ok(frame)
}

fn write_frame(socket: &mut TcpStream, frame: &[u8]) -> Result<()> {
    let mut buffer = [0; MAX_FRAME + 2];
    buffer[..2].copy_from_slice(&(frame.len() as u16).to_be_bytes());
    buffer[2..2 + frame.len()].copy_from_slice(frame);
    socket
        .write_all(&buffer[..2 + frame.len()])
        .context("Connessione Flow interrotta")
}

#[cfg(target_os = "macos")]
fn publish(status: HostStatus) -> Result<()> {
    let mut stdout = io::stdout().lock();
    serde_json::to_writer(&mut stdout, &status)?;
    stdout.write_all(b"\n")?;
    stdout.flush()?;
    Ok(())
}

#[cfg(target_os = "macos")]
pub fn host(ip: Ipv4Addr) -> Result<()> {
    ensure!(
        usable_ip(ip),
        "Scegli l'indirizzo IPv4 di un'interfaccia locale"
    );
    let listener = match TcpListener::bind(SocketAddrV4::new(ip, PORT)) {
        Err(error) if error.kind() == io::ErrorKind::AddrInUse => {
            TcpListener::bind(SocketAddrV4::new(ip, 0))
        }
        result => result,
    }
    .context("Apertura connessione Flow sul Mac")?;
    let std::net::SocketAddr::V4(address) = listener.local_addr()? else {
        bail!("Indirizzo IPv4 non disponibile")
    };
    listener.set_nonblocking(true)?;
    let pairing = Pairing::new(address)?;
    let pin = new_pin()?;
    let mut pin_attempts = 0;
    publish(HostStatus::Invitation {
        code: pairing.code(),
        address,
        manual_address: if address.port() == PORT {
            address.ip().to_string()
        } else {
            address.to_string()
        },
        pin: pin.clone(),
    })?;

    let (writer, commands) = mpsc::sync_channel(256);
    thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            let Ok(command) = serde_json::from_str::<Message>(&line) else {
                break;
            };
            if writer.send(command).is_err() {
                break;
            }
        }
    });

    loop {
        if matches!(commands.try_recv(), Err(mpsc::TryRecvError::Disconnected)) {
            return Ok(());
        }
        match listener.accept() {
            Ok((socket, _)) => {
                let previously_locked = pin_attempts >= PIN_TRIES;
                if let Ok(mut channel) =
                    Channel::accept(socket, &pairing, &pin, &mut pin_attempts, PIN_TRIES)
                {
                    if !host_connection(&mut channel, &commands)? {
                        return Ok(());
                    }
                } else if !previously_locked && pin_attempts >= PIN_TRIES {
                    publish(HostStatus::PinLocked)?;
                }
            }
            Err(error) if error.kind() == io::ErrorKind::WouldBlock => thread::sleep(TICK),
            Err(error) => return Err(error.into()),
        }
    }
}

#[cfg(target_os = "macos")]
fn host_connection(channel: &mut Channel, commands: &mpsc::Receiver<Message>) -> Result<bool> {
    loop {
        match commands.try_recv() {
            Ok(_) => {}
            Err(mpsc::TryRecvError::Empty) => break,
            Err(mpsc::TryRecvError::Disconnected) => return Ok(false),
        }
    }
    publish(HostStatus::Connected)?;
    let outcome = drive_host(channel, commands, |y| publish(HostStatus::Returned { y }));
    publish(HostStatus::Disconnected)?;
    Ok(outcome.unwrap_or(true))
}

#[cfg(any(target_os = "macos", test))]
fn drive_host(
    channel: &mut Channel,
    commands: &mpsc::Receiver<Message>,
    mut returned: impl FnMut(u16) -> Result<()>,
) -> Result<bool> {
    let mut active = false;
    let mut last_packet = Instant::now();
    let mut last_ping = Instant::now();
    loop {
        for _ in 0..32 {
            match commands.try_recv() {
                Ok(message) => match message {
                    Message::Enter { .. } if !active => {
                        channel.send(&message)?;
                        active = true;
                    }
                    Message::Leave if active => {
                        channel.send(&message)?;
                        active = false;
                    }
                    _ if active && message.is_input() => channel.send(&message)?,
                    _ => {}
                },
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return Ok(false),
            }
        }
        if last_ping.elapsed() >= HEARTBEAT {
            channel.send(&Message::Ping)?;
            last_ping = Instant::now();
        }
        if let Some(message) = channel.receive()? {
            last_packet = Instant::now();
            match message {
                Message::Return { y } if active => {
                    active = false;
                    returned(y)?;
                }
                Message::Return { .. } | Message::Pong => {}
                _ => bail!("Risposta Flow non valida"),
            }
        }
        ensure!(last_packet.elapsed() < DEAD_PEER, "Il PC non risponde");
    }
}

#[cfg(windows)]
pub fn join(
    input: &str,
    pin: &str,
    stop: &AtomicBool,
    mut status: impl FnMut(&'static str),
) -> Result<()> {
    use crate::windows::RemoteMouse;

    let (address, credentials) = destination(input, pin)?;
    let socket = TcpStream::connect_timeout(&address.into(), Duration::from_secs(3))
        .context("Mac irraggiungibile. Verifica che Flow sia attivo e che i due computer siano sulla stessa rete")?;
    let mut channel = Channel::dial(socket, credentials).context(
        "Abbinamento Flow non riuscito. Controlla l'indirizzo e il PIN o riavvia Flow sul Mac",
    )?;
    let mut mouse = RemoteMouse::new();
    let mut last_packet = Instant::now();
    status("Mac collegato. Attraversa il bordo impostato sul Mac.");
    while !stop.load(Ordering::Relaxed) {
        if let Some(message) = channel.receive()? {
            last_packet = Instant::now();
            match message {
                Message::Ping => channel.send(&Message::Pong)?,
                Message::Enter { side, y } => {
                    mouse.enter(side, y)?;
                    status("Mouse su Windows. Torna dal bordo di ingresso.");
                }
                Message::Leave => {
                    mouse.release();
                    status("Mac collegato. Mouse tornato sul Mac.");
                }
                Message::Move { dx, dy } => {
                    if let Some(y) = mouse.movement(dx, dy)? {
                        channel.send(&Message::Return { y })?;
                        status("Mac collegato. Mouse tornato sul Mac.");
                    }
                }
                Message::Click { button, down } => mouse.button(button, down)?,
                Message::Wheel { x, y } => mouse.wheel(x, y)?,
                _ => bail!("Comando Flow non valido"),
            }
        }
        ensure!(last_packet.elapsed() < DEAD_PEER, "Il Mac non risponde");
    }
    Ok(())
}

#[cfg(windows)]
pub fn join_console() -> Result<()> {
    print!("Indirizzo Mac o codice MX1-…: ");
    io::stdout().flush()?;
    let mut input = String::new();
    io::stdin().read_line(&mut input)?;
    let mut pin = String::new();
    if !input.trim().starts_with("MX1-") {
        print!("PIN a sei cifre: ");
        io::stdout().flush()?;
        io::stdin().read_line(&mut pin)?;
    }
    let stop = std::sync::Arc::new(AtomicBool::new(false));
    let cancelled = stop.clone();
    ctrlc::set_handler(move || cancelled.store(true, Ordering::Relaxed))?;
    join(&input, &pin, &stop, |message| println!("{message}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_round_trip() {
        let address = SocketAddrV4::new(Ipv4Addr::LOCALHOST, 42000);
        let original = Pairing {
            address,
            key: [7; 32],
        };
        let decoded = Pairing::from_code(&original.code()).unwrap();
        assert_eq!(decoded.address, address);
        assert_eq!(decoded.key, original.key);
        assert!(Pairing::from_code("MX1-invalid").is_err());
    }

    #[test]
    fn manual_address_keeps_leading_zero_in_pin_and_accepts_explicit_port() {
        let (address, Credentials::Pin(pin)) = destination("127.0.0.1", "012 345").unwrap() else {
            panic!("expected PIN");
        };
        assert_eq!(address.port(), PORT);
        assert_eq!(pin, "012345");
        assert_eq!(
            destination("127.0.0.1:12345", &pin).unwrap().0.port(),
            12345
        );
        assert!(destination("127.0.0.1", "01234").is_err());
        assert!(destination("127.0.0.1", "01234x").is_err());
    }

    #[test]
    fn pin_authenticates_the_encrypted_channel_and_legacy_code_still_works() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let std::net::SocketAddr::V4(address) = listener.local_addr().unwrap() else {
            unreachable!()
        };
        let secret = [63; 32];
        let pin = "002351";
        let server = thread::spawn(move || {
            let pairing = Pairing {
                address,
                key: secret,
            };
            let mut attempts = 0;
            let (socket, _) = listener.accept().unwrap();
            assert!(Channel::accept(socket, &pairing, pin, &mut attempts, 1).is_err());
            assert_eq!(attempts, 1);
            let (socket, _) = listener.accept().unwrap();
            assert!(Channel::accept(socket, &pairing, pin, &mut attempts, 1).is_err());
            let (socket, _) = listener.accept().unwrap();
            let mut channel = Channel::accept(socket, &pairing, pin, &mut attempts, 1).unwrap();
            assert_eq!(next(&mut channel), Message::Ping);
            let (socket, _) = listener.accept().unwrap();
            let mut channel = Channel::accept(socket, &pairing, pin, &mut attempts, 2).unwrap();
            assert_eq!(attempts, 0);
            assert_eq!(next(&mut channel), Message::Pong);
        });
        assert!(Channel::dial(
            TcpStream::connect(address).unwrap(),
            Credentials::Pin("001351".into())
        )
        .is_err());
        assert!(Channel::dial(
            TcpStream::connect(address).unwrap(),
            Credentials::Pin(pin.into())
        )
        .is_err());
        let mut legacy = Channel::dial(
            TcpStream::connect(address).unwrap(),
            Credentials::Long(secret),
        )
        .unwrap();
        legacy.send(&Message::Ping).unwrap();
        let mut manual = Channel::dial(
            TcpStream::connect(address).unwrap(),
            Credentials::Pin(pin.into()),
        )
        .unwrap();
        manual.send(&Message::Pong).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn authenticated_flow_exchanges_mouse_and_return_messages() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let key = [73; 32];
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut connection = Channel::handshake(socket, &key, false).unwrap();
            connection
                .send(&Message::Enter {
                    side: Side::Right,
                    y: 1200,
                })
                .unwrap();
            connection.send(&Message::Move { dx: 50, dy: -20 }).unwrap();
            assert_eq!(next(&mut connection), Message::Return { y: 1530 });
        });
        let mut client =
            Channel::handshake(TcpStream::connect(address).unwrap(), &key, true).unwrap();
        assert_eq!(
            next(&mut client),
            Message::Enter {
                side: Side::Right,
                y: 1200
            }
        );
        assert_eq!(next(&mut client), Message::Move { dx: 50, dy: -20 });
        client.send(&Message::Return { y: 1530 }).unwrap();
        server.join().unwrap();
    }

    #[test]
    fn pairing_with_a_different_key_fails_on_both_sides() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            assert!(Channel::handshake(socket, &[2; 32], false).is_err());
        });
        assert!(Channel::handshake(TcpStream::connect(address).unwrap(), &[1; 32], true).is_err());
        server.join().unwrap();
    }

    #[test]
    fn return_disarms_input_until_the_mac_enters_again() {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let key = [73; 32];
        let (commands, receive_commands) = mpsc::channel();
        let (returns, receive_returns) = mpsc::channel();
        let server = thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            let mut connection = Channel::handshake(socket, &key, false).unwrap();
            let disconnected = drive_host(&mut connection, &receive_commands, |y| {
                returns.send(y)?;
                Ok(())
            })
            .unwrap();
            assert!(!disconnected);
        });
        let mut client =
            Channel::handshake(TcpStream::connect(address).unwrap(), &key, true).unwrap();
        let entry = Message::Enter {
            side: Side::Right,
            y: 1200,
        };
        commands.send(entry).unwrap();
        assert_eq!(
            next(&mut client),
            Message::Enter {
                side: Side::Right,
                y: 1200
            }
        );
        client.send(&Message::Return { y: 1530 }).unwrap();
        assert_eq!(receive_returns.recv_timeout(DEAD_PEER).unwrap(), 1530);
        commands.send(Message::Move { dx: 120, dy: 70 }).unwrap();
        commands
            .send(Message::Enter {
                side: Side::Left,
                y: 22,
            })
            .unwrap();
        assert_eq!(
            next(&mut client),
            Message::Enter {
                side: Side::Left,
                y: 22
            }
        );
        drop(commands);
        server.join().unwrap();
    }

    fn next(channel: &mut Channel) -> Message {
        let deadline = Instant::now() + DEAD_PEER;
        loop {
            if let Some(message) = channel.receive().unwrap() {
                return message;
            }
            assert!(Instant::now() < deadline);
        }
    }
}
