# hoptrace: design and roadmap

Clean-room Rust tool in the spirit of mtr: traceroute + ping in one live per-hop view. MIT licensed.
v1 scope: core library + CLI. GUI is out of scope until v1 ships. Windows first, then Linux; macOS opportunistic.

## Clean-room rules
- Specify behaviour from public docs (mtr man page, Win32 `IcmpSendEcho2` docs, RFC 792 / 4443), never from the WinMTR C++ source.
- Caveat: the draft author (an AI assistant) skimmed parts of that source while surveying the project. For a strict clean-room, implementation should be written from this spec by someone who has not read that code. See `CLAUDE.md` for the working rules.

## Workspace layout
```
hoptrace/
  crates/
    core/   hoptrace-core (lib): probing, stats, resolver, session engine
    cli/    hoptrace-cli (bin `hoptrace`): args, live table, report output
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
`hoptrace <host> [-c count] [-i interval] [-s size] [-m max-hops] [-n no-dns] [-4|-6] [--backend icmp|raw]`
- Modes: live table, `--report` (run N cycles, print), `--json`, `--csv`.
- Exit codes: 0 destination reached, 1 not reached, 2 usage / permission error.

## Roadmap

Status: **M0 done** (workspace, `Prober` trait, `HopStats`, `MockProber`, CI green on Windows + Linux, docs). **M1 in progress**: `IcmpApiProber` (IPv4) is implemented and verified against loopback; still to do: `Session` engine, `--report` CLI, forward DNS, exit codes, Ctrl+C handling.

Implementation notes: `IcmpApiProber` calls the blocking `IcmpSendEcho` inside `tokio::task::spawn_blocking`, one handle per probe (stateless, safe to run concurrently), rather than the async `IcmpSendEcho2`. RTT has millisecond resolution because the API reports whole milliseconds. Revisit `IcmpSendEcho2` if thread usage becomes a problem.

### M0: Foundations
**Goal:** a repo that builds, tests and lints on Windows and Linux from the first commit, with the testable core in place.
**Deliverables:** Cargo workspace, `HopStats`, `Prober` trait and result types, `MockProber`, CI (GitHub Actions: Windows + Ubuntu; fmt, clippy `-D warnings`, test), `rust-toolchain.toml` or documented MSRV, README stub, MIT LICENSE.
**Done when:** CI is green on both OSes; `HopStats` and `MockProber` have unit tests (loss, min/max, avg, stddev, empty case).
**Risks:** async-fn-in-trait is not object-safe; if dyn dispatch is needed, use generics or an enum of backends.

### M1: Windows ICMP backend + report CLI
**Goal:** first real, usable trace on Windows IPv4: `hoptrace example.com --report -c 10`.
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
**Deliverables:** static CRT single `hoptrace.exe` (x64, x86 if cheap), release workflow with checksums, README with usage/troubleshooting, man-style `--help`, CHANGELOG, `cargo publish` dry run, issue templates, version 1.0.0 tag.
**Done when:** a clean machine can download the exe and trace without installs; CI release artifacts reproducible; docs match behaviour.
**Risks:** AV false positives on unsigned binaries; x86 FFI differences.

### Later (post v1)
GUI (egui), saved history/options, HTML export, per-hop details view, TCP/UDP probe modes, macOS support, ASN/geo enrichment.

## Risks (cross-cutting)
- Win32 ICMP API can drop some TTL-expired replies (false loss); raw backend is the mitigation.
- Raw sockets on Windows need admin; keep the ICMP API as the Windows default and document clearly.
- Firewalls/AV block ICMP; after N timeouts at hop 1, print a clear diagnostic.
- No upstream tests to port: this spec plus mock-driven tests are the safety net.

## Open questions
- ~~License~~: MIT (decided).
- ~~Name~~: hoptrace (decided).
- Minimum Windows version for the ICMP API behaviour we rely on.
- What happens to `main` (still the original C++): replace with `rust-rewrite` or keep as is.
- Live view library: ratatui vs plain ANSI redraw.
