// SPDX-License-Identifier: GPL-3.0-or-later

//! Developer tool for exercising the confey link without a phone or a driver.

use std::net::SocketAddr;
use std::sync::atomic::AtomicBool;
use std::thread::sleep;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use confey_net::discovery::{Advertiser, browse};
use confey_net::{Client, Event, Identity, Listener, PairingToken, PublicKey, Server};
use confey_proto::{Buttons, InputPacket, PadState, Stick, is_newer};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a host that logs the input it receives. Prints its key on start.
    Serve {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long, default_value = "confey-probe")]
        name: String,
    },
    /// Act as a phone: toggle button A and sweep the left stick.
    Send {
        /// Host public key printed by `serve`.
        #[arg(long)]
        host_key: String,
        /// Pairing token printed by `serve`. Needed only the first time.
        #[arg(long)]
        token: Option<String>,
        /// Host address. When omitted, the host is found over mDNS.
        #[arg(long)]
        addr: Option<SocketAddr>,
        #[arg(long, default_value_t = 3)]
        seconds: u64,
        /// Packets per second.
        #[arg(long, default_value_t = 125)]
        rate: u64,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Serve { port, name } => serve(port, &name),
        Command::Send {
            host_key,
            token,
            addr,
            seconds,
            rate,
        } => send(&host_key, token.as_deref(), addr, seconds, rate),
    }
}

fn now_us() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_micros() as u64)
}

#[derive(Default)]
struct Stats {
    received: u64,
    stale: u64,
    malformed: u64,
    latency_sum_us: u64,
    latency_max_us: u64,
    last_seq: Option<u32>,
}

impl Stats {
    fn summary(&self) -> String {
        let avg = self.latency_sum_us.checked_div(self.received).unwrap_or(0);
        format!(
            "received={} stale={} malformed={} latency avg={}us max={}us",
            self.received, self.stale, self.malformed, avg, self.latency_max_us
        )
    }
}

fn serve(port: u16, name: &str) -> Result<(), Box<dyn std::error::Error>> {
    let identity = Identity::generate()?;
    let mut listener = Listener::new(identity.clone(), [], confey_net::DEFAULT_TIMEOUT);
    let token = PairingToken::generate()?;
    listener.start_pairing(token.clone(), Instant::now(), Duration::from_secs(300));
    let mut server = Server::bind(([0, 0, 0, 0], port).into(), listener)?;
    let local_port = server.local_addr()?.port();
    let _advertiser = Advertiser::start(name, local_port, &identity.public())?;
    println!("host key: {}", identity.public().to_hex());
    println!("pairing token: {}", token.to_hex());
    println!("listening on port {local_port}");

    let mut stats = Stats::default();
    let (_commands, rx) = std::sync::mpsc::channel();
    server.run(&AtomicBool::new(false), &rx, |event| match event {
        Event::Connected(peer) => println!("connected: {}", peer.fingerprint()),
        Event::Rejected(peer) => println!("rejected: {}", peer.fingerprint()),
        Event::Paired(peer) => println!("paired: {}", peer.fingerprint()),
        Event::Disconnected => {
            println!("disconnected: {}", stats.summary());
            stats = Stats::default();
        }
        Event::Data(bytes) => match InputPacket::decode(&bytes) {
            Ok(packet) => {
                if stats
                    .last_seq
                    .is_some_and(|last| !is_newer(packet.seq, last))
                {
                    stats.stale += 1;
                    return;
                }
                stats.last_seq = Some(packet.seq);
                let latency = now_us().saturating_sub(packet.timestamp_us);
                stats.received += 1;
                stats.latency_sum_us += latency;
                stats.latency_max_us = stats.latency_max_us.max(latency);
                if packet.seq % 125 == 0 {
                    println!(
                        "seq={} A={} lx={}",
                        packet.seq,
                        packet.state.buttons.contains(Buttons::A),
                        packet.state.left_stick.x
                    );
                }
            }
            Err(_) => stats.malformed += 1,
        },
    })?;
    Ok(())
}

fn send(
    host_key: &str,
    token: Option<&str>,
    addr: Option<SocketAddr>,
    seconds: u64,
    rate: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    let host = PublicKey::from_hex(host_key)?;
    let addr = match addr {
        Some(addr) => addr,
        None => browse(Duration::from_secs(3))?
            .into_iter()
            .find(|found| found.fingerprint == host.fingerprint())
            .and_then(|found| found.addrs.first().copied())
            .ok_or("no host with that key found over mDNS")?,
    };
    println!("connecting to {addr}");
    let identity = Identity::generate()?;
    let mut client = match token {
        Some(token) => Client::pair(&identity, &host, &PairingToken::from_hex(token)?, addr)?,
        None => Client::connect(&identity, &host, addr)?,
    };

    let interval = Duration::from_micros(1_000_000 / rate);
    let start = Instant::now();
    let total = seconds * rate;
    for seq in 0..total {
        let elapsed = start.elapsed().as_secs_f32();
        let mut state = PadState::default();
        state
            .buttons
            .set(Buttons::A, (elapsed * 2.0) as u32 % 2 == 0);
        state.left_stick = Stick {
            x: ((elapsed * 3.0).sin() * 32767.0) as i16,
            y: 0,
        };
        let packet = InputPacket {
            seq: seq as u32,
            timestamp_us: now_us(),
            pad_id: 0,
            state,
        };
        client.send(&packet.encode())?;
        sleep((start + interval * (seq as u32 + 1)).saturating_duration_since(Instant::now()));
    }
    println!("sent {total} packets");
    Ok(())
}
