// SPDX-License-Identifier: GPL-3.0-or-later

//! Developer tool for exercising the confey link without a phone or a driver.

mod lag;
mod rtt;

use std::fs::File;
use std::io::{BufWriter, Write};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use clap::{Parser, Subcommand};
use confey_net::discovery::{Advertiser, browse};
use confey_net::{
    Client, Command as HostCommand, Event, Identity, Listener, PairingToken, PublicKey, Server,
};
use confey_proto::{Buttons, InputPacket, PadState, Stick, is_newer};

use crate::rtt::{RttStats, RttSummary};

#[derive(Parser)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run a host that echoes every valid packet back and logs what it receives. Prints its key on start.
    Serve {
        #[arg(long, default_value_t = 0)]
        port: u16,
        #[arg(long, default_value = "confey-probe")]
        name: String,
    },
    /// Forward UDP between a phone and a host while delaying and dropping datagrams in both directions.
    /// Point the phone at `--listen` and the host at `--to`.
    Lag {
        #[arg(long)]
        listen: SocketAddr,
        /// Host address, as HOST:PORT.
        #[arg(long)]
        to: String,
        #[arg(long, default_value_t = 0)]
        delay_ms: u64,
        /// Each datagram's delay varies uniformly by +/- this much, never below zero.
        #[arg(long, default_value_t = 0)]
        jitter_ms: u64,
        /// Share of datagrams dropped, independently in each direction.
        #[arg(long, default_value_t = 0.0, value_parser = loss_percent)]
        loss: f64,
        /// Seed for the drop and jitter choices. Random when omitted, and printed on start.
        #[arg(long)]
        seed: Option<u64>,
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
        #[arg(long, default_value_t = 125, value_parser = clap::value_parser!(u64).range(1..))]
        rate: u64,
        /// How long to wait for late echoes after the last packet.
        #[arg(long, default_value_t = 500)]
        grace_ms: u64,
        /// Write `seq,rtt_us` for every echo that came back.
        #[arg(long)]
        csv: Option<PathBuf>,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    match Cli::parse().command {
        Command::Serve { port, name } => serve(port, &name),
        Command::Lag {
            listen,
            to,
            delay_ms,
            jitter_ms,
            loss,
            seed,
        } => lag::run(&lag::LagOptions {
            listen,
            to,
            impairment: lag::Impairment {
                delay: Duration::from_millis(delay_ms),
                jitter: Duration::from_millis(jitter_ms),
                loss_percent: loss,
            },
            seed: seed.unwrap_or_else(now_us),
        }),
        Command::Send {
            host_key,
            token,
            addr,
            seconds,
            rate,
            grace_ms,
            csv,
        } => send(&SendOptions {
            host_key: &host_key,
            token: token.as_deref(),
            addr,
            seconds,
            rate,
            grace: Duration::from_millis(grace_ms),
            csv,
        }),
    }
}

