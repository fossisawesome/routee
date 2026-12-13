# routee

A clean, minimal desktop harness for AI coding. Built with Tauri 2, Svelte 5, TypeScript and a Rust backend.

routee runs coding turns three ways, and one chat can move between all of them:

- **Claude subscriptions** run through the **Claude Code CLI**, signed in by you. routee never touches
  subscription tokens.
- **ChatGPT plans** run through OpenAI's **Codex CLI** (`codex app-server`), signed in through
  Codex's own ChatGPT sign-in, in the same way.
- **Model APIs** (Zen, Anthropic, OpenAI, OpenRouter, a local Ollama or LM Studio, or any
  OpenAI-compatible endpoint) run in **routee's own agent loop**, with its own tools and approvals.

On top of these it adds a router, multi-account failover, an approval bridge and a model catalog.

![routee chat](docs/screenshots/1-session-agent-loop.jpg)

## What it does

- **Router.** An AI judge (any paid model: Claude, Codex, Zen or another API one; Haiku or GPT Luna by default, by your first sign-in) scores each prompt on six axes. From
  those scores it picks a **capability level** (light, mid, strong, frontier) and an **effort**
  (low … max), and the two are chosen independently. The judge's instructions live in
  `~/.routee/router/judge.md` (an unedited copy of an older default is upgraded automatically). While the
  chosen judge can't run, Claude's Haiku, then Codex stands in. routee uses no free models. If the
  judge is off, slow or returns bad JSON, the prompt gets strong level and medium effort; prompts under
  40 characters aren't judged and get mid level and medium effort.
  - The judge is told to be frugal, and routee holds it to its own scores: xhigh and max need deep
    work (depth 0.75 and 0.9), and frontier needs broad work (breadth 0.55). A pick the scores don't
    back comes down a step, and the route line says "eased from …". `/xhigh`, `/max`, `/frontier` and
    the effort picker are never eased.
  - The judge sees the last 12 messages of the chat, with each prompt tagged with the model and
    effort that answered it, and leans towards keeping the chat on the model it already uses: a
    switch makes the new model re-read the whole conversation.
- **Model catalog.** Claude, Codex, Zen and API models compete on equal terms. Any enabled model
  that reaches the needed level can take a prompt, the lowest level that suffices first. A mode preset
  (Balanced, Save limits: effort capped at high, Best quality: never below strong) and floor rules
  per folder or per chat (Models, and the composer row) narrow the pick. Zen's paid models join
  switched off. Every API turn is costed from per-million-token prices (Zen's come from its list; type
  other providers' prices into the catalog) and counts against the spend caps.
- **Levels rank themselves.**
  - Claude's tiers are fixed whatever the version: Opus is frontier, Sonnet strong, Haiku mid. The same
    goes for API ids such as `anthropic/claude-sonnet-6-1`.
  - OpenAI models use published coding scores across Codex and API providers. The model catalog
    shows the benchmark and score on each ranked entry. An OpenAI model without a cataloged score
    uses the light fallback and is marked unbenchmarked. `codex/default` is a frontier routing
    alias used before Codex provides concrete model IDs.
  - Zen's models change often. Every 24 hours (or on "rank now"), routee reads Zen's
    public model list, adds new paid chat models (switched off until you turn them on), and turns off ones
    that have left it. If the judge model itself disappears, the judge goes back to automatic.
  - The judge model ranks the other automatic entries. It sees each model's published details (release
    date, context size, reasoning, description) and how the model has done in routee: turns finished,
    failed and refused.
  - If the judge can't run, new models keep a cautious estimate from the same details, labelled
    "estimate". Earlier rankings are kept.
  - Pick a level yourself to pin it, and ranking leaves it alone. "pinned ↺" hands it back.
- **Overrides.** Put tokens before a prompt:
  - a model alias: `/opus`, `/kimi`
  - a level: `/light` … `/frontier`
  - an effort: `/low` … `/max`
  - `/go` to skip the clarify step
