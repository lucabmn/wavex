# Model catalogs

## Picker sources at 4.3.0 (7f3b229)

The desktop populated its local catalog on connection, on explicit reload and
after account changes. A successful discovery could therefore stay on screen
for the lifetime of a window. The common harness cache coalesces probes and
normally reuses successes for 60 seconds. The engine saves successful results
under `model-catalogs/<harness>/<context hash>.json` in the data directory.
“Model discovery binary” identifies the executable and version in this context.

| Harness | Live path in crates/harness/src | What ages with the build |
| --- | --- | --- |
| Claude Code | claude, initialize response and settings | Curated union, aliases, effort mappings and minimum CLI versions |
| Codex | codex, paged app-server model/list | Static fallback and effort mapping |
| Cursor | cursor/shim.mjs, Cursor.models.list() | Auto fallback and bundled SDK |
| Devin | acp/devin_models, models list --format json | Curated fallback |
| Grok | acp, session/new | Grok fallback |
| Hermes | acp, session/new, active provider and local models.dev names | Hermes fallback and provider mappings |
| fx | acp, session/new | No universal fallback |
| Pi | pi, get_available_models and set_model check | Pi default only |
| OpenCode | opencode, connected providers from /provider or /api/model | No built-in list |
| Antigravity | acp, session/new and per-model variants | Gemini fallback and managed adapter pin |
| Muse | muse, model/list | Spark fallback |
| acp.* including Gemini CLI | ACP registry supplies launch metadata. The agent supplies configOptions or availableModels at session/new. | No universal list. Adapter capabilities can change independently. |
| Mock | mock fixture | Test-only constants |
| Cloud | edge/src/cloud/models.ts for Claude and Codex, otherwise account-scoped runner publications | The first two need edge changes, the rest need runner discovery. |

The proto crate defines harness slugs and the Model wire type. It has no
picker allowlist of model IDs. The engine's API-key checks previously discarded
model responses. Only staging enabled the v1 hosted overlay for Claude.

## Refresh and selection

* The desktop requests fresh lists when the picker opens (the existing
  agents.refresh_device action, throttled per device for one minute), and
  every three hours for installed, enabled harnesses and the selected remote.
  The account action also fires from usage limits. Claude's shared initialize
  cache can reuse a reply for up to two minutes.
* A CLI's advertised ID, meaningful name, default and options take priority.
  Active native API keys can supply missing IDs for Claude Code, Codex and
  OpenCode. Pi requires an exact match at launch, so its API only fills labels.
  OAuth, custom Claude gateways and arbitrary environment credentials stay
  with the harness. API snapshots are keyed by harness, provider and key
  digest. The engine rechecks the context before returning rows.
* A transient failure reuses the same account's last good snapshot. Sign-out
  and missing executables still invalidate unsafe CLI caches. The hosted list
  supplies metadata, version-gated additions and fallback catalogs. A complete
  block replaces obsolete bundled fallback IDs. Empty blocks such as fx wait
  for actual agent IDs. Cloud preserves separate Claude and Codex entries
  and augments them from the hosted list.
* A changed agent version (an update that finished, in Wavex or outside it)
  lists that agent's models again at once.
* Claude Code reports its newest models through aliases only (`default`,
  `opus`). The alias other than `default` names and describes the model; an
  alias without a version in its name yields to the one in the ID.
* The desktop hides models a newer one of the same list has replaced
  (`wavex_proto::model_age`, told from the IDs: same line, higher version). An
  agent's default is never hidden. "Show older models" at the foot of the list
  brings them back per agent and is remembered; a search, a star or being the
  chosen model shows one too. The phones list everything.
* A new chat whose model nobody chose follows the agent's default when that
  changes. A model the person picked stays.
* New launch protocols, effort semantics or SDK requirements still need
  adapter work. Discovery cannot grant access to a model.

## Operating the production catalog

Edit edge/src/models/production-v1.json and deploy the worker to curate names,
defaults, efforts, options, aliases and minCli. Use hidden together with
deprecated for clients predating the deprecated field. Keep schema 1, at
most 16 harnesses, 100 models per harness and 64 KiB total. The engine tests
parse both seeds. Disable the public route by unsetting MODEL_LIST. Existing
clients may retain the last successful response offline.

At minute 17 the existing worker cron queries the public models.dev feed for
tool-capable text models, including free OpenCode Zen entries. It keeps up to
24 recent entries per mapped harness under catalogs/models-v1.json in RELEASES
R2, retaining previous entries for missing or empty providers. No private
account data or new secret is needed. The route merges these additions with
the deployed seed, computes a content ETag and allows five minutes of HTTP
caching. These are fallback IDs, not account grants. The engine revalidates
at startup and after three hours (checked every half hour), or on picker
refresh with a one-minute minimum interval. Failed edge requests back off
for 30 minutes. A 304 preserves the original body byte-for-byte.
