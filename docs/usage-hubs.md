# CLIProxyAPI hubs

AddUsageHub checks limits with the management key. Set `useForChats` to
enable chats. The engine uses a separate client key, supplied on add or
update or discovered through management. It tries v8 first, even for an
older saved hub. Only missing routes fall back to v0.

A hub with readable limits stays saved if chat setup fails. Its snapshot
keeps `useForChats`, reports the reason in `chatError` and lists ready agents
in `chatHarnesses`. The UI translates `no_client_key`, `client_key_refused`,
`unauthorized`, `no_models`, `unsupported`, `unreachable` and `offline`.
Only a failed connection with an absent device heartbeat counts as offline.
Refresh retries setup. Enabling chats selects the hub for
each agent it serves. The engine remembers earlier hub selections and leaves
the native login in place. Disabling or removing a hub restores the preceding
selection. A pinned chat keeps its own account.

ListModels prefers metadata from the last saved live catalog, then uses the
hosted and bundled catalogs. It ranks versions within a family numerically
and borrows controls from the closest lower version when possible. A chat
can switch accounts across aliases, dated snapshots and provider prefixes.
The picker and a run without an explicit model use the same default. GPT and
Codex use Codex. Other providers follow Claude models in Claude Code through
the Messages API. Options that would change the advertised model ID are
omitted.

## Another computer

On the computer running the hub, ShareUsageHub takes `id` and `toDeviceId`.
Both computers must belong to the same person. The receiving engine must
advertise `usage-hubs-share-v1`. The relay carries the credentials in
AddUsageHub. Sharing again updates the saved copy. Later edits and removal
are local to each copy.

With `viaDeviceId`, the URL must be a loopback address on that computer.
The engine uses [device ports](preview-networking.md#ports-of-another-device)
and keeps a temporary IPv4 listener on 127.0.0.1. As with other forwarded
ports, local programs can reach it. Only the original address is saved.
Each connection opens a new stream. If the device goes offline, the next
run checks the hub again before starting the CLI.
