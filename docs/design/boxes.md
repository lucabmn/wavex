# Boxes

A Box is an isolated Linux machine a chat runs in. The person picks a project, starts a chat and
chooses a Box. The agent gets its own kernel, disk and network; to the person it behaves like their
own computer: the same project, Git access, agent logins, terminals, diffs and previews.

Two providers:

| Provider | Id | Where it runs | Who pays |
|---|---|---|---|
| This computer | `local` | a microVM on the person's computer (microsandbox 0.8.5) | nobody |
| Cubicle | `cubicle` | a Box at cubicle.sh | the person, with their own token |

"Box" is the only word the interface uses. "Sandbox" and `sbx-` stay internal names.

## Measured on Windows 11 x64 (2026-12-18)

Run without elevation and without changing Windows features. `msb doctor` reported WHP ready.

| Step | Result |
|---|---|
| `msb create ubuntu:24.04`, image pull included | 5.8 s |
| stop / start, disk kept | 0.4 s / 2.9 s |
| template (apt, Docker, engine), once | 116 s |
| snapshot of the template | 8.6 s |
| new Box from the snapshot | 3.1 s, 4 to 183 MB of disk |
| host ports 135 and 445 from the guest | refused |
| host port 80, 10.0.0.1 and 169.254.169.254 from the guest | 403 from the VM's network layer |
| `wavex-engine` 4.0.2 in the guest | all libraries found; `wavex` also needs `libasound2t64` |
| Docker on the overlay root | fails (`overlay` on `overlay`) |
| Docker with `--mount-owned /var/lib/docker:kind=disk,size=20G` | works, but the disk must be part of the template: it can't be added to a clone |
| adding a published port to a running VM | refused, needs a restart |
| systemd in the guest | none, PID 1 is `init.krun` |

The whole path with a Windows host engine, a real microVM and the mock agent:

| Step | Result |
|---|---|
| template with agents and tools, once | 3 min 20 s; 5 min 44 s while another build ran |
| new chat until the Box runs, template ready, 4,400 skill files carried | 13 to 14 s |
| the same for two Boxes at once | 19 s each |
| answer after the Box runs | 0.2 to 0.8 s |
| message to a stopped Box until the answer | 9.4 s |
| dev server started in a terminal until the preview lists it | 5.5 s |
| request through the preview / WebSocket round trip | 9 ms / 1.7 ms |
| thirty stops and starts, Docker up each time | 30 of 30 |
| host engine killed and started again with a Box running | Box, chat and preview go on |

Not measured: macOS, Linux, a real Cubicle Box, turns of real agents with real logins, runs of many hours.

## Shape

A Box is a device `sbx-<uuid>` whose parent is the computer that made it, for both providers. Chats,
terminals, files, diffs and Git already route by device id, and the edge already admits an `sbx-`
device without an agent (`edge/src/runner-authority.ts`). **No edge change and no edge deploy.**

A Box belongs to one chat or one agent. Side chats and child chats of a Box's chat run in the same Box.

The chat path reuses what a Cloud session does: the `WAVEX_CLOUD_*` session variables, the checkout
in `runner.rs`, and the `CloudHost` seam in `cloud_chat_host` (`crates/engine/src/rpc.rs`). A Box is
not a Cloud machine, though: it must not need the Wavex GitHub App, a Cloud subscription or the vault,
and it must never be labelled Cloud.

### The box link

Ports can't be added to a running VM, and one mechanism should serve both providers. So each Box
publishes exactly one port, the *box link*, on which the guest engine listens.

- `local`: published on `127.0.0.1` at a free host port.
- `cubicle`: a Cubicle preview of that port, reached over `wss://` with `X-Cubicle-Preview-Token`.
- Both ends prove a 32-byte secret made per Box with a challenge and response, in both directions,
  before anything else is read. The secret is written into the guest as a 0600 file, never passed in
  `argv`, command `env` or logs. (Cubicle keeps command history readable by the whole organization.)
- After that it carries `wavex_preview::mux` frames through its `Transport` trait.
- **Only the host opens streams.** The host's connector refuses every stream the guest opens. The guest
  may send one kind of control message: that a named login ran out.

Streams the host opens:

