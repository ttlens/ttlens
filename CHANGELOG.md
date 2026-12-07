# Changelog

All notable changes to this project are documented here. The format follows
[Keep a Changelog](https://keepachangelog.com/en/1.1.0/) and the project uses
[Semantic Versioning](https://semver.org/).

## [Unreleased]

### Added
- `hoptrace-core`: `Prober` trait, `HopStats` (loss, last/best/worst/average, standard deviation),
  `Session` engine (per-hop probe cycles, stops probing past the destination, cancellation, ECMP
  address tracking), cached reverse-DNS `Resolver`, and `MockProber` for tests.
- Windows backend on the Win32 ICMP API for IPv4 and IPv6; needs no administrator rights.
- Raw-socket backend (ICMP and ICMPv6) for Windows and Linux, with unit-tested packet building and
  parsing.
- `hoptrace` CLI: live view on a terminal, `--report`, `--json`, `--csv`, `--backend`,
  `-4`/`-6`, `-n`, `-c`, `-i`, `-w`, `-s`, `-m`, and exit codes 0 (reached), 1 (not reached),
  2 (error).
- Application icon and version information embedded in `hoptrace.exe`.
- Static C runtime on Windows, so `hoptrace.exe` needs no Visual C++ redistributable; 32-bit and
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
