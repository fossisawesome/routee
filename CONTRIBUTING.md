# Contributing to routee

Thanks for helping. routee is licensed under the Apache License 2.0 (see `LICENSE`). By submitting a
contribution you agree it is licensed the same way.

## Before you start

- Open an issue first for anything larger than a small fix, so we can agree on the approach.
- For security problems, follow `SECURITY.md` instead of opening an issue.

## Development

See the **Develop** and **Build** sections of `README.md` for the toolchains. Before sending a change:

- Web UI: `npm run build` (runs the type checks) and `npm test`.
- Desktop: `cargo test` in `src-tauri/`.
- Phone core and relay: `cargo test` in `phone-core/`, `relay-proto/` and `relay/`.
- Android: the Gradle checks in `android/`.

## Pull requests

- Keep a change to one concern, and describe what it changes and why.
- Add or update tests for behaviour you change.
- Don't commit secrets, local paths, or personal data. Use `example` in paths and `192.168.x.x`-style
  placeholders in fixtures.
