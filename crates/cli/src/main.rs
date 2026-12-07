mod output;

use std::net::{IpAddr, ToSocketAddrs};
use std::process::ExitCode;
use std::time::Duration;

use clap::Parser;
use hoptrace_core::{AnyProber, Session, SessionConfig};

/// Traceroute and ping in one tool.
///
/// Exit codes: 0 destination reached, 1 destination not reached, 2 usage or runtime error.
#[derive(Parser, Debug)]
#[command(name = "hoptrace", version)]
struct Args {
    /// Host name or IP address to trace
    host: String,

    /// Number of probe cycles
    #[arg(short = 'c', long, default_value_t = 10, value_parser = clap::value_parser!(u32).range(1..))]
    count: u32,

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

async fn run(args: Args) -> Result<ExitCode, String> {
    let family = match (args.ipv4, args.ipv6) {
        (true, _) => Family::V4,
        (_, true) => Family::V6,
        _ => Family::Any,
    };
    let target = resolve(&args.host, family).await?;
    let prober = AnyProber::auto()?;
    let session = Session::new(
        SessionConfig {
            target,
            max_hops: args.max_hops,
            payload_len: usize::from(args.size),
            interval: Duration::from_secs_f64(args.interval),
            timeout: Duration::from_secs_f64(args.timeout),
            cycles: Some(args.count),
        },
        prober,
    );

    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    session.run(ctrl_c).await.map_err(|e| e.to_string())?;

    let snapshot = session.snapshot();
    println!(
        "hoptrace to {} ({target}), {} cycles",
        args.host, snapshot.cycles_done
    );
    print!("{}", output::render_table(&snapshot, &|a| a.to_string()));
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
