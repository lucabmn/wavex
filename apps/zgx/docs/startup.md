# Measuring Windows startup

Use a non-beta build of `wavex-zgx` and the matching `wavex-engine.exe`. Run
the two processes in a clean environment with no inherited Wavex credentials
or install variables. Set `APPDATA`, `LOCALAPPDATA`, `HOME` and `USERPROFILE`
to a disposable directory. Give the engine a separate empty data directory
and an unused loopback port. For a local profile use these settings in both
processes.

- Set `WAVEX_DATA_DIR` and `WAVEX_ZGX_ENGINE_DATA` to that data directory.
- Set `WAVEX_IPC_PORT` and `WAVEX_ZGX_ENGINE_PORT` to that port.
- Set `WAVEX_EDGE_URL`, `WAVEX_ZGX_EDGE` and `WAVEX_WORKOS_API_BASE` to
  `http://127.0.0.1:1`. Use `dev` for `WAVEX_WORKOS_CLIENT_ID` and
  `WAVEX_ZGX_WORKOS_CLIENT`, with no session or edge token.
- Set `WAVEX_AUTO_UPDATE=0` and `WAVEX_ZGX_ENGINE_SPAWN=0`.
- Set `ZGX_PROFILE=1`, `ZGX_LINT=0` and
  `RUST_LOG=warn,wavex_engine=info,wavex_engine::startup=debug`.

Start the engine with no arguments, then immediately run `wavex-zgx main`
and capture stderr. Open a chat in this profile and restart to measure
restoration. For a pre-populated offline fixture, place its SQLite backup
in `profiles/local/docs.sqlite3` under the data directory and write the JSON
string `"/session/<chat-id>"` to the route module state file under
`%APPDATA%/wavex-zgx/script-state/app.luau/`. On Windows the filename is
`screens%5Cshell%5Croute.luau%3A%3Ashell_last_route.json`. Verify the value
after closing the desktop. An unscoped `shell_last_route.json` can be ignored.
Keep fixture data outside the checkout. Use separate profiles for comparisons
and keep each executable path stable so the CLI hard link survives restarts.

Desktop marks start at Rust main. Include launcher time separately if needed.
Use `first frame presented` for the first image. The publication marks time
the first nonempty chat list and the first applied transcript. The frame
marks wait two refresh ticks after publication so one full layout and paint
can run. They approximate readiness and do not simulate user input.
Measure first-run template installation separately from repeated starts.

For the resident case leave that engine running, close only the desktop
and launch it again on the same port. Let the built-in plugins finish
installing before the measured launches. Use the same restored chat and
take the median of several runs without competing builds. The interval
from `requesting plugins` to `plugin preload finished` covers the synchronous
IPC probe. Subtract `loading scripts` from `scripts loaded` to time evaluation
including plugin VMs. A later `reloading plugin scripts` mark means that the
live plugin list changed and triggered another evaluation. Keep recording
until `plugin scripts reloaded` if measuring this later pause. It can start
after the first chat frame on a simultaneous engine and desktop restart.

In `logs/wavex-engine.log`, subtract `background engine starting` from the
timestamps of `IPC server listening`, `engine core assembled` and
`workspace RPC ready`. A listening socket can already answer setup requests
while the workspace and its streams are still being prepared.

On a normal Windows desktop boot, both the CLI shim check and interrupted
turn recovery start after core assembly. Measure them independently from
`installing CLI shim` to `CLI shim checked` and from `checking stale sessions`
to `stale sessions checked`. Compare transcript readiness with the end of
the scan. Trial and wake boots use their own release points for recovery.

To reproduce the slow path, start a separate copy of the engine executable
once in the disposable profile, then stop it. Launch the measured executable
from its original path so the managed hard link must be replaced. Leave the
ownership marker intact. In a stopped, offline test profile, simulate a
crash for each selected fixture chat by writing a single line
`{"seq":1,"event":{"type":"textDelta","text":"test"}}` to
`profiles/local/journals/<chat-id>.jsonl`. Create an empty `<chat-id>.stopped`
beside it to suppress automatic runs. Repeat both steps for each trial,
since each recovery closes the journal and consumes the stop marker.
