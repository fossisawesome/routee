# Agent instructions for routee

No other instruction file covers this repo (no CLAUDE.md), so this one applies to any agent working here.

## What routee is

A desktop harness for AI coding, built with Tauri 2, Svelte 5, TypeScript and a Rust backend. It runs
coding turns through the Claude Code CLI, OpenAI's Codex CLI, the opencode CLI, and model APIs in
routee's own agent loop. On top of those it has a router (an AI judge picks the model and effort per
prompt), multi-account failover, an approval bridge, and a phone app that pairs with the desktop app.
Read `README.md` first; it describes the features and the `~/.routee` file layout.

## Rules

- Make a test for every bug-fix you do. The test must fail on the old code and pass on the fix. If a bug can't be reproduced in a unit test, say so in the commit message and explain how it was checked.
- Make a test for every new feature whose logic can be tested without the UI. Keep that logic in pure functions so it can be tested.
- Run the tests for the area you changed before committing. Don't commit with failing tests.
- Commit only tested work. Push and PR creation need the user's OK.
- Don't change the design canvas or the security spec without asking.
- Keep the desktop app and the phone app in parity. Any change to a user-visible feature, setting, default, label, empty state, error text or behaviour on one side, however small, needs the matching change on the other (`src/` and `src-tauri/src/phone/` with `android/`, via `phone-core/` where the protocol is shared). If parity doesn't apply, say why in the commit message.

## Layout

| Path | What |
|---|---|
| `src-tauri/src/` | Rust backend: `engine.rs` (turns, routing, failover), `router.rs` and `ranking.rs` (the judge and model catalog), `claude.rs`, `codex.rs`, `opencode.rs` (the CLI runners), `llm.rs` and `agent_tools.rs` (routee's own agent loop), `store.rs` (sessions), `config.rs` (settings), `guard.rs` and `trust.rs` (approvals and folder trust), `artifacts.rs` (previews), `phone/` (the desktop side of the phone app), `lib.rs` (Tauri commands; each new command must be added to `generate_handler!` there) |
| `src/` | Svelte 5 frontend. `api.ts` has the typed wrappers around the Rust commands and the event types. `chat.svelte.ts` holds the chat view state. `views/` and `components/` hold the screens. `*.test.ts` sit beside the file they test. |
| `phone-core/` | Shared phone protocol code (framing, pairing, approvals), used by the desktop and the phone bindings. |
| `phone-android/` | Rust side of the Android app, exposed to Kotlin through uniffi. |
| `android/` | The Android app in Kotlin. Pure logic is under `app/src/main/java/routee/phone/logic/`, with unit tests under `app/src/test/`. |
| `relay/`, `relay-proto/` | The optional self-hosted relay the phone uses when it can't reach the desktop directly. See `docs/relay.md`. |
| `docs/` | Documentation, screenshots and the judge audit. |

## Commands

- Run the desktop app: `npm install`, then `npm run tauri dev`.
- Rust tests (desktop): `cd src-tauri && cargo test --lib`
- Rust tests (phone core and Android bindings): `cd phone-core && cargo test` and `cd phone-android && cargo test`
- Frontend types: `npm run typecheck`
- Frontend unit tests: `npm test`
- Android unit tests: `cd android && ./gradlew test` (on Windows: `gradlew.bat test`)
- Android debug APK: `cd android && ./gradlew assembleDebug`

Before committing, run the commands for each area you touched. The CI workflow in
`.github/workflows/ci.yml` runs the full set.

## Working notes

- Testing the real app: `ROUTEE_HOME` points routee at another data folder (default `~/.routee`), so tests and dev runs don't touch the user's chats or settings. It does not cover window state. Don't run the app against the user's real data folder while their own copy is open.
- Builds for release come from CI, not from a local machine. Pushing a tag builds every platform; see the Build section of `README.md`.
- Phone app changes need checks on both sides: the desktop side (`src-tauri/src/phone/`) and the Kotlin side (`android/`). Protocol changes belong in `phone-core/` and `relay-proto/`, with tests in both.
- The artifact previews are served from loopback to a sandboxed frame. Don't move them to a custom URI scheme or the asset protocol: Tauri would count them as the app itself.
- Commands from an untrusted folder must not run. Anything that runs project code (the opencode CLI, Codex, project hooks) needs the folder trust check. Check `trust.rs` and `guard.rs` before adding a path that runs code.
- Judge runs stay in an empty folder with no tools. Keep it that way when changing the judge.
- Svelte: use runes (`$state`, `$derived`, `$props`). Keep the Rust and TypeScript types in step: a new `Entry` variant in `store.rs` needs matching handling in `api.ts`, the transcript views and the phone conversion in `phone/remote.rs`.
- Settings are in `config.toml`. A new setting needs a default in `config.rs` and, if the user should change it, a control in `src/views/` or `src/components/settings/`.
