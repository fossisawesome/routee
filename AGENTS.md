# Agent instructions for routee

No other instruction file covers this repo (no CLAUDE.md), so this one applies to any agent working here.

## Rules

- Make a test for every bug-fix you do. The test must fail on the old code and pass on the fix. If a bug can't be reproduced in a unit test, say so in the commit message and explain how it was checked.
- Make a test for every new feature whose logic can be tested without the UI. Keep that logic in pure functions so it can be tested.
- Run the tests for the area you changed before committing. Don't commit with failing tests.

## Test commands

- Rust (desktop and phone core): `cd src-tauri && cargo test --lib`
- Frontend types: `npm run typecheck`
- Frontend unit tests: `npm test`
- Android (phone app): `cd android && ./gradlew test` (on Windows: `gradlew.bat test`)

## Notes

- Commit only tested work. Push and PR creation need the user's OK.
- Don't change the design canvas or the security spec without asking.
