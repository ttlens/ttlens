# ttlens: design and roadmap

Clean-room Rust tool in the spirit of mtr: traceroute + ping in one live per-hop view. MIT licensed.
v1 scope: core library + CLI. The GUI (`crates/gui`, egui) is in progress alongside it and tracked in the GUI milestone. Windows first, then Linux; macOS opportunistic.

## Clean-room rules
- Specify behaviour from public docs (mtr man page, Win32 `IcmpSendEcho2` docs, RFC 792 / 4443), never from the WinMTR C++ source.
- Caveat: the draft author (an AI assistant) skimmed parts of that source while surveying the project. For a strict clean-room, implementation should be written from this spec by someone who has not read that code. See `CLAUDE.md` for the working rules.

## Workspace layout
```
ttlens/
  crates/
    core/   ttlens-core (lib): probing, stats, resolver, session engine
    cli/    ttlens-cli (bin `ttlens`): args, live table, report output
    gui/    ttlens-gui (bin `ttlens-gui`): egui window, shares the core
```

## Core design
- `trait Prober`: `probe(target, ttl, payload_len, timeout) -> ProbeResult` (async).
  `ProbeResult { Reply{from, rtt, kind: TtlExpired|EchoReply}, Unreachable{from, code}, Timeout, Error }`.
- Backends, both from the start:
  - `IcmpApiProber` (Windows): `IcmpSendEcho2` / `Icmp6SendEcho2` via the `windows` crate. No admin needed.
  - `RawSocketProber` (Windows + Linux): `socket2` raw ICMP/ICMPv6, own packet build/parse, replies matched by id + seq. Needs admin / `CAP_NET_RAW`.
  - `MockProber`: scripted replies, loss and jitter, for tests.
- `Session`: one tokio task per active hop on a shared tick; stops probing past the first hop that reports the destination; emits events over a channel.
- `HopStats`: sent, received, loss %, last, best, worst, avg, stddev (Welford). Per-hop address set (ECMP shows several addresses).
- `Resolver`: async reverse DNS with cache (`hickory-resolver`), toggleable.
- IPv4 and IPv6 from the start.

## CLI (v1)
`ttlens <host> [-c count] [-i interval] [-s size] [-m max-hops] [-n no-dns] [-4|-6] [--backend icmp|raw]`
- Modes: live table, `--report` (run N cycles, print), `--json`, `--csv`.
- Exit codes: 0 destination reached, 1 not reached, 2 usage / permission error.

## Roadmap

