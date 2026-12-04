# routee relay: calls through your own server

Status: **agreed and built on 2026-12-03.** The user asked for it and agreed the plan on 2026-12-03.
It changes two decisions in [phone.md](phone.md): "no routee-run server" and "nothing exposed
publicly". It adds a server that you host yourself and that faces the internet. What was built
differs from the plan below in the ways listed under "As built".

## Why

The phone has to reach routee's listener directly, over the LAN or a mesh VPN. That breaks when:

- routee runs in a VM behind NAT, like a libvirt guest at 192.0.2.50;
- the phone is on 5G;
- someone wants to use calls without installing a VPN app on the phone.

With a relay, both routee and the phone **connect out** to a server you run. Neither needs an open
port, and it works the same at home, on 5G and on other people's networks. Other routee users can
use your relay with an invite from you.

## How it works

```
 routee (PC/VM) ──wss──▶ ┌─────────────┐ ◀──wss── phone app
                         │ NPM Plus    │
                         │  :443 (TLS) │
                         └──────┬──────┘
                                │ 127.0.0.1
                         ┌──────▼──────┐
                         │ routee-relay│  splices the two streams
                         └─────────────┘
   └──────── post-quantum TLS end to end (phone-core), unchanged ────────┘
```

- **One small container**, built from this repository's git checkout, the way other stacks are
  built (`build:` with `pull_policy: build`, deployed as a Portainer or Arcane git stack).
- **WebSocket over HTTPS on 443**, behind your Nginx Proxy Manager Plus. NPM Plus terminates TLS
  with a Let's Encrypt certificate. Port 443 gets through hotel and mobile networks.
- **The relay can't read calls.** It joins two byte streams and nothing else. The existing link,
  TLS 1.3 with X25519MLKEM768 only, pinned keys and the pairing secret bound to the session, runs
  inside, end to end between routee and the phone. `phone-core`'s `accept` and `connect` already
  work over any byte stream, so the link itself doesn't change.
- **What the relay does see:** which routee instance a phone connects to (by key fingerprint), IP
  addresses, connection times and traffic volume. The outer TLS is whatever NPM Plus negotiates,
  which may be classical, so that metadata isn't post-quantum protected. Call content and approvals
  always are.

### Connections

1. **routee registers.** routee keeps one control WebSocket open to `wss://<relay>/v1/host`. It
   proves itself with its relay secret (below). The relay files it under its key fingerprint.
2. **A phone connects.** It opens `wss://<relay>/v1/connect/<routee fingerprint>`. The relay tells
   routee over the control socket. routee opens a data socket, `wss://<relay>/v1/accept/<id>`, and
   the relay joins the two.
3. **The phone's always-on link** (for ringing) is one of these connections, kept open with the
   pings it already sends every 20 s.
