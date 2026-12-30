# Moving a personal chat between computers

Both computers advertise `chat-move-v1`. The chat's current host handles
the public calls. From another device, pass that host as `targetDeviceId`
and keep `toDeviceId` for the destination. A relay-stamped account and
device identify each participant. Agents, team members, runners and
plugin previews cannot initiate a move.

## Device picker

1. Ask `PlanChatMove` with `chatId`, `toDeviceId` and optionally a destination
   repository root in `folder`. Planning reads Git, the directory of known
   projects and cached agent information. It does not fetch, stop a turn,
   allocate a checkout or reserve the chat. For a proposed clone, the
   estimate uses locally known origin refs. Review `changes.skipped` and
   the warnings. Any blocker prevents a move. A finished child remains
   linked on its original computer. A running or waiting child blocks
   the move.
2. Watch `WatchChatMove` on the **original** host with `chatId`. Start
   `MoveChat` with the same plan inputs. The default takes local edits.
   Pass `takeChanges: false` to take only the committed branch. Require
   explicit confirmation before setting `confirmTurnStop: true`. A turn
   that started after preview also requires confirmation.
3. `CancelChatMove` with `chatId` can win until the source records its
   decision. After that, keep watching. A disconnected peer may need to
   come back before the move reaches `done`.

The picker can keep using `blockers`. For a conflict, read `reasons`
on the plan. Failures carry the same array on the progress record and
in its JSON-encoded `detail` string. Each item has a `code` and an
optional project-relative `path`. Codes are `detachedHead`, `gitOperation`,
`unmerged`, `submodule`, `noCommonCommit`, `tooLarge`, `unsupportedFile`,
`sourceChanged`, `noSpace`, `cloneFailed` and `other`.

Desktop actions are `move.plan`, `move.start`, `move.watch` and
`move.cancel`. Use snake_case arguments, including `confirm_turn_stop`.
Watch updates populate `move.current`. Pass empty arguments to
`move.watch` to detach. The initiating desktop includes its composer
draft. A receiving desktop only accepts it into an empty composer.

## Recovery invariant

The registry replicates asynchronously. It cannot provide an atomic
compare-and-swap between computers. Each engine loads its local move
journal before dispatch. Neither registry delivery nor a timeout
authorizes a prepared receiver to run.

* The sender excludes queue and command drains and turn admission. A
  confirmed live turn is stopped before capturing history and edits.
* The receiver allocates a private bare clone and negotiates actual common
  commits. It builds a linked worktree, verifies the transfer checksum,
  applies the index and work images separately and re-reads both. The
  sender rechecks the digest, document version and registry row.
* The source journal's transition from `Outgoing` to `Committed` is the
  decision. Before it, a sender restart aborts the move. After it, the
  source is fenced and retries publication and delivery until acknowledged.
  It cannot take the chat back on a timeout. During a partition execution
  can pause until the decision arrives. Keep both journals intact.
* Only the receiver records the system message `move:<destination>:<id>`.
  It saves the transcript before enabling dispatch. Repeated delivery
  checks the same message ID and durable receipt. A move without a
  portable provider session uses the existing history replay path.
* Abort removes only the private unpublished staging directory. A
  successful move retains its backing repository and linked worktree.
  A later return move leaves that working copy intact too.

If the journal cannot be opened, the engine warns and refuses moves for
that run. It sets a corrupt SQLite file aside under a unique name. A
record with an unknown phase stays in the database and disables moves
only for the affected chat. Without a readable decision that chat can
run only when the registry explicitly identifies the local computer.

## Limits

The wire package is bounded to 96 MiB and uses the attachment transport's
45,000-byte chunks. Individual files over 16 MiB stop the move. Commits,
tracked edits and staged content travel without credential filtering.
Only ignored files and untracked files matching specific credential
names or key patterns stay behind. The same key checks apply to queued
attachments. A message with an omitted attachment stays held on the
destination. The transcript travels intact.

The first version requires a named Git branch, a common commit within
the bounded negotiation window, and a reproducible checkout. Unsupported
index flags, submodules, unresolved merges, unsafe paths and tree
mismatches stop the move. The source and existing destination checkout
are never reset, stashed, cleaned or pushed.

Moves and rewinds acquire the chat’s background lock before the command drain lock and the command drain lock before the queue drain lock.
