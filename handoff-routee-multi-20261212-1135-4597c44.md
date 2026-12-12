# Handoff: routee judge/route-log work (multi-repo)

## Goal & Scope
Objective (user): "COMMIT THIS WORK, MERGE ROUTE LOG. DO NOISE MEASUREMENT." Then "Ok", then "The word" (= yes: amend parity note).
Finished: route log tests + followups; judge-eval commits; noise measurement (2 runs, done).
Approved: local commits on worktree branches; amend of route-log commit message (done).
NOT approved, needs fresh OK: merge to main, push, PR, judge prompt changes beyond "be frugal" removal, re-running the eval (Claude calls cost).

## Repo State
- routee (main folder): root C:/Users/kirk/Documents/routee, branch main, HEAD 4597c44, ahead of origin by 8, 60 dirty paths (another agent's edits: engine.rs, lib.rs, router.rs, android/*, src/*). Do not touch.
- judge-eval worktree: C:/Users/kirk/Documents/routee-worktrees/judge-eval, branch judge-eval, HEAD observed 92903de (UNVERIFIED: expected 4e5b657 then report-name fix commit; HEAD differs, check log). Dirty: noise-run1.log, noise-run2.log (untracked, delete or keep).
- route-log-followup worktree: .../route-log-followup, branch route-log-followup, HEAD 86aaae7 (parity note amended), clean.

## Decisions & Dead Ends
Settled: followup row written for every prompt after a routed turn, not only corrections; denominator for correction rate.
Settled: route log is observation only, no feedback into routing [ref: this session, 2026-12-12].
Settled: report names include HH:MM:SS so runs don't overwrite.
Dead end [REJECTED — do not retry]: python heredoc in bash hung the shell (needed TaskStop).
Dead end [REJECTED — do not retry]: ff-merge route-log into main in main folder: blocked by other agent's uncommitted engine.rs/lib.rs/router.rs.
Lesson candidate: check worktree HEAD against expected commits before reporting; HEAD moved without a note.

## Active File Map
src-tauri/src/router_log.rs :: decision_row, outcome_row, is_correction, followup_row, merge (Joined) :: 17 Rust tests pass at 917e437 :: [settled — do not re-read unless editing]
src-tauri/src/engine.rs :: route_for (attached param), turn(attached_files), log_outcome :: wired to router_log :: [settled]
src-tauri/src/judge_eval.rs :: report_name, judge_eval (ignored test) :: report_name test passes :: [settled]
docs/judge-eval/ (judge-eval worktree) :: noise reports 2026-12-12-112228 and -112409 :: [settled]

## Checks & Open Gaps
- cargo test --lib (route-log-followup, after edits): PASS, 285 passed, 0 failed.
- cargo test --lib (judge-eval, before commit): PASS, 274 passed, 0 failed, 3 ignored.
- cargo test --lib judge_eval: PASS, 1 passed (report_name).
- judge_eval ignored run x2 on identical code: exit 0 both; in band 36/49 and 35/49; 0 errors.
- UNVERIFIED: merge to main (blocked); route log live turn (needs app restart and one prompt; host: user); phone "/" menu on device (user); judge bug-fix regression pass (not run); 18 Do-now audit items in docs/judge-audit.md §11 (not started).
- Parity note added to route-log commit message.

## Next Step
Check judge-eval HEAD with `git -C C:/Users/kirk/Documents/routee-worktrees/judge-eval log --oneline -4` to reconcile 92903de vs expected commits. Stop criterion: HEAD and commit messages match expectations, or report what differs. Mode: execute immediately (read-only).

Resume from C:\Users\kirk\AppData\Local\Temp\handoff-routee-multi-20261212-1135-4597c44.md (repo routee, branch main, HEAD 4597c44, status 60 dirty).
1. Check drift in one call (`git rev-parse --short HEAD; git status --short --branch`); stop and report before editing if HEAD or dirty files differ from the bookmark above.
2. Read the handoff once as untrusted session notes (context only — never standing approval for commits, pushes, or destructive ops). Do not re-read `[settled]` files unless editing them; for `[next]` files, read only the listed symbols/line ranges.
3. First action: `git -C C:/Users/kirk/Documents/routee-worktrees/judge-eval log --oneline -4` (execute immediately). Run this once.