4. **Always through the relay** (the user's choice): when routee has a relay set, the QR code
   carries only the relay address, and the phone never tries a direct address. Direct LAN or VPN
   mode stays available for people who don't run a relay.

### Invites (as in another project)

There is no public sign-up, so strangers who find the address can't use your bandwidth.

- You create an **invite** on the relay's admin page. It's shown once, works for one routee
  instance and expires: 48 hours by default, 30 days at most.
- The other user pastes the relay address and the invite into routee's phone tab. routee redeems
  it once. To redeem, it signs a challenge with its identity key, so it can only register its own
  fingerprint. The relay gives back a 256-bit **relay secret**, which routee keeps in the OS
  keychain and proves on every connection after that (HMAC over a challenge). A symmetric secret
  keeps this safe against quantum attacks.
- **Phones need no invite.** A phone can only reach a registered routee, and routee's own pairing
  decides whether to let it in. Connection attempts are rate-limited per IP address.
- The admin page lists each routee instance with its name, when it was last seen, how many phones
  are connected and the traffic this month. You can **revoke** one there, which cuts it off at once.

### Admin page

Modelled on another project, but much smaller:

- **First run:** the container prints a one-time setup token in its log. You open the admin page,
  enter it, and create the owner account (username, password, authenticator app).
- **One owner account** in the first version: invites, instances, revoking, and an audit log of
  every change.
- It has its own hostname, behind its own NPM proxy host. You can limit that host to your LAN with
  an NPM access list.
- It uses routee's look: monospace font, box-drawn panels.

## Hosting (same pattern as `bot` and `rcon`)

- `relay/` in this repository holds the Rust server, a `Dockerfile` and `docker-compose.yml`. A
  root `compose.relay.yaml` includes it, for Arcane's GitOps sync and Dockge.
- **Ports published on loopback only:** `127.0.0.1:47700` for the relay (WebSockets) and
  `127.0.0.1:47701` for the admin page. Never `0.0.0.0`.
- **Hardening as in other stacks:** `read_only`, `cap_drop: [ALL]`, `no-new-privileges`, a
  noexec tmpfs, `pids_limit`, `mem_limit`, a non-root user, and capped json-file logs.
- **Data:** a SQLite file on `/mnt/docker-data/routee-relay` holds invites, instances, the owner
  account and the audit log. The relay secrets are stored only as hashes.
- **Environment** (`.env` or the stack's variables): `RELAY_URL` (public `wss://` address),
  `ADMIN_URL`, `RELAY_SECRET_KEY` (`openssl rand -hex 32`, encrypts the authenticator secret), and
  `CLIENT_IP_HEADER=x-real-ip` for NPM.
- **NPM Plus:**
  - relay host → `127.0.0.1:47700`, SSL with Force SSL, **Websockets Support on**, and
    `proxy_read_timeout 1h;` in Advanced so idle links aren't cut;
  - admin host → `127.0.0.1:47701`, SSL, optionally a LAN-only access list.
- **Updates** later, through the stack's redeploy webhook as in another project, if wanted.

## Changes in routee and the app

- **phone-core:** a WebSocket byte stream to run the existing link over. The relay registration
  and redeem messages.
- **routee (desktop):**
  - phone tab: "connect through a relay" with the address and invite, a status line, and leave;
  - keychain entry for the relay secret;
  - the control socket, reconnecting with backoff;
  - pairing offers carry the relay address and no listener is needed.
- **Android app:**
  - the pairing offer may name a relay;
  - the link service connects through it;
  - the pairing and home screens show "via relay <host>".
- **CI:** build the relay image and run its tests.

## As built

- **Code:**
  - `relay-proto/`: the wire format both sides share;
  - `relay/`: the service, a library plus a small binary;
  - `phone-core/src/relay.rs`: joining, the control socket and the WebSocket byte stream;
  - `src-tauri/src/phone/mod.rs`: routee's host loop;
  - `phone-android/src/lib.rs`: the phone's side.
- **Written in Rust**, as proposed.
- **The relay is also a library.** This lets phone-core's test (`phone-core/tests/relay.rs`) run
  the real relay in the same process. That test covers joining, pairing, reconnecting and a
  message each way, plus a stranger who knows routee's fingerprint and a revoked routee.
- **Leaving a relay** only forgets the key on the PC. The relay still lists that routee until
  its owner revokes it on the admin page; nothing can connect with the old key once revoked.
- **When routee's identity is remade** (its key gone from the keychain), the relay's key is
  forgotten too, because the relay knows routee by its old certificate. The phone tab then says
  to join again.
- **routee can still listen on a LAN or VPN address while it uses a relay.** Phones paired
  before keep using that address. New pairing codes name only the relay.
- **Not tried yet:**
  - the Docker image, because there's no Docker on this PC (CI builds it);
  - a deployment behind NPM Plus;
  - a call on a real phone through the relay.

## Open points

- Whether invited users get a page of their own on the relay to see their usage. Not in the first
  version.
- Bandwidth limits per instance. Not in the first version, but the traffic is counted.