- **routee's own agent loop.** Models on an API provider run in routee itself, not inside another CLI:
  - Tools named like Claude Code's: Read, Write, Edit, Bash, Grep, Glob, LS and TodoWrite, plus the
    design tools. On Windows, Bash runs Git Bash when it is installed, otherwise
    PowerShell.
  - The same modes and approval prompt as Claude turns. Plan mode refuses edits. Auto mode still asks
    before commands that look destructive, and before edits outside the project.
  - Both wire formats: OpenAI-compatible chat completions and Anthropic Messages (with extended
    thinking, which is replayed across tool calls, and prompt caching).
  - Auto-compact, skills (listed in the system prompt and read when they fit), project instructions
    from `AGENTS.md`, `CLAUDE.md` or `.routee/instructions.md`, and the token saver.
  - A chat can switch runners mid-conversation. Whichever model comes next is told what the
    others did since its last turn.
  - Add providers under accounts › model APIs, then add models to the catalog as
    `<provider>/<model>`, e.g. `anthropic/claude-opus-5-5` or `openrouter/qwen/qwen3-coder`.
    A key typed there is saved in `config.toml`; an environment variable such as
    `ANTHROPIC_API_KEY` keeps it out of the file.
  - Zen models (`zen/…`) use Zen's API (`https://opencode.ai/zen/v1`) in this loop once a Zen key is
    set: in the provider list, or in `OPENCODE_API_KEY`.
