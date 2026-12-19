# Project previews

Run an HTTP development server in a project and open a Browser tab in that
session. The empty tab lists its running services. **Open** navigates to
`http://<device>.<project>.localhost:7331`; additional services receive persistent
names such as `<device>.<project>-api.localhost:7331`.

The daemon owns this listener, discovery and peer connections. Closing a browser
tab does not stop discovery or change an address. Account teardown cancels the
proxy, discovery, signaling, and existing peer streams before the next profile
starts. A busy proxy port produces an inline error instead of changing the URL.

## Discovery and identities

On Linux, the scanner joins the current user's `/proc` process cwd, ancestry,
creation time and socket descriptors to listening TCP sockets. On macOS it uses
`lsof` and `ps` for equivalent metadata. Only loopback-reachable listeners whose
cwd belongs to a known local project are probed. The deepest matching project
wins. Commands with explicit authentication arguments (`login`, `auth`,
`authenticate`, `signin`, `sign-in`, `sso`, `oauth`, or `oauth2`, before `--`)
are excluded before any connection, even when started by a Wavex terminal or
agent. Their listeners may be one-shot browser callbacks: for example,
`infisical login` fails with EOF if it receives a discovery HEAD without the
browser's JSON body. This command check does not identify custom callback
servers without an authentication argument.

Unrelated listeners and non-HTTP services are excluded. Discovery runs every
two seconds; bounded HEAD probes accept valid HTTP status responses (including
authentication and application errors). Confirmed HTTP listeners are not
probed again during that socket's lifetime; non-HTTP results use a capped
exponential backoff.

Wavex terminal/task/agent descendants are marked as Wavex-owned. Framework
commands identify Vite, Next.js, Astro, Miniflare and Node servers; otherwise the
list uses a generic HTTP label. Before a local backend connection, the daemon
rechecks the listener's process identity and cwd to reject stale port reuse.

The profile's `previews.json` stores project and service IDs and hostname labels
separately from observed PIDs and ports. Command identities omit common port
options. Device-name collisions get persisted suffixes. The first service keeps
the project hostname; additional services get descriptive suffixes. Two
indistinguishable instances of the same command in the same cwd get separate
slots; their individual identities cannot be inferred across simultaneous
restarts without additional application-provided identity.

`WatchPreviews` resolves the session's current cwd on each catalog or workspace
change. On the viewing device it selects either the local services or the
advertised services for the session's owning device. Changing the active
checkout therefore changes the list without copying paths or entering ports.

## HTTP and stream transport

On macOS 14 and later, WebKit receives a per-domain HTTP CONNECT configuration
for preview hostnames, avoiding older macOS DNS behavior without system changes.
The CONNECT endpoint admits only known preview names at the proxy port, and its
tunnels share bounded limits and account cancellation. Other website traffic
retains normal routing.

The loopback proxy validates the Host against its catalog, then opens an opaque
service ID through a transport-independent multiplexer. Locally, framed streams
travel over a socket pair. Remotely, the identical frames travel over one ordered,
reliable WebRTC DataChannel. Remote metadata never authorizes an arbitrary TCP
address: the hosting device resolves only its own live service IDs.

Frames have a one-byte kind, a big-endian 32-bit stream ID, and a bounded payload.
Kinds are OPEN, DATA, END, CANCEL, WS_OPEN, WS_DATA, WS_CLOSE, READY and CREDIT.
Socket transport prefixes frames with a big-endian 32-bit length; DataChannel
messages already provide framing. Peers allocate opposite stream-ID parity.
DATA payloads are at most 8 KiB. Each stream has a 64 KiB receive window; connection
queues and the SCTP send buffer are bounded. Up to 64 streams share a connection.
END half-closes; CANCEL tears down both directions. Graceful shutdown drains the
last buffered bytes, whereas dropping an unfinished request cancels promptly.

Hyper streams request and response bodies. The proxy removes hop-by-hop headers,
preserves Host and Origin together (including Next.js Server Actions), sets
X-Forwarded-Host, and rewrites absolute localhost redirects. Set-Cookie and other
end-to-end headers remain intact. WebSocket upgrades retain their byte stream,
subprotocol and close handshake, allowing Vite HMR through the same URL.

## Ports of another device

A Browser tab also opens any port of another of the person's devices under its
plain address. In a tab beside a chat that runs on another device, `localhost`,
`127.0.0.1`, `0.0.0.0` and `[::1]` mean that device; the menu in the address
field picks another one, or this computer. Nothing has to be discovered or
advertised, so this also works for servers on Windows and ones started outside
Wavex.

The desktop holds `WatchDevicePort { deviceId, port }` for as long as a tab uses
the port. The engine connects to the device once, to tell a port nothing listens
on from a device out of reach, then listens on `127.0.0.1` and `[::1]` and carries
each connection as one mux stream, `port:<port>` over P2P or `tcp:<port>` over a
Box's link. A Box of another computer is reached through that computer:
`box:<box id>:tcp:<port>` over P2P to it, passed on over its link to the Box
(`relay.rs`); previews and sign-in callbacks take the same way. The bytes are not interpreted: WebSockets, HMR and TLS pass as they
are. It listens at the same port number, so the page's origin, cookies and
absolute URLs stay what the server expects. Only where something on this computer
has the number does it take another; the address bar still shows the original, and
a page's absolute URLs to its own port are followed when they are navigations but
not when they are requests.