Status: **M0 to M3 are implemented; M4 is prepared except for the release itself** (version bump, tag, publish are the owner's call).

| Milestone | State | Notes |
|---|---|---|
| M0 Foundations | done | CI green on Windows + Linux. |
| M1 Windows ICMP + report CLI | done | Verified on loopback and a real multi-hop path. |
| M2 Live view, DNS, IPv6, JSON/CSV | done | Live view verified on a real console; IPv6 verified on loopback only. |
| M3 Raw sockets + Linux | done, with a caveat | Packet code is unit-tested. The Linux binary compiles and lints but was **never run** on Linux. On Windows the raw backend does not receive router TTL-exceeded messages (see below). |
| M4 Polish and 1.0 | prepared | Static CRT and x86 build verified, release workflow written but **never run**, CHANGELOG and README done, `cargo publish --dry-run` passes for `ttlens-core`. Not done: version bump, tag, publish. |

Implementation notes:
- `IcmpApiProber` calls the blocking `IcmpSendEcho` (IPv4) and `Icmp6SendEcho2` (IPv6, synchronous when no event is given) inside `tokio::task::spawn_blocking`, one handle per probe (stateless, safe to run concurrently), rather than the async variants. RTT has millisecond resolution because the API reports whole milliseconds.
- The live view uses plain ANSI redraw in the alternate screen (no ratatui dependency); it is restored on exit or panic. The release profile therefore keeps `panic = "unwind"`.
- Reverse DNS uses the `dns-lookup` crate on the blocking pool with a per-lookup timeout and a cache; it never delays probing.
- JSON field names are a stable interface and documented in the README.
- Every CI and release job fetches its commit with a manual SHA-256 `git fetch` because `actions/checkout` cannot handle this repository (see `CLAUDE.md`).

### Raw backend on Windows: observed limitation
On the development machine (Windows 11, not elevated, Windows Firewall enabled) a raw ICMP socket opened and received echo replies, including from the destination, but never received TTL-exceeded messages from routers, so every intermediate hop showed 100% loss while the `icmp` backend showed them correctly. The cause is not established (firewall policy or stack behaviour); it was not tested elevated or with firewall rules changed. Until understood, `auto` picks `icmp` on Windows and `raw` only on other platforms.

### M0: Foundations
**Goal:** a repo that builds, tests and lints on Windows and Linux from the first commit, with the testable core in place.
**Deliverables:** Cargo workspace, `HopStats`, `Prober` trait and result types, `MockProber`, CI (GitHub Actions: Windows + Ubuntu; fmt, clippy `-D warnings`, test), `rust-toolchain.toml` or documented MSRV, README stub, MIT LICENSE.
**Done when:** CI is green on both OSes; `HopStats` and `MockProber` have unit tests (loss, min/max, avg, stddev, empty case).
**Risks:** async-fn-in-trait is not object-safe; if dyn dispatch is needed, use generics or an enum of backends.

### M1: Windows ICMP backend + report CLI
**Goal:** first real, usable trace on Windows IPv4: `ttlens example.com --report -c 10`.
**Deliverables:** `IcmpApiProber` (`IcmpSendEcho2`, no admin), `Session` engine (per-hop tasks, stop past destination, cancellation), plain-text `--report` output, argument parsing, exit codes, host resolution (forward DNS).
**Done when:** a 10-cycle report against a known host shows correct hop count, loss and RTT stats; session tests pass against `MockProber` incl. destination-reached and all-timeout cases; Ctrl+C exits cleanly.
**Risks:** Win32 API may drop some TTL-expired replies (false loss); `unsafe` FFI must be wrapped behind a safe API with `// SAFETY:` notes.

### M2: Live view, DNS, IPv6, machine output
**Goal:** feature parity with a typical mtr session.
**Deliverables:** live table (ratatui or redraw), async reverse DNS with cache and `-n`, IPv6 (`Icmp6SendEcho2`, `-4/-6`), `--json` and `--csv` output with a documented stable schema, per-hop multi-address display (ECMP), jitter column.
**Done when:** live view updates smoothly without flicker, resizes cleanly and restores the terminal on exit/panic; JSON schema covered by snapshot tests; IPv6 trace works on a dual-stack host.
**Risks:** terminal handling on Windows consoles; reverse DNS stalls must never block probing.

### M3: Raw-socket backend + Linux
**Goal:** accurate TTL-expired handling and Linux support.
**Deliverables:** `RawSocketProber` for ICMP/ICMPv6 on Linux and Windows, reply matching by id + seq, backend auto-selection (`--backend auto|icmp|raw`) with clear fallback and permission errors, Linux CI job running tests, docs on `CAP_NET_RAW` / admin.
**Done when:** the same trace gives consistent results from both backends on Windows; Linux builds, tests and traces (with capability); a missing privilege gives an actionable message and exit code 2, not a panic.
**Risks:** raw ICMP on Windows needs admin and is often blocked by firewalls/AV; packet parsing needs fuzz-ish tests against malformed replies.

### M4: Polish and v1.0
**Goal:** a shippable, documented release.
**Deliverables:** static CRT single `ttlens.exe` (x64, x86 if cheap), release workflow with checksums, README with usage/troubleshooting, man-style `--help`, CHANGELOG, `cargo publish` dry run, issue templates, version 1.0.0 tag.
**Done when:** a clean machine can download the exe and trace without installs; CI release artifacts reproducible; docs match behaviour.
**Risks:** AV false positives on unsigned binaries; x86 FFI differences.

### Later (post v1)
GUI features beyond the scaffold (history, charts, themes; see the GUI milestone), saved history/options, HTML export, per-hop details view, TCP/UDP probe modes, macOS support, ASN/geo enrichment.

## Risks (cross-cutting)
- Win32 ICMP API can drop some TTL-expired replies (false loss); raw backend is the mitigation.
- Raw sockets on Windows need admin; keep the ICMP API as the Windows default and document clearly.
- Firewalls/AV block ICMP; after N timeouts at hop 1, print a clear diagnostic.
- No upstream tests to port: this spec plus mock-driven tests are the safety net.

## Open questions
- ~~License~~: MIT (decided).
- ~~Name~~: ttlens (decided).
- Minimum Windows version for the ICMP API behaviour we rely on (only Windows 11 was tested).
- Why the Windows raw backend misses TTL-exceeded messages, and whether elevation or a firewall rule fixes it.
- ~~Live view library~~: plain ANSI redraw (decided; revisit if resizing or width handling needs more).
- ~~Name clash on crates.io~~: the project was named hoptrace, whose crates.io name was taken. It was renamed to ttlens, and `ttlens`, `ttlens-core`, `ttlens-cli` and `ttlens-gui` were unclaimed when checked.
- Linux: run the binary against a live network (raw sockets need `CAP_NET_RAW`) before calling Linux supported.
- Release: run the release workflow once on a throwaway tag in a fork or after bumping to `0.2.0-rc.1`, since it has never been executed.
- Release steps still manual: bump the version in `Cargo.toml`, move the CHANGELOG `Unreleased` section under the version and date, tag `vX.Y.Z`, review and publish the draft release, then `cargo publish -p ttlens-core` followed by `-p ttlens-cli`.
