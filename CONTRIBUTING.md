# Contributing to hoptrace

Thanks for helping. This project is small and early, so a short discussion before a large change saves everyone time.

## Clean-room rule
hoptrace is MIT licensed and must stay free of GPL code. **Do not copy, port or paraphrase code from the original WinMTR (GPL v2), `mtr`, or any other GPL/AGPL project.** Work from public documentation (the `mtr` man page, Win32 `IcmpSendEcho2` docs, RFC 792 and RFC 4443) and your own design. If you have studied such code closely, say so in the pull request so a maintainer can decide how to handle it.

## Getting started
1. Install a stable Rust toolchain. On Windows, install the Visual Studio Build Tools (C++ workload).
2. Fork and clone the repository, then create a branch from `main`.
3. Read [ROADMAP.md](ROADMAP.md) to see what is planned and what is out of scope for now.

## Before you open a pull request
Run these and make sure they pass:

```
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

CI runs the same checks on Windows and Linux.

## Guidelines
- Keep changes small and focused. One topic per pull request.
- Add a test for new behaviour. Statistics and session logic are tested with a mock prober, not real ICMP. Tests that need the network must be `#[ignore]`d and documented.
- No `unwrap()` or `expect()` in library code outside tests. Use typed errors.
- `unsafe` is allowed only in the platform backends, with a `// SAFETY:` comment and a safe wrapper.
- Put platform-specific code behind `#[cfg(windows)]` or `#[cfg(unix)]`. The workspace must build on both.
- Justify any new dependency in the pull request description.
- Public items need doc comments. Comments in code explain why, not what.

## Commit messages
Use short, imperative subjects ("Add HopStats jitter"). Explain the reason in the body when it is not obvious.

## Reporting bugs and requesting features
Use the issue templates. For security issues, follow [SECURITY.md](SECURITY.md) instead of opening an issue.

## Code of Conduct
By taking part you agree to follow the [Code of Conduct](CODE_OF_CONDUCT.md).

## License
By contributing, you agree that your contributions are licensed under the [MIT License](LICENSE).
