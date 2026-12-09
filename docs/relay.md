# The relay

An optional server you host yourself. It lets routee and the Android app reach each other when
they can't connect directly: routee in a VM behind NAT, a phone on mobile data, or no VPN app on
the phone.

Without a relay, the phone connects straight to routee's listener over your LAN or a mesh VPN.
With one, routee and the phone both connect **out** to the relay, so neither needs an open port.

## What it does

```
 routee (PC/VM) ──wss──▶ ┌───────────────┐ ◀──wss── phone app
                         │ reverse proxy │
                         │  :443 (TLS)   │
                         └───────┬───────┘
                                 │ 127.0.0.1
                         ┌───────▼───────┐
                         │ routee-relay  │  joins the two streams
                         └───────────────┘
   └──────── post-quantum TLS end to end (phone-core), unchanged ────────┘
```

- **It joins two byte streams and reads nothing.** routee's link (TLS 1.3 with X25519MLKEM768
  only, pinned keys, a pairing secret) runs inside the streams, end to end between routee and the
  phone. Chats, prompts and approvals are never visible to the relay.
- **What it does see:** which routee a phone connects to (by key fingerprint), IP addresses,
  connection times and traffic volume. The outer TLS is whatever your reverse proxy negotiates,
  which may be classical, so that metadata is not post-quantum protected.
- **WebSocket over HTTPS on 443**, behind your reverse proxy (Nginx Proxy Manager, Caddy,
  Traefik…), which holds the certificate. Port 443 gets through most networks.

### Connections

1. **routee registers.** It keeps one control WebSocket open at `wss://<relay>/v1/host` and proves
   itself with its relay secret. The relay files it under its key fingerprint.
2. **A phone connects** at `wss://<relay>/v1/connect/<routee fingerprint>`. The relay tells routee
   over the control socket, routee opens a data socket at `/v1/accept/<id>`, and the relay joins
   the two.
3. **The phone's always-on link** is one of these connections, kept alive with pings.
4. **Pairing through a relay:** when routee has a relay set, the QR code carries only the relay
   address and the phone never tries a direct address. Direct LAN or VPN mode stays available for
   anyone who doesn't run a relay.

### Invites

There is no public sign-up, so strangers who find the address can't use your bandwidth.

- You create an **invite** on the admin page. It is shown once, works for one routee instance and
  expires (48 hours by default, 30 days at most).
- The user pastes the relay address and the invite into routee's phone tab. routee redeems it
  once, signing a challenge with its identity key so it can only register its own fingerprint.
  The relay returns a 256-bit **relay secret**. routee keeps it in the OS keychain and proves it
  on every connection (HMAC over a challenge). A symmetric secret stays safe against quantum
  attacks.
- **Phones need no invite.** A phone can only reach a registered routee, and routee's own pairing
  decides whether to let it in. Connections are rate-limited per IP address.

### Admin page

- **First run:** the container prints a one-time setup token in its log. Open the admin page,
  enter it, and create the owner account (username, password, authenticator app).
- One owner account. It manages invites and routee instances (name, last seen, phones connected,
  traffic this month), can **revoke** an instance (cutting it off at once), and keeps an audit
  log of every change.
- It has its own hostname and port, so you can limit it to your LAN at the proxy.

## Hosting

`relay/` holds the Rust server, a `Dockerfile` and `docker-compose.yml`. The image is built from
this repository, not pulled.

1. Copy `relay/.env.example` to `relay/.env` and fill it in (below).
2. Create the data folder and give it to the container's user:
   `sudo mkdir -p /mnt/docker-data/routee-relay && sudo chown 65532:65532 /mnt/docker-data/routee-relay`
3. `docker compose -f relay/docker-compose.yml up -d --build`
4. Point two proxy hosts at it: the relay host → `127.0.0.1:47700` with **WebSockets on** and a
   long read timeout (for example `proxy_read_timeout 1h;` in nginx) so idle links aren't cut;
   the admin host → `127.0.0.1:47701`.
5. Read the setup token from the container's log and create the owner account.

| Variable | |
| --- | --- |
| `RELAY_URL` | Required. The public `wss://` address people enter in routee. |
| `ADMIN_URL` | Required. The admin page's public `https://` address, no path. Admin POSTs must come from this origin. |
| `RELAY_SECRET_KEY` | Required. 64 hex characters (`openssl rand -hex 32`). Relay secrets are derived from it and it seals the authenticator secret. Back it up: a new key signs every routee out. |
| `CLIENT_IP_HEADER` | The header your proxy puts the visitor's address in (`x-real-ip` for Nginx Proxy Manager). Believed only from a private address. |
| `MAX_PHONES_PER_INSTANCE` | Phones connected to one routee at once. Default 8. |
| `RELAY_DATA_DIR` | Host folder for the SQLite file (invites, instances, owner account, audit log). Relay secrets are never stored, only derived. |

The ports are published on loopback only (`127.0.0.1:47700` and `127.0.0.1:47701`). Don't change
them to `0.0.0.0`: the relay and the admin page must only be reachable through the HTTPS proxy.
The container runs read-only as a non-root user with all capabilities dropped, a small memory
and process limit, and capped logs.

## Notes

- **Leaving a relay** in routee only forgets the key on the PC. The relay still lists that routee
  until you revoke it on the admin page; nothing can connect with the old key once revoked.
- **If routee's identity is remade** (its key gone from the keychain), the relay's key is
  forgotten too, because the relay knows routee by its old certificate. routee then asks you to
  join again.
- **routee can listen on a LAN or VPN address while it uses a relay.** Phones paired before keep
  using that address; new pairing codes name only the relay.

## Code

- `relay-proto/`: the wire format both sides share.
- `relay/`: the service, a library plus a small binary.
- `phone-core/src/relay.rs`: joining, the control socket and the WebSocket byte stream.
- `src-tauri/src/phone/mod.rs`: routee's host loop.
- `phone-android/src/lib.rs`: the phone's side.

The relay is also a library, so `phone-core/tests/relay.rs` runs the real relay in-process. It
covers joining, pairing, reconnecting, a message each way, a stranger who knows routee's
fingerprint, and a revoked routee. The Docker image and a deployment behind a real proxy are
only exercised in CI and by hand.
