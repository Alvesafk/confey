// SPDX-License-Identifier: GPL-3.0-or-later

use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use clap::{Parser, Subcommand, ValueEnum};
use confey_host::logging::LogBackend;
use confey_host::network::default_name;
use confey_host::service::{HostEvent, Options};
use confey_host::{HostHandle, InputBackend, StartError, Store};
use confey_net::PublicKey;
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
    let store = Arc::new(Store::open(dir)?);
    match cli.command {
        Command::Run {
            port,
            name,
            pair,
            backend,
        } => match backend {
            BackendChoice::Log => {
                run_host(store, || Ok(LogBackend), port, name, pair).map_err(Into::into)
            }
            BackendChoice::Vigem => run_vigem(store, port, name, pair),
        },
        Command::Devices => {
            let devices = store.devices()?;
            if devices.is_empty() {
                println!("no paired devices");
            }
            for device in devices {
                let name = device.name.as_deref().unwrap_or("-");
                println!(
                    "{}  {}  {name}",
                    device.key.fingerprint(),
                    device.key.to_hex()
                );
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
    store: Arc<Store>,
    port: u16,
    name: Option<String>,
    pair: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    run_host(
        store,
        confey_host::vigem::ViGEmBackend::connect,
        port,
        name,
        pair,
    )
    .map_err(|err| match err {
        StartError::Backend(err) => format!("{err}. Is the ViGEmBus driver installed?").into(),
        other => other.into(),
    })
}

#[cfg(not(windows))]
fn run_vigem(
    _: Arc<Store>,
    _: u16,
    _: Option<String>,
    _: bool,
) -> Result<(), Box<dyn std::error::Error>> {
    Err("the vigem backend only works on Windows; use --backend log".into())
}

fn run_host<B: InputBackend>(
    store: Arc<Store>,
    make_backend: impl FnOnce() -> Result<B, confey_host::BackendError> + Send + 'static,
    port: u16,
    name: Option<String>,
    pair: bool,
) -> Result<(), StartError> {
    let stop = Arc::new(AtomicBool::new(false));
    let flag = stop.clone();
    ctrlc::set_handler(move || flag.store(true, Ordering::Relaxed)).map_err(|err| {
        StartError::Service(confey_net::Error::Io(std::io::Error::other(err)).into())
    })?;

    let options = Options {
        bind: ([0, 0, 0, 0], port).into(),
        name: name.unwrap_or_else(default_name),
    };
    let host = HostHandle::start(store, options, make_backend, log_event)?;
    if pair {
        match host.start_pairing() {
            Ok(offer) => show_invite(&offer.uri),
            Err(err) => tracing::warn!("could not start pairing: {err}"),
        }
    } else {
        tracing::info!("pairing is off; use `run --pair` to add a phone");
    }
    while !stop.load(Ordering::Relaxed) {
        std::thread::sleep(Duration::from_millis(100));
    }
    host.stop();
    Ok(())
}

fn log_event(event: HostEvent) {
    match event {
        HostEvent::Ready { addr, .. } => tracing::info!("listening on port {}", addr.port()),
        HostEvent::Paired(key) => tracing::info!("paired new device {}", key.fingerprint()),
        HostEvent::Connected(key) => tracing::info!("device {} connected", key.fingerprint()),
        HostEvent::Disconnected => tracing::info!("device disconnected"),
        HostEvent::Rejected(key) => {
            tracing::warn!("refused unpaired device {}", key.fingerprint());
        }
        HostEvent::Warning(text) => tracing::warn!("{text}"),
        HostEvent::Failed(text) => tracing::error!("host stopped: {text}"),
    }
}

fn show_invite(uri: &str) {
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