- **Codex.** routee drives OpenAI's Codex CLI through `codex app-server`, so Codex asks routee
  before commands and edits, and its commands, file changes, plan and replies show in the chat.
  - Several ChatGPT accounts, each with its own `CODEX_HOME` (the first uses your normal `~/.codex`;
    added ones get a folder under `~/.routee/codex`). "sign in" opens ChatGPT's sign-in page in your
    browser; Codex stores the result in that folder. routee never reads Codex's credentials.
  - Modes: manual runs read-only and asks before edits or anything that must write. Accept-edits
    asks before commands that aren't known to be safe and takes edits inside the project. Auto
    works sandboxed in the project and asks to go outside it. Plan changes nothing. routee never
    gives Codex full access.
  - When an account hits its limit, routee reads the exact reset time from Codex's usage windows,
    parks the account, and moves to the next one with a summary of the chat (a thread can't
    move between accounts' folders).
  - Older CLIs without app-server run through `codex exec`, which can't ask for approval: there
    manual and plan run read-only.
  - Codex's models are listed one by one, like Claude's: routee asks Codex for its model list
    (`model/list`) at start and on each ranking and adds them as `codex/<model>`. The same
    benchmark tiers apply to the CLI's preferred model. `codex/default` (let Codex choose) is
    turned off once the list arrives, and is used when Codex can't list its models.
- **Claude Code models.** At startup and on each ranking, routee asks Claude Code for the model
  picker list using the first enabled Claude account. If discovery fails, the catalog keeps its
  last entries, including the starting aliases on a fresh install.
- **Claude and Codex subagents.** In a trusted main chat, ask Claude Code to delegate to Codex,
  or Codex app-server to delegate to Claude Code. Both use the configured CLI accounts and accept
  an optional enabled model ID from the catalog. The parent supplies the task and relevant context.
  The subagent runs outside the project and returns an answer for the parent to review and apply.
  The result appears in the chat on desktop and phone.
- **Effort per model.** The effort picker uses the levels reported by Claude Code, Codex and
  Zen where available. A `/high` or picker choice a model doesn't offer moves down to
  the nearest level it does.
- **Attachments.** Attach files with "+ attach" or by dropping them on the window. Text files (up to
  256 KB) go into the prompt; images (png, jpg, gif, webp, up to 10 MB) go to Claude and to Codex
  through app-server (not the older `codex exec`). Other models get a note that they were left out.
- **Queue and stop.** A prompt sent while a turn runs waits in a queue and runs next. Esc stops the
  turn (also while the judge is still deciding) and puts queued prompts back in the prompt box; a
  failed turn or a clarifying question does the same. Esc on an approval denies it and stops.
- **Questions from the agent.** When a model needs a decision it calls `ask_user_question` (one to four
  multiple-choice questions; the user can always type their own answer). routee shows a popup on the
  desktop and a sheet on the phone, in every mode including auto, and the agent gets
  `{"answers": {question: "label, label or typed text"}}`, `{"dismissed": true}`, `{"timed_out": true}`
  (after 10 minutes; `[questions] timeout_secs` or Settings › Advanced) or, with no window open and no
  phone paired, `{"unavailable": true, "reason": "no user connected"}`. routee's own loop has the tool;
  Claude Code's built-in `AskUserQuestion` goes to the same popup (through the approval prompt in
  manual and accept-edits, swapped for routee's MCP tool in plan and auto); Codex gets it from routee's
  MCP server.
- **Layout.** The sidebar lists chats under the project folder they work in; the `+` beside a project
  starts another there. The folder button under the prompt offers recent folders, the system dialog or
  a new empty one in `~/routee-scratch`. Everything set once is in Settings (Ctrl+,).
- **Windows.** Opening routee again (or Ctrl+Shift+N, or `/window`) opens another window of the same
  running app, so every window shows the same chats, turns and approvals live. routee draws its own
  title bar, which stays usable while one of its dialogs is open, and the first window comes back at
  the size and place it was left.
- **Changes.** The "Changes" button in a chat lists the files in its folder that differ from the
  remote (unpushed commits, uncommitted edits, new files) and the changed lines in each. It only
  reads, never contacts the remote, and runs no git in a folder you haven't trusted.
- **Side chat.** "Side chat", `/btw` or `/btw <question>` asks something beside the chat, even
  while a turn runs. It is told what the chat has said, can read the project, changes nothing, and
  is gone when you clear it or restart routee.
- **Artifacts.** Long HTML or SVG in a reply, and `.html`, `.svg` or `.md` files the agent writes,
  get a card that opens them beside the chat: preview or code, copy, save. Scripts run in a walled
  frame with no network and no access to routee, so a page must be self-contained. In a folder you
  haven't trusted, only the code is shown.
- **Right-click.** routee's own menu: cut, copy, paste and select all in text boxes, copy on selected
  text, rename and delete on a chat. The clipboard is read only when you choose Paste.
- **Status and commands.** Icons beside chat names show running, waiting for approval, a question,
  a failed turn, or new output since you last looked. Typing `/` lists routee's commands and the ones
  Claude Code offered on its last run.
- **Thinking.** Thinking is always recorded and shown in its own small box that folds once done; the
  switch in Settings only changes whether you see it, so turning it on mid-chat shows
  what was already thought.
- **Clarify.** When the judge rates a prompt as too vague, routee shows its questions before running.
  You can answer them in the prompt or run the prompt as it is.
- **Multiple Claude accounts.** Each account has its own `CLAUDE_CONFIG_DIR`, and you sign in with
  `/login` in a terminal that routee opens. routee never reads credentials. When a usage limit hits,
  routee:
  1. marks that account limited, reading the reset time from the message where it can;
  2. moves the Claude transcript into the next account's folder and resumes it with `--resume`;
  3. tells the model to carry on.

  If the transcript can't be resumed, routee starts a fresh session seeded with its own record of the
  conversation and the open tasks. When every account is limited, routee can continue on other
  models.
- **Waiting for a reset.** When every account is limited and no other model can take the turn (or
  "continue on other models" is off), the turn stays open until the soonest reset, then carries on
  from where it stopped. Esc stops waiting. The wait lasts only while routee is open, and a reset
  time the limit message didn't state is marked as an estimate.
- **Modes.** Manual, accept edits, plan and auto. Shift+Tab cycles them.
  - Manual and accept-edits use `--permission-prompt-tool`, backed by routee's own MCP server, so
    approval prompts appear in the app (allow, always allow, deny).
  - Auto uses Claude Code's classifier mode. It never uses bypassPermissions.
- **Zen.** Zen's models are an API provider like any other: a Zen key is all they need.
- **Auto-compact.** routee runs Claude Code's `/compact` before a turn once the context passes a
  threshold (140k tokens by default).
- **Skills.** Skills from `~/.routee/skills` and `~/.claude/skills` are passed to every account as a
  plugin. Skills marked "on start" are activated on each chat's first turn.
- **MCPs.** Paste a command, URL, JSON block or `claude mcp add` line; routee works out the rest and can
  test the server. You can also import the servers from `~/.claude.json`.
- **Token saver (experimental).** Strips filler from prompts (code is never touched) and asks models for
  terse replies.
- **Safety fallback.** If a model's safety filter declines a turn, routee retries on the next model that
  fits, which can be a Zen model if you allow it.
- **Design canvas.** A pannable, zoomable board of HTML artboards that you and the agents work on
  together:
  - Pin comments on an artboard (press `c`, then click). Agents read them, fix the design and
    resolve them with a reply.
  - Ask an agent from the canvas. The request is routed like any prompt.
  - Shared design tokens (`tokens.css`) are inlined into every artboard, so a change there
    restyles them all.
  - Drag a label to move an artboard; drag its corner to resize. `f` fits the view.
  - It's all plain files in `<project>/.routee/design/` (`canvas.json`, `tokens.css`,
    `boards/<id>.html`). Claude edits them with routee's `mcp__routee__design_*` tools, which
    are approved automatically because they only touch that folder. Other models edit the files
    directly. The canvas reloads whenever they change.
  - Previews run in a sandboxed frame with scripts off.
