//! Rendering of a session snapshot: text table, JSON, CSV and HTML. Shared by the CLI and the GUI
//! so both front ends produce identical output.

use std::fmt::Write;
use std::net::IpAddr;
use std::time::Duration;

use crate::{Hop, Snapshot};
use serde_json::{json, Value};

/// Resolves an address to a host name, if one is known.
pub type Names<'a> = &'a dyn Fn(IpAddr) -> Option<String>;

/// What the run was asked to trace.
pub struct Target<'a> {
    pub host: &'a str,
    pub address: IpAddr,
}

/// Text shown for an address: its name if known, otherwise the address itself.
fn label(ip: IpAddr, names: Names) -> String {
    names(ip).unwrap_or_else(|| ip.to_string())
}

/// Milliseconds with one decimal, or `-` when there is no value.
fn ms(d: Option<Duration>) -> String {
    d.map_or_else(
        || "-".to_string(),
        |d| format!("{:.1}", d.as_secs_f64() * 1000.0),
    )
}

/// An mtr-style table.
pub fn render_table(snap: &Snapshot, names: Names) -> String {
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
            .map_or_else(|| "???".to_string(), |a| label(*a, names));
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
            let _ = writeln!(out, "     {}", label(*extra, names));
        }
    }
    out
}

/// Milliseconds as a JSON number rounded to microseconds, or null.
fn ms_json(d: Option<Duration>) -> Value {
    d.map_or(Value::Null, |d| {
        json!((d.as_secs_f64() * 1e6).round() / 1e3)
    })
}

fn hop_json(index: usize, hop: &Hop, names: Names) -> Value {
    let s = &hop.stats;
    let addresses: Vec<Value> = hop
        .addrs
        .iter()
        .map(|a| json!({ "ip": a.to_string(), "name": names(*a) }))
        .collect();
    json!({
        "hop": index + 1,
        "addresses": addresses,
        "loss_percent": s.loss_percent(),
        "sent": s.sent(),
        "received": s.received(),
        "last_ms": ms_json(s.last()),
        "avg_ms": ms_json(s.avg()),
        "best_ms": ms_json(s.best()),
        "worst_ms": ms_json(s.worst()),
        "stddev_ms": ms_json(s.stddev()),
    })
}

/// Pretty-printed JSON document. The field names are a stable interface.
pub fn render_json(snap: &Snapshot, target: &Target, names: Names) -> String {
    let hops: Vec<Value> = snap
        .hops
        .iter()
        .take(snap.visible_len())
        .enumerate()
        .map(|(i, hop)| hop_json(i, hop, names))
        .collect();
    let doc = json!({
        "target": target.host,
        "address": target.address.to_string(),
        "cycles": snap.cycles_done,
        "reached": snap.reached_at.is_some(),
        "hops": hops,
    });
    // Serializing a `Value` cannot fail.
    serde_json::to_string_pretty(&doc).unwrap_or_default()
}

/// Quote a CSV field when it contains a comma, quote or line break.
fn csv_field(s: &str) -> String {
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s.to_string()
    }
}

fn csv_ms(d: Option<Duration>) -> String {
    d.map_or_else(String::new, |d| format!("{:.3}", d.as_secs_f64() * 1000.0))
}

/// CSV with one row per hop. Further addresses of a hop (ECMP) go in `other_addresses`.
pub fn render_csv(snap: &Snapshot, names: Names) -> String {
    let mut out = String::from(
        "hop,address,host,loss_percent,sent,received,last_ms,avg_ms,best_ms,worst_ms,stddev_ms,other_addresses\n",
    );
    for (i, hop) in snap.hops.iter().take(snap.visible_len()).enumerate() {
        let s = &hop.stats;
        let first = hop.addrs.first();
        let others = hop
            .addrs
            .iter()
            .skip(1)
            .map(ToString::to_string)
            .collect::<Vec<_>>()
            .join(";");
        let _ = writeln!(
            out,
            "{},{},{},{:.1},{},{},{},{},{},{},{},{}",
            i + 1,
            first.map_or_else(String::new, ToString::to_string),
            csv_field(&first.and_then(|a| names(*a)).unwrap_or_default()),
            s.loss_percent(),
            s.sent(),
            s.received(),
            csv_ms(s.last()),
            csv_ms(s.avg()),
            csv_ms(s.best()),
            csv_ms(s.worst()),
            csv_ms(s.stddev()),
            csv_field(&others),
        );
    }
    out
}

