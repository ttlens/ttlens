# hoptrace

[![CI](https://github.com/udienz/hoptrace/actions/workflows/ci.yml/badge.svg)](https://github.com/udienz/hoptrace/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](LICENSE)

Traceroute and ping in one live view: per-hop loss, latency and jitter, in the spirit of `mtr`. Written in Rust.

> **Status: pre-alpha.** The workspace, the `Prober` abstraction and per-hop statistics exist. Probing and the CLI output are not implemented yet. See the [roadmap](ROADMAP.md).

## Goals
- A single static executable on Windows, with Linux next.
- IPv4 and IPv6.
- Two probe backends: the Win32 ICMP API (no admin rights) and raw sockets (accurate TTL-expired handling).
- A testable core library with the CLI as a thin layer on top.
- Machine-readable output (`--json`, `--csv`) next to the live table.

## Planned usage
```
hoptrace example.com                 # live view
hoptrace example.com --report -c 10  # run 10 cycles and print a report
hoptrace -n -6 example.com           # no DNS, IPv6
```
Options and exit codes are described in [ROADMAP.md](ROADMAP.md). The CLI will change until v1.0.

## Building
Requires a stable Rust toolchain (MSRV 1.85). On Windows you also need the Visual Studio Build Tools with the C++ workload.

```
cargo build --workspace
cargo test --workspace
cargo run -p hoptrace-cli -- example.com
```

## Project layout
| Path | Purpose |
|---|---|
| `crates/core` | `hoptrace-core`: probing abstraction, statistics, session engine |
| `crates/cli` | `hoptrace-cli`: the `hoptrace` binary |
| `ROADMAP.md` | design and milestones |

## Contributing
Issues and pull requests are welcome. Read [CONTRIBUTING.md](CONTRIBUTING.md) first, and note the clean-room rule there. Please follow the [Code of Conduct](CODE_OF_CONDUCT.md). Report security problems as described in [SECURITY.md](SECURITY.md).

## Origins
hoptrace is an independent, clean-room implementation. It was inspired by Matt's Traceroute (`mtr`) and WinMTR but shares no code with them.

## License
[MIT](LICENSE)