- **Phone app (off by default).** Pair an Android phone in Settings, under Phone, and control routee from
  it: read and start chats, send prompts, photos and files, rewind a chat, see a folder's changes,
  and approve or deny a pending action with one tap while the phone is unlocked. routee notifies
  the phone when a chat finishes, fails, asks a question or needs approval. It works over your LAN,
  a mesh VPN such as Tailscale, or a relay you host yourself (for 5G, or a PC in a VM), always on an
  end-to-end post-quantum TLS link. The app is in `android/`.
- **Themes.** Five palettes, each in a dark and a light version: wisteria (the default), caput-mortuum, baker-miller, eigengrau and yinmn. Ember, glacier, moss, paper and mono are built in too. The app icon takes the palette's colours. Custom themes
  go in `~/.routee/themes/<name>.toml` and reload when you save the file. Keys: `bg`, `panel`,
  `surface`, `border`, `fg`, `dim`, `accent`, `accent2`, `ok`, `warn`, `err`, `font`, `mono`,
  `display`; any you leave out come from a default. A paired phone follows the desktop's theme; an
  unpaired one uses nothing.

## Post-quantum TLS

routee's own HTTPS requests (model APIs, Zen, the judge, remote MCP servers) use rustls
with the aws-lc-rs provider. They offer the hybrid **X25519MLKEM768** key exchange first, so traffic
recorded today can't be decrypted later by a quantum computer, as long as the server supports it.
Servers that don't support it fall back to classical X25519.

What this does not cover:

- The Claude Code and Codex CLIs make their own connections with their own TLS stacks.
- Server certificates and code signing still use classical signatures. That only matters at
  handshake time, not for recorded traffic.
- Local `http://` endpoints (Ollama, LM Studio) have no TLS at all.
- A server that only speaks TLS 1.2 gets no post-quantum protection.

To check which hosts negotiate the hybrid group:

```powershell
cd src-tauri; cargo test probe_provider_hosts -- --ignored --nocapture
```

## Requirements

