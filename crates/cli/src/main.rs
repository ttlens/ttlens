mod output;
mod terminal;

use std::io::IsTerminal;
use std::net::{IpAddr, ToSocketAddrs};
use std::process::ExitCode;
use std::sync::Arc;
use std::time::Duration;

use clap::Parser;
use hoptrace_core::{AnyProber, Backend, Resolver, Session, SessionConfig, Snapshot};

use output::Target;

/// Traceroute and ping in one tool.
///
/// On a terminal hoptrace shows a live view until you press Ctrl+C. With --report, --json or
/// --csv, or when output is piped, it runs a fixed number of cycles and prints the result.
///
/// Exit codes: 0 destination reached, 1 destination not reached, 2 usage or runtime error.
#[derive(Parser, Debug)]
#[command(name = "hoptrace", version)]
struct Args {
    /// Host name or IP address to trace
    host: String,

    /// Number of probe cycles (report mode default: 10; live mode default: until Ctrl+C)
    #[arg(short = 'c', long, value_parser = clap::value_parser!(u32).range(1..))]
    count: Option<u32>,

    /// Seconds between probe cycles
    #[arg(short = 'i', long, default_value_t = 1.0, value_parser = positive_secs)]
    interval: f64,

    /// Seconds to wait for each reply
    #[arg(short = 'w', long, default_value_t = 2.0, value_parser = positive_secs)]
    timeout: f64,

    /// Payload size in bytes
    #[arg(short = 's', long, default_value_t = 64, value_parser = clap::value_parser!(u16).range(0..=65000))]
    size: u16,

    /// Maximum number of hops
    #[arg(short = 'm', long = "max-hops", default_value_t = 30, value_parser = clap::value_parser!(u8).range(1..))]
    max_hops: u8,

    /// Do not resolve addresses to host names
    #[arg(short = 'n', long = "no-dns")]
    no_dns: bool,

    /// Use IPv4 only
    #[arg(short = '4', conflicts_with = "ipv6")]
    ipv4: bool,

    /// Use IPv6 only
    #[arg(short = '6')]
    ipv6: bool,

    /// Probe method: auto, icmp (Windows API, no admin needed) or raw (may need admin/root, see README)
    #[arg(long, value_enum, default_value_t = BackendArg::Auto)]
    backend: BackendArg,

    /// Run the cycles, then print a text report
    #[arg(short = 'r', long, conflicts_with_all = ["json", "csv"])]
    report: bool,

    /// Run the cycles, then print JSON
    #[arg(long, conflicts_with = "csv")]
    json: bool,

