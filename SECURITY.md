# Security Policy

## Supported versions
hoptrace is pre-1.0. Only the latest commit on `main` and the latest release receive security fixes.

## Reporting a vulnerability
Please do not open a public issue for security problems.

Report privately through GitHub: go to the repository's **Security** tab and choose **Report a vulnerability** (private vulnerability reporting). If that option is unavailable, open a public issue that says only that you need a private contact, without any details, and a maintainer will reach out.

Include, where you can:
- the affected version or commit and your operating system
- steps to reproduce, or a proof of concept
- the impact you expect (for example crash, privilege issue, malformed-packet handling)

## What to expect
- Acknowledgement within 7 days.
- An assessment and a plan within 30 days.
- Credit in the release notes if you want it.

## Scope
In scope: memory-safety or logic bugs in packet parsing and building, privilege handling for raw sockets, `unsafe` code in the platform backends, and the release artifacts.
Out of scope: results that depend on a firewall or network device dropping or rewriting ICMP, and denial of service by sending a large number of probes you chose to send yourself.

## Handling
Fixes are developed privately, released, and then disclosed in a GitHub security advisory.