- [Claude Code](https://code.claude.com) CLI (`claude`) on PATH, or its path set under accounts › tools
- [Codex CLI](https://github.com/openai/codex) (`npm install -g @openai/codex`) for a ChatGPT plan's Codex (optional)
- API keys for any model APIs you want to use (optional)
- To build: Rust (stable), Node 20+, and on Windows the
  MSVC build tools and WebView2
- To build the phone app: JDK 17, the Android SDK and NDK 27, `cargo-ndk` and the Rust target
  `aarch64-linux-android`. CI builds it too (`.github/workflows/ci.yml`).

## Develop

```powershell
npm install
npm run tauri dev
```

```powershell
cd src-tauri; cargo test
```

## Build

```powershell
npm run tauri build
```

The installer is written to `src-tauri/target/release/bundle/nsis/`.

The phone app (Android 9 or later, 64-bit ARM):

```powershell
cd android; ./gradlew assembleDebug
```

The APK is written to `android/app/build/outputs/apk/debug/`.

Releases come from CI (`.github/workflows/release.yml`). Pushing a tag such as `v0.1.0` builds
the desktop app for Windows (installer), Linux (`.deb` and AppImage) and macOS (Apple silicon
`.dmg`), and the signed APK, then publishes them with their SHA-256 sums as one GitHub Release,
only once every build has passed. Running the workflow by hand is a dry run that publishes
nothing. The macOS app is signed ad hoc, not notarised: open it the first time with right-click >
Open.

The APK needs four repository secrets: `ROUTEE_KEYSTORE_BASE64` (the keystore file, base64),
`ROUTEE_KEYSTORE_PASSWORD`, `ROUTEE_KEY_ALIAS` and `ROUTEE_KEY_PASSWORD`. Keep a backup of the
keystore: phones only install an update signed with the same key.

The relay for the phone app (optional, [docs/relay.md](docs/relay.md)) is a small Docker container
built from this repository. On the server, copy `relay/.env.example` to `relay/.env` and fill it
in, then:

```bash
sudo mkdir -p /mnt/docker-data/routee-relay && sudo chown 65532:65532 /mnt/docker-data/routee-relay
docker compose -f compose.relay.yaml up -d --build
```

Point two reverse-proxy hosts at it (relay → `127.0.0.1:47700` with WebSockets on, admin page →
`127.0.0.1:47701`). The first visit to the admin page asks for the setup token from
`docker compose -f compose.relay.yaml logs relay`. `ADMIN_URL` must be exactly the admin page's
address as the browser shows it, such as `https://relay-admin.example.com` with no path. If it
isn't, the admin page refuses every form and shows both addresses. Fix `relay/.env`, then
recreate the container with `docker compose -f compose.relay.yaml up -d`. A plain restart keeps
the old environment.

## Files

Everything routee stores is in `~/.routee`:

| Path | What |
|---|---|
| `config.toml` | all settings, including the model catalog |
| `state.json` | per-account usage and limits |
| `sessions/` | routee's own transcript of each chat |
| `accounts/<id>/` | extra Claude config folders |
| `codex/<id>/` | extra Codex accounts' `CODEX_HOME` folders |
| `router/judge.md`, `router/examples.jsonl` | judge prompt and learned examples |
| `skills/`, `themes/` | your skills and themes |
| `phone/` | paired phones (their secrets are in the OS keychain) |

Each project's design canvas is kept with the project, in `<project>/.routee/design/`.

## Using several subscriptions

Rotating between several Claude subscriptions to get past usage limits is something you need to square
with Anthropic's terms for your plan. routee only automates switching between accounts you have
signed in to yourself. The same goes for several ChatGPT plans with Codex and OpenAI's terms.

## License

routee is licensed under the [Apache License 2.0](LICENSE). See [CONTRIBUTING.md](CONTRIBUTING.md) for
contributions and [SECURITY.md](SECURITY.md) to report a vulnerability.
