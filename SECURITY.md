# Security policy

routee runs coding agents on your machine and pairs phones with it, so security reports matter.

## Reporting a vulnerability

Please don't open a public issue for a security problem. Report it privately through GitHub's
"Report a vulnerability" button on this repository's Security tab (a private security advisory).
Include what you ran, what you expected, and what happened. If the issue is in the relay, say so.

We aim to acknowledge a report within 7 days and to fix confirmed issues before publishing details.

## Supported versions

Only the latest release receives security fixes.

## Scope

In scope: the desktop app (`src-tauri/`, `src/`), the phone app (`android/`, `phone-core/`,
`phone-android/`), the relay (`relay/`, `relay-proto/`), and the pairing and encryption they use.
Out of scope: vulnerabilities in third-party tools routee drives (Claude Code, opencode, Codex),
which should be reported to their own projects.