A page opened this way that navigates to another `localhost` port, or that asked
one for something, gets that port too (a Vite front end and its API, say), after
which the page reloads once.

`WatchDevicePort` answers only the window on the same computer. The device with
the port accepts `port:` streams from the person's own devices, never from a Box
or a Cloud machine, and connects to its loopback only. A device says it can with
the `device-ports-v1` capability; without it the tab asks for an update there.

While a port is open, any program on this computer can reach it at `localhost`,
as it could a server running here.

### A Box's pages are kept apart

Cookies know hosts and not ports, so every page at `localhost` in one browser
profile shares them, whichever device answers. The person's own devices do share
one. A Box doesn't: a Browser tab on a Box uses a web profile of its own,
`wavex-box-<device id>`, for everything it shows, ordinary websites and pages
opened from it included. Its sign-ins, storage, history and site icons are that
Box's alone.

The tab's profile is chosen before its page is made, and a tab moved to another
device gets a new page (`screens/panel/ports.luau`, `browser.luau`). The host
holds pages to it (`src/box_web.rs`): it knows which Box each page is of and
refuses any navigation, redirect or frame of another page to

- a port of this computer that a Box's port is open at (`device_ports.rs`
  `claims`), or has been within the last moment;
- a preview named `box-<id>.<project>.localhost`. The computer that shows a
  Box's previews gives them this name, and gives it to nothing else, whatever the
  devices call themselves.

Typed in the address field, such a preview moves the tab to its Box. Refused to a
page, it is offered in a tab of its own.

Only a Box this computer keeps has a profile that outlasts its tabs, because only
then will this computer hear that it was deleted. `box-web.json` in the data
folder lists those profiles by workspace, and is written before one is first
used. When the engine's list no longer has the Box, its pages close and its
profile's folder, icons and history are deleted; what is still locked goes when
the app next starts. The folder's name is made from a valid sandbox id only. A Box
of another computer, and every Box on macOS, where Wavex has no way to delete a
named profile, gets an ephemeral profile per tab instead.

What a tab itself opens is judged before anything is sent. What a page of the
shared profile does on its own is not fully held back: one that fetches from a
`localhost` port a Box is open at reaches it, and on Windows a navigation refused
to it never shows, but WebView2 has already sent the request. Either carries the
shared profile's cookies for `localhost`, and can set some there. No page of a Box
is ever in that profile to do so.

## Presence and P2P

The Worker authenticates the existing access token, verifies the organization
claim, and derives a PreviewRoom name from the verified organization and user.
Clients cannot select another user's room. The coordinator stamps device sender
identity and accepts only bounded service catalogs and pairing SDP. Gathered ICE
candidates are included in SDP, along with the DTLS fingerprint. Binary frames
and arbitrary proxy protocol messages are rejected.

Presence has a heartbeat lease, hibernation-safe catalog storage and periodic
credential refresh. Disconnects clear advertised routes and peer connections.
Only the lexicographically lower device creates offers, avoiding simultaneous
offer collisions. DataChannels are opened lazily when a preview is requested.
DTLS authenticates the fingerprint exchanged through the authenticated signaling
connection. Application requests, response bodies and WebSocket messages never
pass through the Durable Object.

The initial transport uses host candidates and public STUN, without a TURN
service or a cloud byte-relay fallback. Networks that prohibit direct ICE
connectivity return a bounded connection error. Deploy the Worker with its v4
PreviewRoom migration to enable cross-device coordination; local previews work
independently of edge availability. macOS and Linux currently provide discovery.

## Validation

`cargo test --locked -p wavex-preview` covers real process/cwd isolation, non-HTTP
exclusion, live disappearance, persistent aliases, port changes, concurrent
streams, slow readers, cancellation, large bodies, streaming HTTP headers and
redirects, WebSocket traffic, and a real WebRTC pair in both directions.

`npm --prefix edge test` includes real workerd tests for room isolation,
organization authorization, stamped signaling, disconnect cleanup and binary
traffic rejection. CI runs networking tests on Linux and macOS.

Build `cargo build -p wavex-ui --example preview-fixture --features browser-fixture`.
Run the fixture with an output directory, an available display and `VITE_BINARY`
pointing to an installed `vite/bin/vite.js`. It starts real Vite/API processes in
an isolated project, discovers them through daemon RPC and waits for a native
click on Vite's Open button. It then verifies HMR, disappearance and a port-change
restart while capturing the native UI. Screenshots/videos belong in PR user
attachments, not the repository.

The opt-in `coordinator` integration test connects two authenticated clients to a
local Worker, advertises a service, pairs over SDP/ICE, then transfers a 4 MiB
HTTP response through the remote hostname. Run it with
`WAVEX_PREVIEW_TEST_EDGE=http://127.0.0.1:27641 cargo test -p wavex-preview --test coordinator -- --ignored`.