1. `seed`: the project and settings, once.
2. `grants`: short-lived logins, before each run and before they run out.
3. `tcp:<port>`: a connection to the port on the guest's loopback, IPv4 or IPv6. Previews of a Box use this instead of
   WebRTC. Another of the person's devices asks the parent for it, see "From another computer".
4. `health`.

A picture or file on a message for a Box is staged on the host and delivered once the Box is up
(`goes_through_store` in `apps/zgx/src/chat.rs`), the way Cloud machines get theirs.

In a Browser tab beside a Box chat, `localhost:<port>` is the Box's port, started by whatever process.
The tab has the Box's own web profile, and a stopped Box offers Start there. How both work, and what the
profile doesn't hold back, is in `docs/preview-networking.md`.

A preview belongs to a chat by the `WAVEX_ORIGIN` marker of its process, which agents, terminals and
project actions set. Actions are kept on the parent and run in the Box, never on the parent instead. A process started through `RunCommand` has none and is not listed.

### What is carried over

| What | How |
|---|---|
| Project | a Git bundle of the chosen branch with its history, unpushed commits included (reuse `project_git/transfer.rs`) |
| Uncommitted work | modified, deleted and untracked files that aren't ignored; a setting per start, on by default when the chosen branch is the one checked out |
| Local env files | ignored files named `.env`, `.env.*`, `.dev.vars`, at most 1 MiB each; a setting, on by default, named in the interface. To `cubicle` only with the login switch on |
| Git sign-in | `git credential fill` on the host for the hosts of the project's remotes, else `gh auth token`; kept in a 0600 credential store in the guest's home, so worktrees and other clones find it, and sent again on every attach and about every 30 minutes; SSH remotes of those hosts are rewritten to HTTPS there |
| Git identity | the host's `user.name` and `user.email` for that project |
| Agent logins | access tokens only, see below |
| Skills and global instructions | the personal skills (links between skill folders stay links) and the global instruction files of the agents; a file that can't come along is named in a notice and never fails the start |
| Setup | the project's setup action runs as it does for a fresh worktree |

Never carried: ignored directories such as `node_modules`, SSH private keys, signing keys, MCP servers
of the host, the rest of the home directory.

Work comes back as a branch. Pushing and pull requests work from the Box. **Copy to this computer**
brings the Box's branch into the local repository through `PROJECT_GIT`, never touching the working tree.

### Agent logins

The host stays the only one that refreshes. The guest gets an access token with the refresh token left
empty, in the file shapes `credentials.rs` already writes for Cloud machines. The broker gets a second
source beside the vault: the parent, over the box link. A guest never holds a refresh token, and a test
must prove it.

The Claude login goes only to the unmodified Claude Code CLI in the person's own Box. With `local` it
never leaves the computer. With `cubicle` it goes to a machine at a third party, where everyone in the
person's Cubicle organization with write access has root. Logins are therefore carried to Cubicle only
after the person turns that on; the setting says so in one sentence. API keys, the Git sign-in and env
files follow the same switch.

### Life of a Box

`creating` (with a step: `runtime`, `template`, `machine`, `project`, `engine`), `running`, `stopped`,
`failed` with a sentence the person can read.

- The runtime (`msb`, `libkrunfw`) is downloaded on first use from the pinned release, checked against a
  SHA-256 in the source, into `<data>/boxes/runtime/<version>`. `MSB_HOME` points into `<data>/boxes`,
  so a person's own microsandbox is never touched.
- The template holds Claude Code and Codex from their own installers, Node LTS, a compiler, `gh`, ripgrep and
  Docker with Compose. A vendor that is down never stops the template: what is missing is installed at the first run.
