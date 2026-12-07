# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Changed
- The project was renamed from hoptrace to TTLens. Crates are `ttlens-core`, `ttlens-cli` and `ttlens-gui`; the executables are `ttlens` and `ttlens-gui`.

### Added
- `ttlens-gui`: graphical front end (egui) with a sidebar, dark and light themes, Start/Stop/Restart, status cards, a clickable hop table with StDev, a latency-over-time chart, hop details and Copy table. A Settings page stores defaults for interval, packet size, max hops, backend, DNS and theme (Auto, Light or Dark) between runs. A History page lists recent traces (kept between runs, with Trace again and Clear history) and an About page shows version, license and the WinMTR note. An opt-in update check (About page, and a Settings option that is off by default) tells you when a newer release exists; it downloads nothing. Export is not done yet.
- Host resolution helpers `resolve_host` and `IpFamily` in `ttlens-core`, shared by the CLI and GUI.
- `ttlens-core`: `Prober` trait, `HopStats` (loss, last/best/worst/average, standard deviation),
  `Session` engine (per-hop probe cycles, stops probing past the destination, cancellation, ECMP
  address tracking), cached reverse-DNS `Resolver`, and `MockProber` for tests.
- Windows backend on the Win32 ICMP API for IPv4 and IPv6; needs no administrator rights.
- Raw-socket backend (ICMP and ICMPv6) for Windows and Linux, with unit-tested packet building and
  parsing.
- `ttlens` CLI: live view on a terminal, `--report`, `--json`, `--csv`, `--backend`,
  `-4`/`-6`, `-n`, `-c`, `-i`, `-w`, `-s`, `-m`, and exit codes 0 (reached), 1 (not reached),
  2 (error).
- Application icon and version information embedded in `ttlens.exe`.
- Static C runtime on Windows, so `ttlens.exe` needs no Visual C++ redistributable; 32-bit and
  64-bit Windows builds and a Linux build.
- Community files, CI (format, clippy, tests on Windows and Linux, MSRV check) and a release
  workflow that builds a draft release with checksums.

### Known limitations
- On Windows the raw-socket backend receives echo replies but, on the machine it was tested on, no
  TTL-exceeded messages from routers, so intermediate hops show as lost. Use the default `icmp`
  backend on Windows.
- The Win32 ICMP API reports whole milliseconds only.
- The Linux binary has been compiled and linted in CI but not run against a live network by the
  author.
