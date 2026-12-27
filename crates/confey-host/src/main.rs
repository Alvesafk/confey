// SPDX-License-Identifier: GPL-3.0-or-later

use std::net::{SocketAddr, UdpSocket};
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use clap::{Parser, Subcommand, ValueEnum};
use confey_host::logging::LogBackend;
use confey_host::service::{Options, serve};
use confey_host::{InputBackend, Store};
use confey_net::{PairingInvite, PairingToken, PublicKey};
use tracing_subscriber::EnvFilter;

const DEFAULT_PORT: u16 = 47890;

#[derive(Parser)]
#[command(version, about = "Turns phones into virtual Xbox 360 gamepads")]
struct Cli {
    /// Where keys and paired devices are stored. Defaults to the per-user data directory.
    #[arg(long, global = true)]
    data_dir: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Start the host and wait for phones.
    Run {
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
        /// Name shown to phones browsing the network.
        #[arg(long)]
        name: Option<String>,
        /// Show a QR code that lets one new phone pair within five minutes.
        #[arg(long)]
        pair: bool,
        #[arg(long, value_enum, default_value_t = default_backend())]
        backend: BackendChoice,
    },
    /// List paired devices.
    Devices,
    /// Forget a paired device, given its full public key from `devices`.
    Unpair { key: String },
}

#[derive(Clone, Copy, ValueEnum)]
enum BackendChoice {
    /// ViGEmBus virtual Xbox 360 pad (Windows only).
    Vigem,
    /// Log input instead of creating a pad.
    Log,
}

fn default_backend() -> BackendChoice {
    if cfg!(windows) {
        BackendChoice::Vigem
    } else {
        BackendChoice::Log
    }
}

fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()))
        .with_writer(std::io::stderr)
        .init();
    match run(Cli::parse()) {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn run(cli: Cli) -> Result<(), Box<dyn std::error::Error>> {
    let dir = cli
        .data_dir
        .or_else(Store::default_dir)
        .ok_or("could not find a data directory; pass --data-dir")?;
    let store = Store::open(dir)?;
    match cli.command {
        Command::Run {
            port,
            name,
            pair,
            backend,
        } => match backend {
            BackendChoice::Log => run_host(&store, LogBackend, port, name, pair),
            BackendChoice::Vigem => run_vigem(&store, port, name, pair),
        },
        Command::Devices => {
            let devices = store.paired()?;
            if devices.is_empty() {
                println!("no paired devices");
            }
            for key in devices {
                println!("{}  {}", key.fingerprint(), key.to_hex());
            }
            Ok(())
        }
        Command::Unpair { key } => {
            let key = PublicKey::from_hex(&key)?;
            if store.remove_paired(&key)? {
                println!("unpaired {}", key.fingerprint());
            } else {
                println!("no such paired device");
            }
            Ok(())
        }
    }
}

#[cfg(windows)]
fn run_vigem(
    store: &Store,
    port: u16,
    name: Option<String>,
    pair: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let backend = confey_host::vigem::ViGEmBackend::connect()
        .map_err(|err| format!("{err}. Is the ViGEmBus driver installed?"))?;
    run_host(store, backend, port, name, pair)
}

#[cfg(not(windows))]
fn run_vigem(
    _: &Store,
    _: u16,
    _: Option<String>,
    _: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    Err("the vigem backend only works on Windows; use --backend log".into())
}

fn run_host<B: InputBackend>(
    store: &Store,
    backend: B,
    port: u16,
    name: Option<String>,
    pair: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed))?;

    let token = pair.then(PairingToken::generate).transpose()?;
    let options = Options {
        bind: ([0, 0, 0, 0], port).into(),
        name: name.unwrap_or_else(default_name),
        pairing: token.clone(),
    };
    serve(
        store,
        backend,
        options,
        |addr, key| {
            tracing::info!("listening on port {}", addr.port());
            match &token {
                Some(token) => show_invite(addr, key, token),
                None => tracing::info!("pairing is off; use `run --pair` to add a phone"),
            }
        },
        &stop,
    )?;
    Ok(())
}

fn show_invite(addr: SocketAddr, host: &PublicKey, token: &PairingToken) {
    let addrs = lan_addr(addr.port()).into_iter().collect();
    let uri = PairingInvite {
        host: *host,
        token: token.clone(),
        addrs,
    }
    .to_uri();
    match qrcode::QrCode::new(uri.as_bytes()) {
        Ok(code) => {
            let image = code
                .render::<qrcode::render::unicode::Dense1x2>()
                .quiet_zone(true)
                .build();
            println!("\nScan this QR code with the confey app within 5 minutes:\n\n{image}\n");
        }
        Err(err) => tracing::warn!("could not draw the QR code: {err}"),
    }
    println!("Or enter this invite manually:\n{uri}\n");
}

/// The address other devices on the network can reach this PC at.
fn lan_addr(port: u16) -> Option<SocketAddr> {
    // Connecting a UDP socket sends nothing; it only makes the OS pick the outgoing interface.
    let socket = UdpSocket::bind(("0.0.0.0", 0)).ok()?;
    socket.connect(("192.0.2.1", 9)).ok()?;
    Some(SocketAddr::new(socket.local_addr().ok()?.ip(), port))
}

fn default_name() -> String {
    std::env::var("COMPUTERNAME")
        .or_else(|_| std::env::var("HOSTNAME"))
        .unwrap_or_else(|_| "confey-host".into())
}