/// Escape text for HTML element content and attribute values.
fn html_escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// The loss class used by the page's CSS: no loss, some loss, heavy loss.
fn loss_class(loss_percent: f64) -> &'static str {
    if loss_percent == 0.0 {
        "ok"
    } else if loss_percent < 5.0 {
        "warn"
    } else {
        "bad"
    }
}

/// A self-contained HTML page (inline CSS, no scripts, no external files) with the table, for
/// attaching to a report. Every name and address is escaped.
pub fn render_html(snap: &Snapshot, target: &Target, names: Names) -> String {
    let host = html_escape(target.host);
    let address = target.address.to_string();
    let reached = if snap.reached_at.is_some() {
        "reached"
    } else {
        "not reached"
    };
    let mut out = String::new();
    let _ = write!(
        out,
        "<!DOCTYPE html>\n<html lang=\"en\">\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\n\
         <title>TTLens: {host} ({address})</title>\n<style>\n\
         body{{font-family:system-ui,sans-serif;margin:2rem;color:#0f172a;background:#fff}}\n\
         h1{{font-size:1.3rem;margin:0 0 .25rem}}\n\
         p{{margin:0 0 1rem;color:#475569}}\n\
         table{{border-collapse:collapse;font-size:.9rem}}\n\
         th,td{{padding:.35rem .7rem;border-bottom:1px solid #cbd5e1;text-align:right}}\n\
         th{{color:#475569;font-weight:600}}\n\
         td.name,th.name{{text-align:left}}\n\
         td.num{{font-family:ui-monospace,Consolas,monospace}}\n\
         .ok{{color:#15803d}}.warn{{color:#b45309}}.bad{{color:#b91c1c}}\n\
         .extra{{display:block;color:#475569;font-size:.85em}}\n\
         </style>\n</head>\n<body>\n<h1>Path to {host} ({address})</h1>\n\
         <p>{cycles} cycles, destination {reached}. Generated by TTLens.</p>\n\
         <table>\n<thead><tr><th>#</th><th class=\"name\">Host</th><th>Loss</th><th>Sent</th>\
         <th>Recv</th><th>Last</th><th>Avg</th><th>Best</th><th>Worst</th><th>StDev</th></tr></thead>\n<tbody>\n",
        cycles = snap.cycles_done,
    );
    for (i, hop) in snap.hops.iter().take(snap.visible_len()).enumerate() {
        let s = &hop.stats;
        let mut cell = match hop.addrs.first() {
            Some(first) => {
                let mut cell = html_escape(&label(*first, names));
                if names(*first).is_some() {
                    let _ = write!(cell, "<span class=\"extra\">{first}</span>");
                }
                cell
            }
            None => "???".to_string(),
        };
        for extra in hop.addrs.iter().skip(1) {
            let _ = write!(
                cell,
                "<span class=\"extra\">{}</span>",
                html_escape(&label(*extra, names))
            );
        }
        let _ = writeln!(
            out,
            "<tr><td>{}</td><td class=\"name\">{cell}</td><td class=\"num {}\">{:.1}%</td>\
             <td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td>\
             <td class=\"num\">{}</td><td class=\"num\">{}</td><td class=\"num\">{}</td>\
             <td class=\"num\">{}</td></tr>",
            i + 1,
            loss_class(s.loss_percent()),
            s.loss_percent(),
            s.sent(),
            s.received(),
            ms(s.last()),
            ms(s.avg()),
            ms(s.best()),
            ms(s.worst()),
            ms(s.stddev()),
        );
    }
    out.push_str("</tbody>\n</table>\n</body>\n</html>\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::HopStats;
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

    fn no_names(_: IpAddr) -> Option<String> {
        None
    }

    fn sample() -> Snapshot {
        Snapshot {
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
        }
    }

    #[test]
    fn table_has_header_rows_and_ecmp_lines() {
        let text = render_table(&sample(), &no_names);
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
    fn table_prefers_names_over_addresses() {
        let names = |ip: IpAddr| {
            (ip == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))).then(|| "gw.lan".to_string())
        };
        let text = render_table(&sample(), &names);
        assert!(text.lines().nth(1).unwrap().contains("gw.lan"));
        assert!(text.lines().nth(2).unwrap().contains("10.0.1.1"));
    }

    #[test]
    fn silent_hop_shows_placeholders() {
        let snap = Snapshot {
            hops: vec![hop(&[], &[], 3)],
            reached_at: None,
            cycles_done: 3,
        };
        let text = render_table(&snap, &no_names);
        let row = text.lines().nth(1).unwrap();
        assert!(row.contains("???"));
        assert!(row.contains("100.0%"));
        assert!(row.contains(" - "));
    }

    #[test]
    fn json_has_the_documented_fields() {
        let target = Target {
            host: "example.test",
            address: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
        };
        let names = |ip: IpAddr| {
            (ip == IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1))).then(|| "gw.lan".to_string())
        };
        let doc: Value = serde_json::from_str(&render_json(&sample(), &target, &names)).unwrap();

        assert_eq!(doc["target"], "example.test");
        assert_eq!(doc["address"], "192.0.2.1");
        assert_eq!(doc["cycles"], 4);
        assert_eq!(doc["reached"], true);
        let hops = doc["hops"].as_array().unwrap();
        assert_eq!(hops.len(), 2, "hidden hops are not exported");
        assert_eq!(hops[0]["hop"], 1);
        assert_eq!(hops[0]["addresses"][0]["ip"], "10.0.0.1");
        assert_eq!(hops[0]["addresses"][0]["name"], "gw.lan");
        assert_eq!(hops[0]["loss_percent"], 25.0);
        assert_eq!(hops[0]["sent"], 4);
        assert_eq!(hops[0]["received"], 3);
        assert_eq!(hops[0]["avg_ms"], 20.0);
        assert_eq!(hops[1]["addresses"].as_array().unwrap().len(), 2);
        assert!(hops[1]["addresses"][0]["name"].is_null());
        assert!(
            hops[1]["stddev_ms"].is_null(),
            "one sample has no deviation"
        );
    }

    #[test]
    fn csv_has_header_and_one_row_per_hop() {
        let text = render_csv(&sample(), &no_names);
        let lines: Vec<&str> = text.lines().collect();
        assert_eq!(
            lines[0],
            "hop,address,host,loss_percent,sent,received,last_ms,avg_ms,best_ms,worst_ms,stddev_ms,other_addresses"
        );
        assert_eq!(lines.len(), 3);
        assert!(lines[1].starts_with("1,10.0.0.1,,25.0,4,3,30.000,20.000,10.000,30.000,10.000,"));
        assert!(
            lines[2].ends_with(",10.0.1.2"),
            "ECMP address in last column: {}",
            lines[2]
        );
    }

    fn html_target(host: &str) -> Target<'_> {
        Target {
            host,
            address: IpAddr::V4(Ipv4Addr::new(192, 0, 2, 1)),
        }
    }

    #[test]
    fn html_is_self_contained_and_has_one_row_per_hop() {
        let page = render_html(&sample(), &html_target("example.test"), &no_names);
        assert!(page.starts_with("<!DOCTYPE html>"));
        assert!(page.contains("<title>TTLens: example.test (192.0.2.1)</title>"));
        assert_eq!(
            page.matches("<tr><td>").count(),
            2,
            "hidden hops are not exported"
        );
        assert!(page.contains("10.0.1.2"), "ECMP address is listed");
        for forbidden in ["<script", "src=", "href=", "http://", "https://", "@import"] {
            assert!(!page.contains(forbidden), "{forbidden}");
        }
    }

    #[test]
    fn html_escapes_names_and_the_target() {
        let names = |_: IpAddr| Some("<script>alert(1)</script>".to_string());
        let page = render_html(&sample(), &html_target("<b>\"x\"&</b>"), &names);
        assert!(!page.contains("<script"), "{page}");
        assert!(!page.contains("<b>"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(page.contains("&lt;b&gt;&quot;x&quot;&amp;&lt;/b&gt;"));
    }

    #[test]
    fn html_colours_loss_by_health() {
        assert_eq!(loss_class(0.0), "ok");
        assert_eq!(loss_class(2.5), "warn");
        assert_eq!(loss_class(5.0), "bad");
        let page = render_html(&sample(), &html_target("h"), &no_names);
        assert!(
            page.contains("class=\"num bad\">25.0%"),
            "1 of 4 lost: {page}"
        );
    }

    #[test]
    fn csv_quotes_awkward_fields() {
        assert_eq!(csv_field("plain"), "plain");
        assert_eq!(csv_field("a,b"), "\"a,b\"");
        assert_eq!(csv_field("say \"hi\""), "\"say \"\"hi\"\"\"");
    }
}
