use clap::Parser;

/// Traceroute and ping in one tool.
#[derive(Parser, Debug)]
#[command(name = "hoptrace", version)]
struct Args {
    /// Host name or IP address to trace
    host: String,

    /// Number of probe cycles in report mode
    #[arg(short = 'c', long, default_value_t = 10)]
    count: u32,

    /// Seconds between probe cycles
    #[arg(short = 'i', long, default_value_t = 1.0)]
    interval: f64,

    /// Payload size in bytes
    #[arg(short = 's', long, default_value_t = 64)]
    size: usize,

    /// Maximum number of hops
    #[arg(short = 'm', long = "max-hops", default_value_t = 30)]
    max_hops: u8,

    /// Do not resolve host names
    #[arg(short = 'n', long = "no-dns")]
    no_dns: bool,
}

fn main() {
    let args = Args::parse();
    // M1 will wire this to hoptrace-core's session engine.
    eprintln!("hoptrace: not implemented yet (target: {})", args.host);
    std::process::exit(2);
}
