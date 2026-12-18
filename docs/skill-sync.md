# Personal skill sync

The engine exposes `SkillSync` to a person's app and their other signed-in devices.
A local workspace, team identity, enrolled computer, Cloud machine or sandbox never
starts a sync worker. The edge independently checks the authenticated user and
keeps skill rows and bytes out of runner and team access.

## Discovery and state

`wavex_harness::personal_skill_roots` maps stable IDs to home directories.
Candidates are direct child directories, markdown files and links between
skills in those roots. Dot entries, nested links, plugin paths and ignored
subtrees stay out of packs. Claude Code manages its own `claude:synced`
tree. Discovery, incoming rows, links and filesystem events exclude that tree.

The worker watches the roots and skill rows, coalesces changes for 650 ms
and rescans after 90 seconds of inactivity. A per-key memory cache stores
the content hash against a fingerprint of sorted file paths, sizes, mtimes
and modes. It never keeps file contents between scans. Files modified within
three seconds bypass the cache, including on the next scan after they settle.
The cache expires after 30 minutes as a backstop for preserved timestamps.
Uploading a cached version requires re-reading and verifying the bytes.
Missing tools wait for installation, except for the agents, claude and codex
roots which can be created on demand.

## Links between roots

A WSL1 pack consists of the four magic bytes followed by a UTF-8 target key.
For example, a Codex link to Claude which in turn points to Agents retains
`claude:demo` as its immediate target. The engine resolves a single lexical
hop against the link's parent, strips ordinary Windows verbatim prefixes and
compares paths case-insensitively on Windows. The pack carries no absolute
paths or target file contents. Links use the same hashes, history, conflict
rules and restoration path as folders.

The registry carries an optional target hint for ordering. The receiver
processes targets first, validates the downloaded key and checks every hop
against its own roots before creating a link. Unix uses an absolute symlink.
Windows uses a directory junction without elevation. A Windows link to a
single markdown file requires file symlink privileges.

Missing targets leave incoming links waiting with detail `link`. New dangling
links and links outside the roots are skipped. A previously synced dangling
link keeps its identity until the target returns or the link itself changes.
Staging, renaming and pruning operate on link entries themselves.

The account's local store holds `skill-sync/state.json` with the device's switch,
local-only keys and last applied hashes. A local-only key keeps its baseline
until sync resumes. Deletions carry an explicit marker in the registry so a
missing row alone cannot cause a local deletion.

## Publishing and convergence

The key is `root:name`. Keys outside the registry ID grammar use a SHA-256 row
ID and retain their original key in the entry. A `skills` row has one atomic
field, `entry`, holding the current version (null for deletion), change time,
device and up to 40 distinct previous hashes. A version expires 30 days after
replacement, regardless of the original file's age.

The engine compares the current local pack and remote head against the baseline.
Matching content needs no transfer. For competing changes the later edit wins,
with device ID breaking ties. Local deletion time is when absence was first
observed. The engine uploads a losing local version before installing the winner.
The room also merges histories when devices publish before seeing each other.

`PUT /skills/blobs/:sha256` stores a deterministic WSK1 archive before the
engine publishes its pointer. Packs carry sorted relative file names, executable
flags and bytes. A skill can contain 2,000 files and 16 MiB of data, with a 20 MiB
wire limit including headers and paths. Both endpoints verify the content hash.
The receiving engine unpacks to a private staging directory, checks that the
local copy still matches its scan, moves it to `skill-sync/trash`, then renames
the staged copy into place. A failed final rename triggers rollback. These
are separate renames and require the skill and trash to share a filesystem.

## Quota and collection

The edge serializes uploads through a per-user writer in the existing registry
Durable Object namespace. Quota spans the user's organizations (512 MiB and
5,000 objects). HTTP 507 means quota exceeded. R2 keys include the owning
registry room ID under `skills/{userId}/` so one organization's alarm cannot
delete another's content.

A successful upload arms the registry's existing alarm. Daily scans mark hashes
absent from current and unexpired historical pointers. Seeing a reference clears
the mark, and re-uploading resets the grace period. A hash can be deleted after
30 days continuously marked. This grace period is additional to the 30-day
restore window. The alarm stops scanning when the room has no packs. The engine
prunes timestamped local trash after 30 days.

Deploy the edge before enabling the new engine so the upload route and concurrent
history merge are available. No registry migration or new bucket is required.