- `/run` is on the disk and outlives a stop, so stale Docker and containerd state is removed before dockerd starts.
- The template is built once per image version and engine version. Old ones go when no Box needs them.
- The guest runs as `wavex` (uid 1000, passwordless sudo), project under `/home/wavex/<name>`.
- Defaults: 4 vCPU (at most half the host's), 4 GiB, 40 GiB sparse root disk, 20 GiB Docker disk.
- Writing to a chat whose Box is stopped starts it. It stops after 30 idle minutes: no run, no terminal
  with a child process, no preview connection.
- Deleting the chat deletes the Box, also while it is being made. Archiving stops it. `BoxAction delete`
  removes the Box only and is for a Box whose chat is gone.
- A running Box may carry `error` as a notice, for example when a remote had no Git sign-in.
- An engine restart finds its Boxes again and starts none by itself.
- Not enough memory for another Box: say so and name the idle Boxes that could stop.

Cubicle: Box size `default`, `pauseOnIdleSeconds` 900, base image `debian-cloud` if it runs the engine,
otherwise the engine goes in by its own loader or the first snapshot. Wavex's Boxes carry the label
`wavex: <device id>` and Wavex only ever lists, pauses or deletes Boxes with that label. Errors are
told apart by `code` and `reason`. `Idempotency-Key` on every create. A 429 waits `Retry-After`.

### Cubicle token

`cbk_…` with write scope, entered in Settings, Boxes. Checked with `GET /v1/me` before it is saved,
stored with `runner::write_private_atomic`, returned to no caller, masked in every reply and log. One
per computer. It is never sent to a guest, to the edge or to a preview URL.

## Contract between engine and interface

```text
WatchBoxes / ListBoxes -> {
  local:   { available, reason?, prepared, preparing?: { step, done?, total? }, maxCpus, maxMemoryMb },
  cubicle: { connected, label?, reason? },
  settings: { cpus, memoryMb, idleMinutes, carryEnvFiles, carryLoginsToCubicle },
  boxes: [{ deviceId, provider, chatId?, agentId?, state, step?, error?, createdAt }]
}
Mutate createChat { ..., box: { provider, carryChanges } } -> { ok, deviceId, cwd }
BoxAction { deviceId, action: "start" | "stop" | "retry" | "delete" }
CopyBoxBranch { chatId } -> { branch, commits }
PrepareBoxes {}                        builds runtime and template ahead of time
SetBoxSettings { ...settings }
SetCubicleToken { token } / RemoveCubicleToken {}
```

`createChat` answers as soon as the Box is recorded. Making it goes on in the background, the first
message waits in the queue, and progress arrives through `WatchBoxes`. All of it is the person's: an
agent may not call any of these, except that an agent in a Box may start child chats in the same Box.
A device that can make Boxes advertises `boxes-v1`, so another of the person's devices can ask it to.

## From another computer

The person sits at one computer (the viewer) and uses a Box that another one (the keeper) makes and runs.

- Every Box method takes `targetDeviceId`, the keeper. So does `createChat` with `box`; the project has to be one on
  the keeper. Project, branch, logins, skills and settings are the keeper's.
- The keeper is the Box's `parentDeviceId`, or before its device row is there the computer its chat's project is on
  (`WorkspaceHost::box_keeper`). Models and agents of a Box are asked of it.
- The app watches `WatchBoxes` on each of the person's other computers that advertises `boxes-v1` and is online
  (`apps/zgx/src/boxes.rs`, published as `boxes_elsewhere`). What a computer last said stays while it is offline.
- Ports and previews go through the keeper, as a stream `box:<box id>:tcp:<port>…` over P2P that it passes on over the
  box link (`crates/preview/src/relay.rs`). The guest's network keeps it off private addresses, so a direct connection
  fails more often than not. Only the person's own devices may open one, only to a Box kept there, and only `tcp:`:
  never `seed` or `grants`. A keeper that does this advertises `box-relay-v1`; an older one is said to need an update.
- A stopped Box hears nothing, so whoever sends its chat a message also nudges the keeper, which starts it. The edge
  holds the nudge for a keeper that is off, and the Box starts once that one is back. The same goes for deleting.
- Browser tabs on another computer's Box use a profile that isn't kept: nobody would say here that the Box is gone.

## Tests that count

Doubles cover states and refusals. They don't prove a Box works. Done means, on a real microVM against a
local dev edge: a chat with the mock agent answers from the guest; an unpushed commit, an uncommitted
file and `.env` are there; `git push` to a local HTTPS remote works with the carried credential; a dev
server in the guest opens in the preview panel; stop, start and write again works; the guest reaches no
host port and holds no refresh token; deleting the chat leaves no VM, disk or device row. For a second computer: two
engines of one account with data folders of their own, where the second makes, uses, stops, wakes and deletes a Box on
the first, also while the first is off.