fn loss_percent(text: &str) -> Result<f64, String> {
    let value: f64 = text
        .parse()
        .map_err(|_| format!("`{text}` is not a number"))?;
    if (0.0..=100.0).contains(&value) {
        Ok(value)
    } else {
        Err("loss must be between 0 and 100".into())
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
    last_seq: Option<u32>,
}

impl Stats {
    fn summary(&self) -> String {
        format!(
            "received={} stale={} malformed={}",
            self.received, self.stale, self.malformed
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
    let (commands, rx) = mpsc::channel();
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
                // Sent from the callback, so the echo leaves on the next loop pass, not after a tick.
                let _ = commands.send(HostCommand::Send(bytes));
                if stats
                    .last_seq
                    .is_some_and(|last| !is_newer(packet.seq, last))
                {
                    stats.stale += 1;
                    return;
                }
                stats.last_seq = Some(packet.seq);
                stats.received += 1;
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

struct SendOptions<'a> {
    host_key: &'a str,
    token: Option<&'a str>,
    addr: Option<SocketAddr>,
    seconds: u64,
    rate: u64,
    grace: Duration,
    csv: Option<PathBuf>,
}

/// Remembers when each packet left so its echo can be timed on the sender's own monotonic clock.
struct Echoes {
    sent_at: Vec<Option<Instant>>,
    rtts: Vec<(u32, Duration)>,
}

impl Echoes {
    fn new(total: usize) -> Self {
        Self {
            sent_at: vec![None; total],
            rtts: Vec::new(),
        }
    }

    fn mark_sent(&mut self, seq: u32, at: Instant) {
        self.sent_at[seq as usize] = Some(at);
    }

    /// A duplicate or unknown echo is ignored, because `take` clears the slot.
    fn record(&mut self, payload: &[u8], arrived: Instant) {
        let Ok(packet) = InputPacket::decode(payload) else {
            return;
        };
        let sent = self
            .sent_at
            .get_mut(packet.seq as usize)
            .and_then(Option::take);
        if let Some(sent) = sent {
            self.rtts.push((packet.seq, arrived.duration_since(sent)));
        }
    }

    fn by_seq(mut self) -> Vec<(u32, Duration)> {
        self.rtts.sort_unstable_by_key(|&(seq, _)| seq);
        self.rtts
    }
}

/// Waits in `recv` until `deadline`, timing every echo that arrives meanwhile.
fn collect_until(
    client: &mut Client,
    deadline: Instant,
    echoes: &mut Echoes,
) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        let now = Instant::now();
        if now >= deadline {
            return Ok(());
        }
        // A zero read timeout means "block forever" to the socket, so never ask for less than 1 ms.
        let wait = (deadline - now).max(Duration::from_millis(1));
        let reply = client.recv(wait)?;
        let arrived = Instant::now();
        if let Some(payload) = reply {
            echoes.record(&payload, arrived);
        }
    }
}

fn send(options: &SendOptions) -> Result<(), Box<dyn std::error::Error>> {
    let host = PublicKey::from_hex(options.host_key)?;
    let addr = match options.addr {
        Some(addr) => addr,
        None => browse(Duration::from_secs(3))?
            .into_iter()
            .find(|found| found.fingerprint == host.fingerprint())
            .and_then(|found| found.addrs.first().copied())
            .ok_or("no host with that key found over mDNS")?,
    };
    println!("connecting to {addr}");
    let identity = Identity::generate()?;
    let mut client = match options.token {
        Some(token) => Client::pair(&identity, &host, &PairingToken::from_hex(token)?, addr)?,
        None => Client::connect(&identity, &host, addr)?,
    };

    let interval = Duration::from_micros(1_000_000 / options.rate);
    let total = options.seconds * options.rate;
    let mut echoes = Echoes::new(total as usize);
    let start = Instant::now();
    for seq in 0..total as u32 {
        collect_until(&mut client, start + interval * seq, &mut echoes)?;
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
            seq,
            timestamp_us: now_us(),
            pad_id: 0,
            state,
        };
        let payload = packet.encode();
        echoes.mark_sent(seq, Instant::now());
        client.send(&payload)?;
    }
    collect_until(&mut client, Instant::now() + options.grace, &mut echoes)?;

    let rtts = echoes.by_seq();
    if let Some(path) = &options.csv {
        write_csv(path, &rtts)?;
    }
    let samples: Vec<Duration> = rtts.iter().map(|&(_, rtt)| rtt).collect();
    print_summary(&RttSummary::from(&samples, total));
    Ok(())
}

fn write_csv(path: &Path, rtts: &[(u32, Duration)]) -> std::io::Result<()> {
    let mut out = BufWriter::new(File::create(path)?);
    writeln!(out, "seq,rtt_us")?;
    for (seq, rtt) in rtts {
        writeln!(out, "{seq},{}", rtt.as_micros())?;
    }
    out.flush()
}

fn ms(value: Duration) -> String {
    format!("{:.2}", value.as_secs_f64() * 1000.0)
}

fn print_summary(summary: &RttSummary) {
    println!(
        "sent={} received={} loss={:.2}%",
        summary.sent,
        summary.received,
        summary.loss_percent()
    );
    let Some(RttStats {
        min,
        mean,
        p50,
        p95,
        p99,
        max,
        jitter,
    }) = &summary.stats
    else {
        println!("no echoes came back, so there is no RTT to report");
        return;
    };
    println!(
        "RTT ms: min={} mean={} p50={} p95={} p99={} max={}",
        ms(*min),
        ms(*mean),
        ms(*p50),
        ms(*p95),
        ms(*p99),
        ms(*max)
    );
    println!(
        "jitter ms: {} (mean |difference| of consecutive RTTs)",
        ms(*jitter)
    );
    println!(
        "one-way estimate ms: {} (ASSUMPTION: RTT p50 / 2, true only if both directions take equally long; not measured)",
        ms(*p50 / 2)
    );
}
