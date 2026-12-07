# TTLens

[![CI](https://github.com/ttlens/ttlens/actions/workflows/ci.yml/badge.svg)](https://github.com/ttlens/ttlens/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Traceroute and ping in one live view: per-hop loss, latency and jitter, in the spirit of `mtr`. Written in Rust, one executable, no installer.

```
$ ttlens example.com --report -c 10
ttlens to example.com (93.184.216.34), 10 cycles
Hop  Host                                      Loss%   Snt    Last     Avg    Best    Wrst   StDev
  1  gateway.lan                                0.0%    10     2.0     1.8     1.0     3.0     0.6
  2  203.0.113.1                                0.0%    10    17.0    17.4    16.0    19.0     1.0
  3  ???                                      100.0%    10       -       -       -       -       -
  4  93.184.216.34                              0.0%    10    19.0    19.2    18.0    21.0     0.9
```

## Install
Download the archive for your platform from the [releases page](https://github.com/ttlens/ttlens/releases) (Windows x64, Windows x86, Linux x64), check it against `SHA256SUMS`, and extract it. The Windows archives hold two programs: `ttlens.exe` (command line) and `ttlens-gui.exe` (window). The Linux archive holds `ttlens` only. The Windows builds have the C runtime built in, so nothing else needs installing.

Or build from source (Rust 1.85 or newer for the command-line tool, 1.95 for the window; on Windows also the Visual Studio Build Tools with the C++ workload):

```
cargo build --release -p ttlens-cli    # command line
cargo build --release -p ttlens-gui    # window
```

The programs are `target/release/ttlens` and `target/release/ttlens-gui`.

## Window
`ttlens-gui` shows the same trace as the command line in a window: a live hop table, a latency chart, status cards and a details card for the selected hop (double-click a row for all its addresses and its round-trip history). **Export** saves the table as text, CSV, JSON or HTML to your Downloads folder, named after the host and the time (UTC); **Copy table** puts it on the clipboard. History lists recent traces, and Settings keeps your defaults and the theme (Auto, Light or Dark).

## Usage
```
ttlens <host>                    live view until Ctrl+C (on a terminal)
ttlens <host> --report -c 10     run 10 cycles, then print a table
ttlens <host> --json             run 10 cycles, then print JSON
ttlens <host> --csv -c 30        run 30 cycles, then print CSV
ttlens -n -6 <host>              no reverse DNS, IPv6 only
```

| Option | Meaning |
|---|---|
| `-c, --count N` | probe cycles (report default 10; live default: until Ctrl+C) |
| `-i, --interval S` | seconds between cycles (default 1) |
| `-w, --timeout S` | seconds to wait for each reply (default 2) |
| `-s, --size N` | payload bytes (default 64) |
| `-m, --max-hops N` | highest TTL to probe (default 30) |
| `-n, --no-dns` | do not resolve addresses to names |
| `-4`, `-6` | force IPv4 or IPv6 |
| `--backend auto\|icmp\|raw` | probe method, see below |
| `-r, --report`, `--json`, `--csv` | run the cycles, then print a report in that format |

Piping the output also selects report mode. When a hop answers from several addresses (load balancing), each address is listed.

**Exit codes:** `0` the destination answered, `1` it did not, `2` usage or runtime error.

### Output columns
`Loss%` share of probes without a reply, `Snt` probes sent, `Last`/`Avg`/`Best`/`Wrst` round-trip times in milliseconds, `StDev` sample standard deviation (jitter).

### JSON and CSV
`--json` prints an object with `target`, `address`, `cycles`, `reached` and `hops`. Each hop has `hop`, `addresses` (`ip`, `name`), `loss_percent`, `sent`, `received`, `last_ms`, `avg_ms`, `best_ms`, `worst_ms` and `stddev_ms`; times are `null` when there is no sample. `--csv` has one row per hop with the same columns, and further addresses of a hop in `other_addresses`.

## Update check
The GUI can look for a newer release. It is off by default: turn it on under Settings, or press **Check now** on the About page. The check asks `github.com` for the address of the latest release page, which sends your IP address and the string `ttlens/<version>`, and nothing else. It never downloads or installs anything; if a newer version exists, the About page links to its release page. The CLI makes no network requests apart from the probes and DNS lookups.

## Backends
| Backend | Platforms | Rights | Notes |
|---|---|---|---|
| `icmp` | Windows | none | Uses the Win32 ICMP API. Default on Windows. Whole-millisecond timing. |
| `raw` | Windows, Linux | Linux: root or `CAP_NET_RAW`; Windows: may need Administrator | Builds ICMP packets itself. Default on Linux. |

On Linux, give the binary the capability once instead of running as root: `sudo setcap cap_net_raw+ep ./ttlens`.

## Troubleshooting
- **Every hop shows `???`.** A firewall, VPN or antivirus is probably dropping ICMP. Try another host, or `--backend icmp` on Windows.
- **With `--backend raw` on Windows only the last hop answers.** Windows may not deliver router TTL-exceeded messages to raw sockets. Use the default `icmp` backend there.
- **`permission denied` from the raw backend.** See the rights column above.
- **A hop shows loss but later hops do not.** Many routers rate-limit or ignore ICMP aimed at themselves while forwarding traffic fine; loss only matters if it continues to the destination.

## Project
- [ROADMAP.md](ROADMAP.md) design and milestones
- [CHANGELOG.md](CHANGELOG.md) release notes
- [CONTRIBUTING.md](CONTRIBUTING.md), [CODE_OF_CONDUCT.md](CODE_OF_CONDUCT.md), [SECURITY.md](SECURITY.md)

| Path | Purpose |
|---|---|
| `crates/core` | `ttlens-core`: probing abstraction, statistics, session engine, resolver |
| `crates/cli` | `ttlens-cli`: the `ttlens` binary |
| `crates/gui` | `ttlens-gui`: the `ttlens-gui` window |

## Origins
TTLens is [WinMTR](https://github.com/WinMTR/WinMTR-Official) ported to Rust. WinMTR is the Windows traceroute/ping tool that itself follows Matt's Traceroute (`mtr`). TTLens brings the same idea to Rust and adds IPv6, Linux support, JSON/CSV output and a testable core library. It also has a graphical front end, `ttlens-gui`.

"Ported" here means rewritten from scratch in a clean-room process: the code was written from public documentation and WinMTR's user-facing behaviour, and it contains no WinMTR source code. WinMTR is licensed under GPL v2; TTLens is licensed separately under the MIT License.

## License
[MIT](LICENSE)