    /// Run the cycles, then print CSV
    #[arg(long)]
    csv: bool,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
enum BackendArg {
    Auto,
    Icmp,
    Raw,
}

impl From<BackendArg> for Backend {
    fn from(b: BackendArg) -> Self {
        match b {
            BackendArg::Auto => Self::Auto,
            BackendArg::Icmp => Self::Icmp,
            BackendArg::Raw => Self::Raw,
        }
    }
}

fn positive_secs(s: &str) -> Result<f64, String> {
    let v: f64 = s.parse().map_err(|_| format!("`{s}` is not a number"))?;
    if v.is_finite() && v > 0.0 && v <= 3600.0 {
        Ok(v)
    } else {
        Err("must be greater than 0 and at most 3600".into())
    }
}

#[derive(Clone, Copy)]
enum Family {
    Any,
    V4,
    V6,
}

impl Family {
    fn allows(self, ip: &IpAddr) -> bool {
        match self {
            Self::Any => true,
            Self::V4 => ip.is_ipv4(),
            Self::V6 => ip.is_ipv6(),
        }
    }
}

/// Resolve `host` to one address of the wanted family.
async fn resolve(host: &str, family: Family) -> Result<IpAddr, String> {
    if let Ok(ip) = host.parse::<IpAddr>() {
        return if family.allows(&ip) {
            Ok(ip)
        } else {
            Err(format!("{ip} is not of the requested IP version"))
        };
    }
    let name = host.to_owned();
    let addrs = tokio::task::spawn_blocking(move || {
        (name.as_str(), 0)
            .to_socket_addrs()
            .map(|it| it.map(|sa| sa.ip()).collect::<Vec<_>>())
    })
    .await
    .map_err(|e| e.to_string())?
    .map_err(|e| format!("cannot resolve {host}: {e}"))?;
    addrs
        .into_iter()
        .find(|ip| family.allows(ip))
        .ok_or_else(|| format!("{host} has no address of the requested IP version"))
}

async fn ctrl_c() {
    let _ = tokio::signal::ctrl_c().await;
}

fn addresses(snapshot: &Snapshot) -> Vec<IpAddr> {
    snapshot
        .hops
        .iter()
        .flat_map(|h| h.addrs.iter().copied())
        .collect()
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Table,
    Json,
    Csv,
}

/// Print the final result of a finished session.
async fn print_result(
    snapshot: &Snapshot,
    target: &Target<'_>,
    resolver: &Resolver,
    format: Format,
) {
    resolver
        .resolve_all(addresses(snapshot), Duration::from_secs(4))
        .await;
    let names = |ip| resolver.name(ip);
    match format {
        Format::Table => {
            println!(
                "hoptrace to {} ({}), {} cycles",
                target.host, target.address, snapshot.cycles_done
            );
            print!("{}", output::render_table(snapshot, &names));
        }
        Format::Json => println!("{}", output::render_json(snapshot, target, &names)),
        Format::Csv => print!("{}", output::render_csv(snapshot, &names)),
    }
}

/// Run until finished or Ctrl+C, redrawing the table in the alternate screen.
async fn run_live(
    session: Arc<Session<AnyProber>>,
    target: &Target<'_>,
    resolver: &Resolver,
) -> Result<(), String> {
    let runner = {
        let session = Arc::clone(&session);
        tokio::spawn(async move { session.run(ctrl_c()).await })
    };
    {
        let _screen = terminal::AltScreen::enter();
        let mut tick = tokio::time::interval(Duration::from_millis(250));
        loop {
            tick.tick().await;
            let snapshot = session.snapshot();
            for ip in addresses(&snapshot) {
                resolver.request(ip);
            }
            let names = |ip| resolver.name(ip);
            let frame = format!(
                "hoptrace to {} ({})   cycles: {}   Ctrl+C to quit\n\n{}",
                target.host,
                target.address,
                snapshot.cycles_done,
                output::render_table(&snapshot, &names)
            );
            terminal::draw(&frame);
            if runner.is_finished() {
                break;
            }
        }
    }
    runner
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())
}

async fn run(args: Args) -> Result<ExitCode, String> {
    let family = match (args.ipv4, args.ipv6) {
        (true, _) => Family::V4,
        (_, true) => Family::V6,
        _ => Family::Any,
    };
    let address = resolve(&args.host, family).await?;
    let target = Target {
        host: &args.host,
        address,
    };

    let format = if args.json {
        Format::Json
    } else if args.csv {
        Format::Csv
    } else {
        Format::Table
    };
    let batch = args.report
        || format != Format::Table
        || !std::io::stdout().is_terminal()
        || !terminal::supports_ansi();
    let cycles = match (args.count, batch) {
        (Some(n), _) => Some(n),
        (None, true) => Some(10),
        (None, false) => None,
    };

    let session = Arc::new(Session::new(
        SessionConfig {
            target: address,
            max_hops: args.max_hops,
            payload_len: usize::from(args.size),
            interval: Duration::from_secs_f64(args.interval),
            timeout: Duration::from_secs_f64(args.timeout),
            cycles,
        },
        AnyProber::new(args.backend.into())?,
    ));
    let resolver = if args.no_dns {
        Resolver::disabled()
    } else {
        Resolver::system()
    };

    if batch {
        session.run(ctrl_c()).await.map_err(|e| e.to_string())?;
    } else {
        run_live(Arc::clone(&session), &target, &resolver).await?;
    }

    let snapshot = session.snapshot();
    print_result(&snapshot, &target, &resolver, format).await;
    Ok(if snapshot.reached_at.is_some() {
        ExitCode::SUCCESS
    } else {
        ExitCode::from(1)
    })
}

#[tokio::main]
async fn main() -> ExitCode {
    match run(Args::parse()).await {
        Ok(code) => code,
        Err(message) => {
            eprintln!("hoptrace: {message}");
            ExitCode::from(2)
        }
    }
}
