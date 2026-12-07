//! Text rendering of a session snapshot.

use std::fmt::Write;
use std::net::IpAddr;
use std::time::Duration;

use hoptrace_core::Snapshot;

/// Milliseconds with one decimal, or `-` when there is no value.
fn ms(d: Option<Duration>) -> String {
    d.map_or_else(
        || "-".to_string(),
        |d| format!("{:.1}", d.as_secs_f64() * 1000.0),
    )
}

/// An mtr-style table. `name_of` turns an address into the text shown for it.
pub fn render_table(snap: &Snapshot, name_of: &dyn Fn(IpAddr) -> String) -> String {
    let mut out = String::new();
    let _ = writeln!(
        out,
        "{:>3}  {:<40} {:>6} {:>5} {:>7} {:>7} {:>7} {:>7} {:>7}",
        "Hop", "Host", "Loss%", "Snt", "Last", "Avg", "Best", "Wrst", "StDev"
    );
    for (i, hop) in snap.hops.iter().take(snap.visible_len()).enumerate() {
        let s = &hop.stats;
        let host = hop
            .addrs
            .first()
            .map_or_else(|| "???".to_string(), |a| name_of(*a));
        let _ = writeln!(
            out,
            "{:>3}  {:<40} {:>5.1}% {:>5} {:>7} {:>7} {:>7} {:>7} {:>7}",
            i + 1,
            host,
            s.loss_percent(),
            s.sent(),
            ms(s.last()),
            ms(s.avg()),
            ms(s.best()),
            ms(s.worst()),
            ms(s.stddev()),
        );
        for extra in hop.addrs.iter().skip(1) {
            let _ = writeln!(out, "     {}", name_of(*extra));
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use hoptrace_core::{Hop, HopStats};
    use std::net::Ipv4Addr;

    fn hop(addrs: &[Ipv4Addr], replies_ms: &[u64], timeouts: u32) -> Hop {
        let mut stats = HopStats::new();
        for ms in replies_ms {
            stats.record_reply(Duration::from_millis(*ms));
        }
        for _ in 0..timeouts {
            stats.record_timeout();
        }
        Hop {
            stats,
            addrs: addrs.iter().copied().map(IpAddr::V4).collect(),
        }
    }

    fn plain(a: IpAddr) -> String {
        a.to_string()
    }

    #[test]
    fn renders_header_rows_and_ecmp_lines() {
        let snap = Snapshot {
            hops: vec![
                hop(&[Ipv4Addr::new(10, 0, 0, 1)], &[10, 20, 30], 1),
                hop(
                    &[Ipv4Addr::new(10, 0, 1, 1), Ipv4Addr::new(10, 0, 1, 2)],
                    &[5],
                    0,
                ),
                hop(&[], &[], 0),
            ],
            reached_at: Some(2),
            cycles_done: 4,
        };
        let text = render_table(&snap, &plain);
        let lines: Vec<&str> = text.lines().collect();
        assert!(lines[0].starts_with("Hop"));
        assert!(lines[1].contains("10.0.0.1"));
        assert!(lines[1].contains("25.0%"), "1 of 4 lost: {}", lines[1]);
        assert!(lines[1].contains("20.0"), "avg 20 ms: {}", lines[1]);
        assert!(lines[2].contains("10.0.1.1"));
        assert_eq!(
            lines[3].trim(),
            "10.0.1.2",
            "extra ECMP address on its own line"
        );
        assert_eq!(lines.len(), 4, "hop 3 is beyond the destination and hidden");
    }

    #[test]
    fn silent_hop_shows_placeholders() {
        let snap = Snapshot {
            hops: vec![hop(&[], &[], 3)],
            reached_at: None,
            cycles_done: 3,
        };
        let text = render_table(&snap, &plain);
        let row = text.lines().nth(1).unwrap();
        assert!(row.contains("???"));
        assert!(row.contains("100.0%"));
        assert!(row.contains(" - "));
    }
}
