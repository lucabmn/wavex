use std::sync::Arc;

use async_trait::async_trait;
use futures::stream::BoxStream;
use serde::{Deserialize, Serialize};

mod caller;
mod client;
pub mod device_room;
pub mod ipc_auth;
mod server;
mod ws;

pub use caller::{Caller, caller, with_caller};
pub use client::{RpcClient, RpcSubscription, connect_ipc, connect_ipc_as_agent, connect_ws};
pub use device_room::{
    CallerProof, CallerProofFn, DeviceFrameHeader, DeviceLink, HostRelay, HostRelayConfig,
    LinkCache, LinkCacheConfig, caller_proof_message,
    NudgeHandler, PeerLiveness, PeerLivenessProbe, StaticToken, TokenError, TokenSource,
    decode_device_frame, device_room_ws_url, encode_device_frame, is_liveness_probe,
};
pub use server::{agent_service, serve_connection, serve_ws_listener, serve_ws_listener_scoped};

pub mod methods {
    pub const PLAN_CHAT_MOVE: &str = "PlanChatMove";
    pub const MOVE_CHAT: &str = "MoveChat";
    pub const CANCEL_CHAT_MOVE: &str = "CancelChatMove";
    pub const WATCH_CHAT_MOVE: &str = "WatchChatMove";
    pub use wavex_proto::voice::remote::methods::*;
    pub const WATCH_PROJECT_SERVERS: &str = "WatchProjectServers";
    pub const WATCH_PREVIEWS: &str = "WatchPreviews";
    pub const WATCH_DEVICE_PORT: &str = "WatchDevicePort";
    pub const LIST_HARNESSES: &str = "ListHarnesses";
    pub const CANCEL_INSTALL: &str = "CancelInstall";
    pub const INSTALL_HARNESS: &str = "InstallHarness";
    pub const LIST_ACP_REGISTRY: &str = "ListAcpRegistry";
    pub const ADD_ACP_AGENT: &str = "AddAcpAgent";
    pub const REMOVE_ACP_AGENT: &str = "RemoveAcpAgent";
    pub const GET_ACP_AGENT_ENV: &str = "GetAcpAgentEnv";
    pub const SET_ACP_AGENT_ENV: &str = "SetAcpAgentEnv";
    pub const GET_ACP_AGENT_SIGN_IN: &str = "GetAcpAgentSignIn";
    pub const SIGN_OUT_ACP_AGENT: &str = "SignOutAcpAgent";
    pub const SET_ACP_AGENT_KEY: &str = "SetAcpAgentKey";
    pub const ADD_OWN_AGENT: &str = "AddOwnAgent";
    pub const GET_TITLE_SETTINGS: &str = "GetTitleSettings";
    pub const SET_TITLE_SETTINGS: &str = "SetTitleSettings";
    pub const GET_COMMIT_CREDIT: &str = "GetCommitCredit";
    pub const SET_COMMIT_CREDIT: &str = "SetCommitCredit";
    pub const GET_NATIVE_SUBAGENTS: &str = "GetNativeSubagents";
    pub const SET_NATIVE_SUBAGENTS: &str = "SetNativeSubagents";
    pub const GET_CODE_MODE: &str = "GetCodeMode";
    pub const SET_CODE_MODE: &str = "SetCodeMode";
    pub const GET_WAVEX_MCP_ONLY: &str = "GetWavexMcpOnly";
    pub const SET_WAVEX_MCP_ONLY: &str = "SetWavexMcpOnly";
    pub const SET_HARNESS_ENABLED: &str = "SetHarnessEnabled";
    pub const LIST_MODELS: &str = "ListModels";
    pub const LIST_SKILLS: &str = "ListSkills";
    pub const LIST_COMMANDS: &str = "ListCommands";
    pub const QUEUE_COMMAND: &str = "QueueCommand";
    pub const WARM_START: &str = "WarmStart";
    pub const WARM_STOP: &str = "WarmStop";
    pub const TAKE_PROJECT_ACTION_SETUP: &str = "TakeProjectActionSetup";
    pub const RELAY_COMMAND: &str = "RelayCommand";
    pub const RETRY_DELIVERY: &str = "RetryDelivery";
    pub const FORK_SIDE_CHAT: &str = "ForkSideChat";

    // Person-only edits to sent chat messages, on the chat host.
    pub const PLAN_CHAT_REWIND: &str = "PlanChatRewind";
    pub const REWIND_CHAT: &str = "RewindChat";
    pub const UNDO_CHAT_REWIND: &str = "UndoChatRewind";
    pub const WATCH_DOC_MESSAGES: &str = "WatchDocMessages";
    pub const FOCUS_CHAT: &str = "FocusChat";
    pub const SET_VIEWPORT_FOCUS: &str = "SetViewportFocus";
    pub const WATCH_QUEUE: &str = "WatchQueue";
    pub const QUEUE_MESSAGE: &str = "QueueMessage";
    pub const UPDATE_QUEUED_MESSAGE: &str = "UpdateQueuedMessage";
    pub const BEGIN_QUEUED_MESSAGE_EDIT: &str = "BeginQueuedMessageEdit";
    pub const RENEW_QUEUED_MESSAGE_EDIT: &str = "RenewQueuedMessageEdit";
    pub const FINISH_QUEUED_MESSAGE_EDIT: &str = "FinishQueuedMessageEdit";
    pub const MOVE_QUEUED_MESSAGE: &str = "MoveQueuedMessage";
    pub const REMOVE_QUEUED_MESSAGE: &str = "RemoveQueuedMessage";
    pub const SEND_QUEUED_MESSAGE_NOW: &str = "SendQueuedMessageNow";
    pub const STEER_QUEUED_MESSAGE_NOW: &str = "SteerQueuedMessageNow";
    pub const PROBE_SYNC: &str = "ProbeSync";
    pub const SYNC_STATUS: &str = "SyncStatus";
    pub const WATCH_CONNECTIVITY: &str = "WatchConnectivity";
    pub const WATCH_TRANSFERS: &str = "WatchTransfers";
    pub const WATCH_HELD_SENDS: &str = "WatchHeldSends";
    pub const WATCH_WAITING_MESSAGES: &str = "WatchWaitingMessages";
    pub const REMOVE_HELD_SEND: &str = "RemoveHeldSend";
    pub const WATCH_CHATS: &str = "WatchChats";
    pub const WATCH_SIDEBAR_PREFERENCES: &str = "WatchSidebarPreferences";
    pub const WATCH_DEVICES: &str = "WatchDevices";
    pub const WATCH_SESSIONS: &str = "WatchSessions";
    pub const WATCH_SPACES: &str = "WatchSpaces";
    /// Streams every agent and group of the workspace (`AgentsState`).
    pub const WATCH_AGENTS: &str = "WatchAgents";
    /// PR care and read-only agent reviews on the chat host.
    pub const WATCH_PR_CARE: &str = "WatchPrCare";
    pub const LIST_PR_CARE: &str = "ListPrCare";
    pub const SET_PR_CARE: &str = "SetPrCare";
    pub const GET_PR_CARE_SETTINGS: &str = "GetPrCareSettings";
    pub const SET_PR_CARE_SETTINGS: &str = "SetPrCareSettings";
    pub const START_PR_GUIDE: &str = "StartPrGuide";
    pub const CANCEL_PR_GUIDE: &str = "CancelPrGuide";
    pub const WATCH_PR_GUIDE: &str = "WatchPrGuide";
    pub const START_REVIEW: &str = "StartReview";
    pub const CANCEL_REVIEW: &str = "CancelReview";
    pub const WATCH_REVIEWS: &str = "WatchReviews";
    pub const TRIAGE_FINDING: &str = "TriageFinding";
    pub const SEND_FINDINGS: &str = "SendFindings";
    pub const GET_REVIEW_SETTINGS: &str = "GetReviewSettings";
    pub const SET_REVIEW_SETTINGS: &str = "SetReviewSettings";
    /// Streams the routines the answering device keeps (`[Routine]`): all of
    /// them, or one agent's with `agentId`. A call that names an agent goes
    /// to the device its runs happen on, which is the one that keeps them.
    pub const WATCH_ROUTINES: &str = "WatchRoutines";
    pub const LIST_ROUTINES: &str = "ListRoutines";
    /// Keeps `routine`, new (no `id`) or changed; answers `{ routine }`.
    pub const SAVE_ROUTINE: &str = "SaveRoutine";
    pub const DELETE_ROUTINE: &str = "DeleteRoutine";
    /// Fires a routine now, whatever its schedule says.
    pub const RUN_ROUTINE: &str = "RunRoutine";

    // Routine history, GitHub triggers and device-local worktree preparation.
    pub const LIST_ROUTINE_RUNS: &str = "ListRoutineRuns";
    pub const WATCH_ROUTINE_RUNS: &str = "WatchRoutineRuns";
    pub const CHECK_ROUTINE_TRIGGER: &str = "CheckRoutineTrigger";
    pub const GET_PROJECT_ENVIRONMENT: &str = "GetProjectEnvironment";
    pub const SET_PROJECT_ENVIRONMENT: &str = "SetProjectEnvironment";
    pub const SUGGEST_PROJECT_ENVIRONMENT: &str = "SuggestProjectEnvironment";
    pub const WATCH_CHAT_ENVIRONMENT: &str = "WatchChatEnvironment";
    pub const RESOLVE_CHAT_ENVIRONMENT: &str = "ResolveChatEnvironment";
    /// Archives an agent's main chat and starts a new one it carries on in
    /// (`{ agentId }`); answers `{ agent, mainChatId, previousChatId }`. Done
    /// on the agent's home device, asked from any of the person's own; never
    /// an agent's or a machine's to call.
    pub const ARCHIVE_AND_CONTINUE_MAIN_CHAT: &str = "ArchiveAndContinueMainChat";
    /// An agent asks for a change to the person's agents (`{ change, reason? }`,
    /// an `AgentChange`); answers `{ request }`. Nothing changes until the
    /// person approves it.
    pub const REQUEST_AGENT_CHANGE: &str = "RequestAgentChange";
    /// Streams the requests the answering device holds (`AgentRequestsState`).
    pub const WATCH_AGENT_REQUESTS: &str = "WatchAgentRequests";
    pub const LIST_AGENT_REQUESTS: &str = "ListAgentRequests";
    /// The person's answer to a request (`{ id, approve }`); answers
    /// `{ request }`. Never an agent's or a machine's to call.
    pub const RESOLVE_AGENT_REQUEST: &str = "ResolveAgentRequest";
    pub const REVIEW_REQUEST: &str = "ReviewRequest";
    pub const RESOLVE_REVIEWED_REQUEST: &str = "ResolveReviewedRequest";
    /// Streams the sandbox machines the answering computer runs for its
    /// agents (`SandboxesState`).
    pub const WATCH_SANDBOXES: &str = "WatchSandboxes";
    pub const LIST_SANDBOXES: &str = "ListSandboxes";
    /// What the person asks of one machine (`{ deviceId, action }`: start,
    /// stop or retry); answers `{ sandbox }`. Never an agent's or a
    /// machine's to call.
    pub const SANDBOX_ACTION: &str = "SandboxAction";
    /// The person's own servers, as the edge keeps them; answers
    /// `{ servers }` (`Server`). Asked of the edge by the device that is
    /// asked, as the person signed in there, as the next two are.
    pub const LIST_SERVERS: &str = "ListServers";
    /// Lets a server in (`{ name? }`); answers an `AddedServer`, whose `code`
    /// the person types on the server (`wavex login --code`). Never an
    /// agent's or a machine's to call.
    pub const ADD_SERVER: &str = "AddServer";
    /// Sends a server away (`{ deviceId }`). Never an agent's or a machine's
    /// to call.
    pub const REMOVE_SERVER: &str = "RemoveServer";
    /// The team of the organization the person is signed in to, as this
    /// device keeps it beside their own registry (`TeamState`): whether the
    /// team lets them in, what they are in it, its agents with what the
    /// person may do with each, and their chats with them. A stream, like
    /// the other `Watch*`. An engine that keeps no team says
    /// `{ access: { state: "noTeam" } }`. This and every `*Team*` method is
    /// the person's alone to call, never an agent's or a machine's, and is
    /// answered by the engine asked, never passed on to another device.
    pub const WATCH_TEAM: &str = "WatchTeam";
    /// The same `TeamState`, once.
    pub const GET_TEAM: &str = "GetTeam";
    /// Asks the team again now instead of when it next would be.
    pub const REFRESH_TEAM: &str = "RefreshTeam";
    /// Starts a chat of the person's own with one of the team's agents
    /// (`{ agentId, title? }`); answers `{ chatId }` once the team took it.
    /// The chat runs on the team's device: no folder, model or session is
    /// said. It is then read and written to like any chat (`WatchDocMessages`,
    /// `WatchQueue`, `QueueMessage`), and renamed, put away, marked read and
    /// removed with `Mutate`.
    pub const START_TEAM_CHAT: &str = "StartTeamChat";
    /// Makes a team's agent or changes it (`{ agentId, agent }`, `agent`
    /// naming the fields to change as `saveAgent` does); answers `{ agent }`.
    /// For an admin of the team, or who was given the agent to manage.
    pub const SAVE_TEAM_AGENT: &str = "SaveTeamAgent";
    /// `{ agentId, archived }`.
    pub const SET_TEAM_AGENT_ARCHIVED: &str = "SetTeamAgentArchived";
    /// `{ agentId }`.
    pub const DELETE_TEAM_AGENT: &str = "DeleteTeamAgent";
    /// `{ groupId, group }`; answers `{ group }`. An admin's.
    pub const SAVE_TEAM_AGENT_GROUP: &str = "SaveTeamAgentGroup";
    /// `{ groupId }`. Its agents stay, in no group. An admin's.
    pub const DELETE_TEAM_AGENT_GROUP: &str = "DeleteTeamAgentGroup";
    /// Says what a member may do with an agent (`{ agentId, memberId, level }`,
    /// `level` one of `see`, `use`, `manage`, or `null` to take it back;
    /// `memberId` a member's id or `everyone`).
    pub const SET_TEAM_AGENT_GRANT: &str = "SetTeamAgentGrant";
    /// Adds a device to the team (`{ name? }`); answers an `AddedTeamDevice`,
    /// whose `enroll` line the device signs in with. An admin's.
    pub const ADD_TEAM_DEVICE: &str = "AddTeamDevice";
    /// `{ deviceId }`. An admin's.
    pub const REMOVE_TEAM_DEVICE: &str = "RemoveTeamDevice";
    /// Asks one of the team's devices what it says of itself
    /// (`{ deviceId, method, params? }`, `method` one of `ListHarnesses`,
    /// `ListModels`, `DeviceStats`, `UpdateStatus`); answers `{ result }`,
    /// what the device answered that call. An admin's, or for the device
    /// an agent lives on, who keeps that agent. Only the person asks.
    pub const ASK_TEAM_DEVICE: &str = "AskTeamDevice";
    /// The people of the organization (`{ members: TeamMemberInfo[] }`).
    pub const LIST_TEAM_MEMBERS: &str = "ListTeamMembers";
    /// Lets a team's agent read the person's connected accounts while they
    /// write to it, or takes that back (`{ agentId, consent }`). What stands
    /// is in `TeamState` (`consented`).
    pub const SET_TEAM_CONSENT: &str = "SetTeamConsent";
    /// What can be connected and what is (`IntegrationsState`). Asked by a
    /// chat, `allowed` says per app whether that chat may use it.
    pub const LIST_INTEGRATIONS: &str = "ListIntegrations";
    /// Starts connecting an app (`{ app }`); answers `{ url, expiresAt? }`,
    /// a page the person signs in on. Never an agent's or a machine's to call.
    pub const CONNECT_INTEGRATION: &str = "ConnectIntegration";
    /// Removes a connection (`{ id }`). Never an agent's or a machine's to call.
    pub const DISCONNECT_INTEGRATION: &str = "DisconnectIntegration";
    /// An app's tools (`{ app }`); answers `{ tools }` (`IntegrationTool`).
    pub const INTEGRATION_TOOLS: &str = "IntegrationTools";
    /// Runs a tool as the person (`{ app, tool, arguments, reason? }`). One
    /// that only reads answers `{ result }`; one that changes something
    /// answers `{ request }` and runs once the person approves it.
    pub const INTEGRATION_CALL: &str = "IntegrationCall";
    /// Streams the tool runs waiting for the person on the answering device
    /// (`IntegrationRequestsState`).
    pub const WATCH_INTEGRATION_REQUESTS: &str = "WatchIntegrationRequests";
    pub const LIST_INTEGRATION_REQUESTS: &str = "ListIntegrationRequests";
    /// The person's answer to one (`{ id, approve }`); answers `{ request }`.
    /// Never an agent's or a machine's to call.
    pub const RESOLVE_INTEGRATION_REQUEST: &str = "ResolveIntegrationRequest";
    pub const MUTATE: &str = "Mutate";
    pub const LOCAL_DEVICE: &str = "LocalDevice";
    pub const ENGINE_INFO: &str = "EngineInfo";
    pub const DEVICE_STATS: &str = "DeviceStats";
    pub const ENGINE_READY: &str = "EngineReady";
    pub const STOP_ENGINE: &str = "StopEngine";
    pub const GET_BACKGROUND_SETTINGS: &str = "GetBackgroundSettings";
    pub const SET_BACKGROUND_SETTINGS: &str = "SetBackgroundSettings";
    pub const QUIT_CHECK: &str = "QuitCheck";
    pub const APP_QUITTING: &str = "AppQuitting";
    pub const QUIESCE_FOR_SLEEP: &str = "QuiesceForSleep";
    pub const AUTH_STATUS: &str = "AuthStatus";
    pub const SIGN_IN: &str = "SignIn";
    pub const SIGN_IN_HEADLESS: &str = "SignInHeadless";
    pub const COMPLETE_SIGN_IN: &str = "CompleteSignIn";
    pub const SIGN_OUT: &str = "SignOut";
    pub const ACCESS_TOKEN: &str = "AccessToken";
    pub const STEP_UP: &str = "StepUp";
    pub const DELETE_ACCOUNT: &str = "DeleteAccount";
    pub const LIST_ORGS: &str = "ListOrgs";
    pub const CREATE_ORG: &str = "CreateOrg";
    pub const SELECT_ORG: &str = "SelectOrg";
    pub const LOCAL_IMPORT_STATUS: &str = "LocalImportStatus";
    pub const IMPORT_LOCAL_WORKSPACE: &str = "ImportLocalWorkspace";
    pub const LIST_REPOS: &str = "ListRepos";
    pub const ADD_REPO: &str = "AddRepo";
    pub const CLONE_REPO: &str = "CloneRepo";
    pub const SKILL_SYNC: &str = "SkillSync";
    pub const PROJECT_GIT: &str = "ProjectGit";
    pub const CREATE_REPO: &str = "CreateRepo";
    pub const LIST_BRANCHES: &str = "ListBranches";
    pub const LIST_REFS: &str = "ListRefs";
    pub const LIST_GIT_HISTORY: &str = "ListGitHistory";
    pub const SEARCH_GIT_HISTORY: &str = "SearchGitHistory";
    pub const RESOLVE_GIT_AVATARS: &str = "ResolveGitAvatars";
    pub const FETCH_ALL: &str = "FetchAll";
    pub const SWITCH_REF: &str = "SwitchRef";
    pub const LIST_FOLDERS: &str = "ListFolders";
    pub const GET_WORKTREE_SETTINGS: &str = "GetWorktreeSettings";
    pub const SET_WORKTREE_SETTINGS: &str = "SetWorktreeSettings";
    pub const LIST_DRIVES: &str = "ListDrives";
    pub const SEARCH_HOME_FOLDERS: &str = "SearchHomeFolders";
    pub const RELEASE_HOME_FOLDER_SEARCH: &str = "ReleaseHomeFolderSearch";
    pub const SEARCH_FILES: &str = "SearchFiles";
    pub const LIST_WORKSPACE_DIRECTORY: &str = "ListWorkspaceDirectory";
    pub const SEARCH_WORKSPACE_FILES: &str = "SearchWorkspaceFiles";
    pub const WARM_WORKSPACE_SEARCH: &str = "WarmWorkspaceSearch";
    pub const SEARCH_WORKSPACE_CONTENT: &str = "SearchWorkspaceContent";
    pub const READ_WORKSPACE_IMAGE: &str = "ReadWorkspaceImage";
    pub const READ_WORKSPACE_FILE: &str = "ReadWorkspaceFile";
    pub const MOVE_WORKSPACE_ENTRY: &str = "MoveWorkspaceEntry";
    pub const DELETE_WORKSPACE_ENTRY: &str = "DeleteWorkspaceEntry";
    pub const CREATE_WORKSPACE_ENTRY: &str = "CreateWorkspaceEntry";
    pub const WRITE_WORKSPACE_FILE: &str = "WriteWorkspaceFile";
    pub const WATCH_WORKSPACE_FILES: &str = "WatchWorkspaceFiles";
    pub const CREATE_WORKTREE: &str = "CreateWorktree";
    pub const DELETE_WORKTREE: &str = "DeleteWorktree";
    pub const LIST_PROJECT_ACTIONS: &str = "ListProjectActions";
    pub const UPSERT_PROJECT_ACTION: &str = "UpsertProjectAction";
    pub const DELETE_PROJECT_ACTION: &str = "DeleteProjectAction";
    pub const RUN_PROJECT_ACTION: &str = "RunProjectAction";
    pub const STOP_BACKGROUND_TASK: &str = "StopBackgroundTask";
    pub const READ_BACKGROUND_TASK_OUTPUT: &str = "ReadBackgroundTaskOutput";
    pub const AWAIT_BACKGROUND: &str = "AwaitBackground";
    pub const STOP_WAITING: &str = "StopWaiting";
    pub const REGISTER_DELEGATED_TASK: &str = "RegisterDelegatedTask";
    pub const NOTE_HANDED: &str = "NoteHanded";
    pub const UPDATE_DELEGATED_TASK: &str = "UpdateDelegatedTask";
    pub const LIST_DELEGATED_TASKS: &str = "ListDelegatedTasks";
    pub const GET_ASYNC_DELEGATION: &str = "GetAsyncDelegation";
    pub const SET_ASYNC_DELEGATION: &str = "SetAsyncDelegation";
    pub const READ_TOOL_OUTPUT: &str = "ReadToolOutput";
    pub const OPEN_TERMINAL: &str = "OpenTerminal";
    pub const SUBSCRIBE_TERMINAL: &str = "SubscribeTerminal";
    pub const WRITE_TERMINAL: &str = "WriteTerminal";
    pub const RESIZE_TERMINAL: &str = "ResizeTerminal";
    pub const CLOSE_TERMINAL: &str = "CloseTerminal";
    pub const TERMINAL_STATUS: &str = "TerminalStatus";
    pub const RUN_COMMAND: &str = "RunCommand";
    pub const READ_COMMAND_OUTPUT: &str = "ReadCommandOutput";
    pub const STOP_COMMAND: &str = "StopCommand";
    pub const LIST_BACKGROUND_COMMANDS: &str = "ListBackgroundCommands";
    pub const WATCH_BACKGROUND_COMMANDS: &str = "WatchBackgroundCommands";
    pub const WATCH_CHECKOUT_DIFFS: &str = "WatchCheckoutDiffs";
    pub const WATCH_WORKSPACE_GIT_STATUS: &str = "WatchWorkspaceGitStatus";
    pub const WATCH_CHECKOUT_CHANGE_REQUEST: &str = "WatchCheckoutChangeRequest";
    pub const LIST_CHANGE_REQUEST_PAGE: &str = "ListChangeRequestPage";
    pub const GET_CHANGE_REQUEST_REPOSITORY: &str = "GetChangeRequestRepository";
    pub const GET_CHANGE_REQUEST: &str = "GetChangeRequest";
    pub const POST_CHANGE_REQUEST_COMMENT: &str = "PostChangeRequestComment";
    pub const POST_CHANGE_REQUEST_REVIEW_COMMENT: &str = "PostChangeRequestReviewComment";
    pub const REPLY_CHANGE_REQUEST_THREAD: &str = "ReplyChangeRequestThread";
    pub const RESOLVE_CHANGE_REQUEST_THREAD: &str = "ResolveChangeRequestThread";
    pub const GET_CHANGE_REQUEST_DIFF: &str = "GetChangeRequestDiff";
    pub const GET_CHECKOUT_DIFF: &str = "GetCheckoutDiff";
    pub const DISCARD_WORKING_TREE: &str = "DiscardWorkingTree";
    pub const GET_CHECKOUT_FILE_DIFF_TEXT: &str = "GetCheckoutFileDiffText";
    pub const GET_ACCOUNT_POLICIES: &str = "GetAccountPolicies";
    pub const SET_CHAT_GOAL: &str = "SetChatGoal";
    pub const CONTROL_CHAT_GOAL: &str = "ControlChatGoal";
    pub const WATCH_CHAT_GOAL: &str = "WatchChatGoal";
    pub const START_COMPARISON: &str = "StartComparison";
    pub const LIST_COMPARISONS: &str = "ListComparisons";
    pub const WATCH_COMPARISON: &str = "WatchComparison";
    pub const GET_COMPARISON_DIFF: &str = "GetComparisonDiff";
    pub const JUDGE_COMPARISON: &str = "JudgeComparison";
    pub const PICK_COMPARISON: &str = "PickComparison";
    pub const SET_ACCOUNT_POLICY: &str = "SetAccountPolicy";
    pub const WATCH_CHAT_LIMIT: &str = "WatchChatLimit";
    pub const RESOLVE_CHAT_LIMIT: &str = "ResolveChatLimit";
    pub const LIST_USAGE_HUBS: &str = "ListUsageHubs";
    pub const SHARE_USAGE_HUB: &str = "ShareUsageHub";
    pub const ADD_USAGE_HUB: &str = "AddUsageHub";
    pub const UPDATE_USAGE_HUB: &str = "UpdateUsageHub";
    pub const REMOVE_USAGE_HUB: &str = "RemoveUsageHub";
    pub const USE_USAGE_HUB_RESET: &str = "UseUsageHubReset";
    pub const USAGE_REPORT: &str = "UsageReport";
    pub const LIST_AGENT_ACCOUNTS: &str = "ListAgentAccounts";
    pub const ACTIVATE_AGENT_ACCOUNT: &str = "ActivateAgentAccount";
    pub const FORGET_AGENT_ACCOUNT: &str = "ForgetAgentAccount";
    pub const ADD_AGENT_API_KEY: &str = "AddAgentApiKey";
    pub const RENAME_AGENT_ACCOUNT: &str = "RenameAgentAccount";
    pub const START_AGENT_LOGIN: &str = "StartAgentLogin";
    pub const RELAY_AGENT_LOGIN_CALLBACK: &str = "RelayAgentLoginCallback";
    pub const COMPLETE_AGENT_LOGIN: &str = "CompleteAgentLogin";
    pub const POLL_AGENT_LOGIN: &str = "PollAgentLogin";
    pub const CANCEL_AGENT_LOGIN: &str = "CancelAgentLogin";
    pub const CONSUME_CODEX_RESET_CREDIT: &str = "ConsumeCodexResetCredit";
    pub const UPLOAD_CHUNK: &str = "UploadChunk";
    pub const UPLOAD_COMMIT: &str = "UploadCommit";
    pub const READ_ATTACHMENT_CHUNK: &str = "ReadAttachmentChunk";
    pub const READ_CHAT_IMAGE_CHUNK: &str = "ReadChatImageChunk";
    pub const PUBLISH_VISUAL: &str = "PublishVisual";
    pub const PUBLISH_IMAGE: &str = "PublishImage";
    pub const FETCH_TOOL_BLOB: &str = "FetchToolBlob";
    pub const UPDATE_STATUS: &str = "UpdateStatus";
    pub const APPLY_UPDATE: &str = "ApplyUpdate";
    pub const WATCH_HARNESS_UPDATES: &str = "WatchHarnessUpdates";
    pub const CHECK_HARNESS_UPDATES: &str = "CheckHarnessUpdates";
    pub const APPLY_HARNESS_UPDATE: &str = "ApplyHarnessUpdate";
    pub const CANCEL_HARNESS_UPDATE: &str = "CancelHarnessUpdate";
    pub const DISMISS_HARNESS_UPDATE: &str = "DismissHarnessUpdate";
    pub const SET_HARNESS_UPDATE_POLICY: &str = "SetHarnessUpdatePolicy";
    pub const CLOUD_STATUS: &str = "CloudStatus";
    pub const CLOUD_ENABLE: &str = "CloudEnable";
    pub const CLOUD_DELETE: &str = "CloudDelete";
    pub const CLOUD_SESSIONS: &str = "CloudSessions";
    pub const LIST_CLOUD_AGENT_SESSIONS: &str = "ListCloudAgentSessions";
    pub const CLOUD_AGENT_ACTION: &str = "CloudAgentAction";
    pub const CLOUD_SET_MACHINE: &str = "CloudSetMachine";
    pub const CLOUD_SET_REACH: &str = "CloudSetReach";
    pub const CLOUD_SESSION_SET_REACH: &str = "CloudSessionSetReach";
    pub const CLOUD_SESSION_WAKE: &str = "CloudSessionWake";
    pub const CLOUD_SESSION_SLEEP: &str = "CloudSessionSleep";
    pub const CLOUD_SESSION_RETRY: &str = "CloudSessionRetry";
    pub const CLOUD_SESSION_DELETE: &str = "CloudSessionDelete";
    pub const CLOUD_USAGE: &str = "CloudUsage";
    pub const BILLING_STATUS: &str = "BillingStatus";
    pub const BILLING_CHECKOUT: &str = "BillingCheckout";
    pub const BILLING_PORTAL: &str = "BillingPortal";
    pub const VAULT_STATUS: &str = "VaultStatus";
    pub const VAULT_CONNECT_CODEX: &str = "VaultConnectCodex";
    pub const VAULT_CONNECT_CLAUDE: &str = "VaultConnectClaude";
    pub const VAULT_PUT_API_KEY: &str = "VaultPutApiKey";
    pub const VAULT_AUTHORIZE: &str = "VaultAuthorize";
    pub const VAULT_DISCONNECT: &str = "VaultDisconnect";
    pub const VAULT_REVOKE_DEVICE: &str = "VaultRevokeDevice";
    pub const GITHUB_CONNECT_START: &str = "GithubConnectStart";
    pub const GITHUB_CONNECT_POLL: &str = "GithubConnectPoll";
    pub const GITHUB_ACCOUNTS: &str = "GithubAccounts";
    pub const GITHUB_ACCOUNT_FORGET: &str = "GithubAccountForget";
    pub const GITHUB_ACCOUNT_ACTIVATE: &str = "GithubAccountActivate";
    pub const LIST_GITHUB_REPOS: &str = "ListGithubRepos";
    pub const LIST_CLOUD_BRANCHES: &str = "ListCloudBranches";

    pub const LIST_PLUGINS: &str = "ListPlugins";
    pub const WATCH_PLUGINS: &str = "WatchPlugins";
    pub const DECIDE_PLUGIN: &str = "DecidePlugin";
    pub const REVIEW_PLUGIN: &str = "ReviewPlugin";
    pub const SET_PLUGIN_OFF: &str = "SetPluginOff";
    pub const REMOVE_PLUGIN: &str = "RemovePlugin";
    pub const NEW_PLUGIN: &str = "NewPlugin";
    pub const SIGN_PLUGIN: &str = "SignPlugin";
    pub const VERIFY_PLUGIN: &str = "VerifyPlugin";
    pub const LIST_PLUGIN_TOOLS: &str = "ListPluginTools";
    pub const WATCH_PLUGIN_TOOLS: &str = "WatchPluginTools";
    pub const CALL_PLUGIN_TOOL: &str = "CallPluginTool";
    pub const SERVE_PLUGIN_TOOLS: &str = "ServePluginTools";
    pub const PLUGIN_TOOL_RESULT: &str = "PluginToolResult";
    pub const PLUGIN_SEND: &str = "PluginSend";
    pub const PLUGIN_DELIVER: &str = "PluginDeliver";
    pub const CALL_PLUGIN_SERVICE: &str = "CallPluginService";
    pub const SERVE_PLUGIN_CALL: &str = "ServePluginCall";
    pub const PLUGIN_AGENTS: &str = "PluginAgents";
    pub const SERVE_PLUGIN_AGENTS: &str = "ServePluginAgents";
    pub const WATCH_PLUGIN_CHANNEL: &str = "WatchPluginChannel";
    pub const PLUGIN_SIGNING_KEY: &str = "PluginSigningKey";
    pub const CHECK_PLUGIN_KEY: &str = "CheckPluginKey";
    pub const LIST_TEMPLATES: &str = "ListTemplates";
    pub const CREATE_TEMPLATE: &str = "CreateTemplate";
    pub const USE_TEMPLATE: &str = "UseTemplate";
    pub const TEMPLATE_STATUS: &str = "TemplateStatus";
    pub const DELETE_TEMPLATE: &str = "DeleteTemplate";
    pub const EXPORT_TEMPLATE: &str = "ExportTemplate";
    pub const IMPORT_TEMPLATE: &str = "ImportTemplate";
    pub const DECIDE_TEMPLATE: &str = "DecideTemplate";
    pub const REVIEW_TEMPLATE: &str = "ReviewTemplate";
    pub const CHECK_TEMPLATE_UPDATES: &str = "CheckTemplateUpdates";
    pub const UPDATE_TEMPLATE: &str = "UpdateTemplate";
    pub const DESCRIBE_APP: &str = "DescribeApp";
    pub const LIST_THEMES: &str = "ListThemes";
    pub const GET_THEME: &str = "GetTheme";
    pub const CREATE_THEME: &str = "CreateTheme";
    pub const UPDATE_THEME: &str = "UpdateTheme";
    pub const DELETE_THEME: &str = "DeleteTheme";
    pub const USE_THEME: &str = "UseTheme";
    pub const WATCH_THEMES: &str = "WatchThemes";
    pub const DESCRIBE_ELEMENTS: &str = "DescribeElements";
    pub const PLUGIN_STATUS: &str = "PluginStatus";
    pub const SET_BUILTIN_PLUGINS: &str = "SetBuiltinPlugins";
    pub const INSTALL_PLUGIN: &str = "InstallPlugin";
    pub const STAGE_PLUGIN_PACKAGE: &str = "StagePluginPackage";
    pub const CHECK_PLUGIN_UPDATES: &str = "CheckPluginUpdates";
    pub const UPDATE_PLUGIN: &str = "UpdatePlugin";
    pub const EXPORT_PLUGIN: &str = "ExportPlugin";
    pub const POST_NOTIFICATION: &str = "PostNotification";

    pub const WATCH_MCP_SERVERS: &str = "WatchMcpServers";
    pub const LIST_MCP_SERVERS: &str = "ListMcpServers";
    pub const UPSERT_MCP_SERVER: &str = "UpsertMcpServer";
    pub const SET_MCP_SERVER_ENABLED: &str = "SetMcpServerEnabled";
    pub const DELETE_MCP_SERVER: &str = "DeleteMcpServer";
    pub const START_MCP_AUTH: &str = "StartMcpAuth";
    pub const REQUEST_MCP_CHANGE: &str = "RequestMcpChange";
    pub const GET_MCP_REQUEST: &str = "GetMcpRequest";
    pub const RESOLVE_MCP_REQUEST: &str = "ResolveMcpRequest";
    pub const POLL_MCP_AUTH: &str = "PollMcpAuth";
    pub const CANCEL_MCP_AUTH: &str = "CancelMcpAuth";
    pub const DISCONNECT_MCP_AUTH: &str = "DisconnectMcpAuth";
    pub const REFRESH_MCP_SERVERS: &str = "RefreshMcpServers";
}

/// Creating an organization also selects it on this device.
pub fn changes_sign_in(method: &str) -> bool {
    matches!(method, methods::SIGN_OUT | methods::SELECT_ORG | methods::CREATE_ORG | methods::COMPLETE_SIGN_IN)
}

pub fn local_only(method: &str) -> bool {
    if changes_sign_in(method) {
        return true;
    }
    matches!(
        method,
        methods::ACCESS_TOKEN
            | methods::VOICE_CLIENT_CODEX_V2
            | methods::STEP_UP
            | methods::GET_BACKGROUND_SETTINGS
            | methods::SET_BACKGROUND_SETTINGS
            | methods::QUIT_CHECK
            | methods::APP_QUITTING
            | methods::ADD_AGENT_API_KEY
            | methods::DELETE_ACCOUNT
            | methods::REVIEW_TEMPLATE
            | methods::NEW_PLUGIN
            | methods::SIGN_PLUGIN
            | methods::VERIFY_PLUGIN
            | methods::LIST_PLUGIN_TOOLS
            | methods::WATCH_PLUGIN_TOOLS
            | methods::CALL_PLUGIN_TOOL
            | methods::SERVE_PLUGIN_TOOLS
            | methods::PLUGIN_TOOL_RESULT
            | methods::PLUGIN_SEND
            | methods::CALL_PLUGIN_SERVICE
            | methods::PLUGIN_AGENTS
            | methods::WATCH_PLUGIN_CHANNEL
            | methods::PLUGIN_SIGNING_KEY
            | methods::LIST_TEMPLATES
            | methods::CREATE_TEMPLATE
            | methods::USE_TEMPLATE
            | methods::TEMPLATE_STATUS
            | methods::DELETE_TEMPLATE
            | methods::EXPORT_TEMPLATE
            | methods::IMPORT_TEMPLATE
            | methods::DECIDE_TEMPLATE
            | methods::CHECK_TEMPLATE_UPDATES
            | methods::UPDATE_TEMPLATE
            | methods::DESCRIBE_APP
            | methods::DESCRIBE_ELEMENTS
            | methods::LIST_THEMES
            | methods::GET_THEME
            | methods::CREATE_THEME
            | methods::UPDATE_THEME
            | methods::DELETE_THEME
            | methods::USE_THEME
            | methods::WATCH_THEMES
            | methods::SET_BUILTIN_PLUGINS
            | methods::POST_NOTIFICATION
            | methods::EXPORT_PLUGIN
            | methods::CLOUD_SET_REACH
            | methods::CLOUD_SESSION_SET_REACH
            | methods::UPSERT_MCP_SERVER
            | methods::SET_MCP_SERVER_ENABLED
            | methods::DELETE_MCP_SERVER
            | methods::START_MCP_AUTH
            | methods::POLL_MCP_AUTH
            | methods::CANCEL_MCP_AUTH
            | methods::DISCONNECT_MCP_AUTH
            | methods::REQUEST_MCP_CHANGE
            | methods::GET_MCP_REQUEST
    )
}

pub fn peer_refused(method: &str, params: &serde_json::Value) -> bool {
    if local_only(method) {
        return true;
    }
    match method {
        methods::INSTALL_PLUGIN => params.get("path").is_some_and(|path| !path.is_null()),
        _ => false,
    }
}

pub fn app_forward_only(method: &str, params: &serde_json::Value) -> bool {
    match method {
        methods::REVIEW_PLUGIN | methods::STAGE_PLUGIN_PACKAGE => true,
        methods::DECIDE_PLUGIN => params.get("allow").is_none_or(|allow| allow != &serde_json::Value::Bool(false)),
        methods::INSTALL_PLUGIN => params.get("upload").is_some_and(|upload| !upload.is_null()),
        _ => false,
    }
}

pub fn agent_allowed(method: &str) -> bool {
    matches!(
        method,
        methods::ENGINE_INFO
            | methods::LOCAL_DEVICE
            | methods::WATCH_DEVICES
            | methods::DEVICE_STATS
            | methods::WATCH_SPACES
            | methods::WATCH_AGENTS
            | methods::LIST_ROUTINES
            | methods::SAVE_ROUTINE
            | methods::DELETE_ROUTINE
            | methods::REQUEST_AGENT_CHANGE
            | methods::LIST_AGENT_REQUESTS
            | methods::LIST_INTEGRATIONS
            | methods::INTEGRATION_TOOLS
            | methods::INTEGRATION_CALL
            | methods::LIST_INTEGRATION_REQUESTS
            | methods::WATCH_CHATS
            | methods::WATCH_SESSIONS
            | methods::WATCH_DOC_MESSAGES
            | methods::LIST_HARNESSES
            | methods::LIST_MODELS
            | methods::LIST_AGENT_ACCOUNTS
            | methods::MUTATE
            | methods::QUEUE_MESSAGE
            | methods::QUEUE_COMMAND
            | methods::PUBLISH_VISUAL
            | methods::PUBLISH_IMAGE
            | methods::AWAIT_BACKGROUND
            | methods::REGISTER_DELEGATED_TASK
            | methods::UPDATE_DELEGATED_TASK
            | methods::NOTE_HANDED
            | methods::LIST_DELEGATED_TASKS
            | methods::RUN_COMMAND
            | methods::READ_COMMAND_OUTPUT
            | methods::STOP_COMMAND
            | methods::LIST_BACKGROUND_COMMANDS
            | methods::LIST_PLUGINS
            | methods::PLUGIN_STATUS
            | methods::NEW_PLUGIN
            | methods::INSTALL_PLUGIN
            | methods::CHECK_PLUGIN_UPDATES
            | methods::EXPORT_PLUGIN
            | methods::LIST_PLUGIN_TOOLS
            | methods::WATCH_PLUGIN_TOOLS
            | methods::CALL_PLUGIN_TOOL
            | methods::DESCRIBE_ELEMENTS
            | methods::LIST_TEMPLATES
            | methods::DESCRIBE_APP
            | methods::CREATE_TEMPLATE
            | methods::USE_TEMPLATE
            | methods::TEMPLATE_STATUS
            | methods::DELETE_TEMPLATE
            | methods::EXPORT_TEMPLATE
            | methods::IMPORT_TEMPLATE
            | methods::LIST_MCP_SERVERS
            | methods::REQUEST_MCP_CHANGE
            | methods::GET_MCP_REQUEST
            | methods::LIST_THEMES
            | methods::GET_THEME
            | methods::CREATE_THEME
            | methods::UPDATE_THEME
            | methods::DELETE_THEME
            | methods::USE_THEME
    )
}

pub mod capability_errors {
    pub const PULL_REQUESTS_CLI_UNAVAILABLE: &str = "pull_requests.cli_unavailable";
    pub const PULL_REQUESTS_AUTHENTICATION: &str = "pull_requests.authentication";
    pub const PULL_REQUESTS_RATE_LIMITED: &str = "pull_requests.rate_limited";
    pub const PULL_REQUESTS_TIMEOUT: &str = "pull_requests.timeout";
    pub const PULL_REQUESTS_DECODE: &str = "pull_requests.decode";
    pub const PULL_REQUESTS_COMMAND_FAILED: &str = "pull_requests.command_failed";
    pub const TOOL_OUTPUT_UNAVAILABLE: &str = "tool_output.unavailable";
    pub const TOOL_OUTPUT_NOT_FINISHED: &str = "tool_output.not_finished";
}

#[derive(Debug, thiserror::Error)]
pub enum RpcError {
    #[error("unknown method: {0}")]
    UnknownMethod(String),
    #[error("bad params: {0}")]
    BadParams(String),
    #[error("capability error: {0}")]
    Capability(String),
    #[error("{0}")]
    Failed(String),
    #[error("transport: {0}")]
    Transport(String),
    #[error("connection closed")]
    Closed,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClientFrame {
    pub id: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub method: Option<String>,
    #[serde(default, skip_serializing_if = "serde_json::Value::is_null")]
    pub params: serde_json::Value,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub cancel: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ServerFrame {
    pub id: u64,
    #[serde(
        default,
        deserialize_with = "present_value",
        skip_serializing_if = "Option::is_none"
    )]
    pub ok: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
    #[serde(default, deserialize_with = "present_value", skip_serializing_if = "Option::is_none")]
    pub item: Option<serde_json::Value>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub done: bool,
}

fn present_value<'de, D>(deserializer: D) -> Result<Option<serde_json::Value>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    serde_json::Value::deserialize(deserializer).map(Some)
}

pub enum RpcReply {
    Value(serde_json::Value),
    Stream(BoxStream<'static, serde_json::Value>),
}

impl RpcReply {
    pub fn value<T: Serialize>(value: &T) -> Result<Self, RpcError> {
        serde_json::to_value(value)
            .map(RpcReply::Value)
            .map_err(|e| RpcError::Failed(format!("serialize response: {e}")))
    }
}

#[async_trait]
pub trait RpcService: Send + Sync + 'static {
    async fn handle(&self, method: &str, params: serde_json::Value) -> Result<RpcReply, RpcError>;
}

pub fn parse_params<T: serde::de::DeserializeOwned>(
    params: serde_json::Value,
) -> Result<T, RpcError> {
    serde_json::from_value(params).map_err(|e| RpcError::BadParams(e.to_string()))
}

pub fn memory_client(service: Arc<dyn RpcService>) -> RpcClient {
    let (client_out, server_in) = tokio::sync::mpsc::channel::<String>(256);
    let (server_out, client_in) = tokio::sync::mpsc::channel::<String>(256);
    tokio::spawn(serve_connection(service, server_out, server_in));
    RpcClient::new(client_out, client_in)
}

#[cfg(test)]
mod tests {
    #[test]
    fn pr_methods_and_routines_have_separate_doc_comments() {
        let source = include_str!("lib.rs");
        for (comment, name) in [("/// PR care and read-only", "WATCH_PR_CARE"),
            ("/// Streams the routines", "WATCH_ROUTINES")] {
            let item = source.split_once(comment).unwrap().1.split_once("pub const ").unwrap().1;
            assert!(item.starts_with(name));
        }
    }

    use super::*;
    use futures::StreamExt;
    use std::sync::Mutex;

    struct TestService;

    struct CancelAwareService {
        dropped: Mutex<Option<tokio::sync::oneshot::Sender<()>>>,
    }

    struct DropSignal(Option<tokio::sync::oneshot::Sender<()>>);

    impl Drop for DropSignal {
        fn drop(&mut self) {
            if let Some(dropped) = self.0.take() {
                let _ = dropped.send(());
            }
        }
    }

    #[async_trait]
    impl RpcService for CancelAwareService {
        async fn handle(
            &self,
            method: &str,
            _params: serde_json::Value,
        ) -> Result<RpcReply, RpcError> {
            if !matches!(
                method,
                methods::WATCH_CHECKOUT_CHANGE_REQUEST | methods::WATCH_HARNESS_UPDATES | "Silent"
            ) {
                return Err(RpcError::UnknownMethod(method.into()));
            }
            let guard = DropSignal(self.dropped.lock().unwrap().take());
            let stream = futures::stream::unfold(guard, |guard| async move {
                let item = std::future::pending::<Option<(serde_json::Value, DropSignal)>>().await;
                drop(guard);
                item
            });
            if method == methods::WATCH_HARNESS_UPDATES {
                return Ok(RpcReply::Stream(
                    futures::stream::once(async { serde_json::json!([]) })
                        .chain(stream)
                        .boxed(),
                ));
            }
            Ok(RpcReply::Stream(stream.boxed()))
        }
    }

    #[async_trait]
    impl RpcService for TestService {
        async fn handle(
            &self,
            method: &str,
            params: serde_json::Value,
        ) -> Result<RpcReply, RpcError> {
            match method {
                "Echo" => Ok(RpcReply::Value(params)),
                "Limits" => Ok(RpcReply::Stream(futures::stream::iter([
                    serde_json::Value::Null,
                    serde_json::json!({"state": "asking"}),
                    serde_json::Value::Null,
                ]).boxed())),
                "Count" => {
                    let n = params.get("n").and_then(|v| v.as_u64()).unwrap_or(0);
                    Ok(RpcReply::Stream(
                        futures::stream::iter((0..n).map(|i| serde_json::json!(i))).boxed(),
                    ))
                }
                "Never" => Ok(RpcReply::Stream(futures::stream::pending().boxed())),
                "Boom" => Err(RpcError::Failed("boom".into())),
                "Capability" => Err(RpcError::Capability(
                    capability_errors::PULL_REQUESTS_AUTHENTICATION.into(),
                )),
                other => Err(RpcError::UnknownMethod(other.into())),
            }
        }
    }

    #[test]
    fn what_a_cloud_chat_reaches_is_set_by_this_devices_app_alone() {
        for method in [methods::CLOUD_SET_REACH, methods::CLOUD_SESSION_SET_REACH] {
            assert!(local_only(method), "{method}");
            assert!(peer_refused(method, &serde_json::Value::Null), "{method}");
            assert!(!agent_allowed(method), "{method}");
        }
    }

    #[test]
    fn managed_mcp_server_mutations_and_auth_are_local_only_and_never_agent_allowed() {
        for method in [
            methods::UPSERT_MCP_SERVER,
            methods::SET_MCP_SERVER_ENABLED,
            methods::DELETE_MCP_SERVER,
            methods::START_MCP_AUTH,
            methods::POLL_MCP_AUTH,
            methods::CANCEL_MCP_AUTH,
            methods::DISCONNECT_MCP_AUTH,
        ] {
            assert!(local_only(method), "{method}");
            assert!(peer_refused(method, &serde_json::Value::Null), "{method}");
            assert!(!agent_allowed(method), "{method}");
        }
        for method in [methods::WATCH_MCP_SERVERS, methods::REFRESH_MCP_SERVERS] {
            assert!(!local_only(method), "{method}");
            assert!(!agent_allowed(method), "{method}");
        }
        assert!(!local_only(methods::LIST_MCP_SERVERS));
        assert!(agent_allowed(methods::LIST_MCP_SERVERS));
        for method in [methods::REQUEST_MCP_CHANGE, methods::GET_MCP_REQUEST] {
            assert!(local_only(method), "{method}");
            assert!(agent_allowed(method), "{method}");
        }
        // The person answers from any of their own devices: the engine that
        // holds the request lets only them through (`peer_gate`).
        assert!(!local_only(methods::RESOLVE_MCP_REQUEST));
        assert!(!peer_refused(methods::RESOLVE_MCP_REQUEST, &serde_json::Value::Null));
        assert!(!agent_allowed(methods::RESOLVE_MCP_REQUEST));
    }

    #[test]
    fn plugin_methods_are_local_only_but_managing_delivering_and_serving() {
        for method in [
            methods::NEW_PLUGIN,
            methods::SIGN_PLUGIN,
            methods::VERIFY_PLUGIN,
            methods::LIST_PLUGIN_TOOLS,
            methods::WATCH_PLUGIN_TOOLS,
            methods::CALL_PLUGIN_TOOL,
            methods::SERVE_PLUGIN_TOOLS,
            methods::PLUGIN_TOOL_RESULT,
            methods::PLUGIN_SEND,
            methods::CALL_PLUGIN_SERVICE,
            methods::WATCH_PLUGIN_CHANNEL,
            methods::PLUGIN_SIGNING_KEY,
            methods::LIST_TEMPLATES,
            methods::CREATE_TEMPLATE,
            methods::USE_TEMPLATE,
            methods::TEMPLATE_STATUS,
            methods::DELETE_TEMPLATE,
            methods::EXPORT_TEMPLATE,
            methods::IMPORT_TEMPLATE,
            methods::DECIDE_TEMPLATE,
            methods::CHECK_TEMPLATE_UPDATES,
            methods::UPDATE_TEMPLATE,
            methods::DESCRIBE_APP,
            methods::LIST_THEMES,
            methods::GET_THEME,
            methods::CREATE_THEME,
            methods::UPDATE_THEME,
            methods::DELETE_THEME,
            methods::USE_THEME,
            methods::WATCH_THEMES,
        ] {
            assert!(local_only(method), "{method}");
        }
        assert!(!local_only(methods::PLUGIN_DELIVER));
        assert!(!local_only(methods::SERVE_PLUGIN_CALL));
        assert!(local_only(methods::PLUGIN_AGENTS));
        assert!(!local_only(methods::SERVE_PLUGIN_AGENTS));
        assert!(!agent_allowed(methods::PLUGIN_AGENTS) && !agent_allowed(methods::SERVE_PLUGIN_AGENTS));
        for method in [
            methods::LIST_PLUGINS,
            methods::WATCH_PLUGINS,
            methods::DECIDE_PLUGIN,
            methods::SET_PLUGIN_OFF,
            methods::REMOVE_PLUGIN,
            methods::INSTALL_PLUGIN,
            methods::STAGE_PLUGIN_PACKAGE,
            methods::REVIEW_PLUGIN,
            methods::CHECK_PLUGIN_UPDATES,
            methods::UPDATE_PLUGIN,
            methods::PLUGIN_STATUS,
        ] {
            assert!(!local_only(method), "{method}");
        }
    }

    #[tokio::test]
    async fn memory_call_stream_and_error() {
        let client = memory_client(Arc::new(TestService));

        let echoed = client
            .call("Echo", serde_json::json!({"x": 1}))
            .await
            .unwrap();
        assert_eq!(echoed, serde_json::json!({"x": 1}));

        let mut items = client
            .subscribe("Count", serde_json::json!({"n": 3}))
            .await
            .unwrap();
        let mut seen = Vec::new();
        while let Some(v) = items.recv().await {
            seen.push(v);
        }
        assert_eq!(
            seen,
            vec![
                serde_json::json!(0),
                serde_json::json!(1),
                serde_json::json!(2)
            ]
        );

        let err = client
            .call("Boom", serde_json::Value::Null)
            .await
            .unwrap_err();
        assert!(matches!(err, RpcError::Failed(m) if m == "boom"));

        let err = client
            .call("Capability", serde_json::Value::Null)
            .await
            .unwrap_err();
        assert!(matches!(
            err,
            RpcError::Capability(code)
                if code == capability_errors::PULL_REQUESTS_AUTHENTICATION
        ));
    }

    #[tokio::test]
    async fn an_empty_snapshot_is_an_item_even_when_it_clears_a_previous_limit() {
        let client = memory_client(Arc::new(TestService));
        let mut items = client.subscribe_checked("Limits", serde_json::Value::Null).await.unwrap();
        assert_eq!(items.recv().await, Some(serde_json::Value::Null));
        assert_eq!(items.recv().await, Some(serde_json::json!({"state": "asking"})));
        assert_eq!(items.recv().await, Some(serde_json::Value::Null));
        assert_eq!(items.recv().await, None);
    }

    #[tokio::test]
    async fn checked_stream_acknowledges_support_and_preserves_unknown_method() {
        let client = memory_client(Arc::new(TestService));

        let mut items = client
            .subscribe_checked("Count", serde_json::json!({"n": 1}))
            .await
            .unwrap();
        assert_eq!(items.recv().await, Some(serde_json::json!(0)));
        assert_eq!(items.recv().await, None);

        let error = match client
            .subscribe_checked("FutureStream", serde_json::Value::Null)
            .await
        {
            Ok(_) => panic!("old service must reject unknown stream"),
            Err(error) => error,
        };
        assert!(matches!(error, RpcError::UnknownMethod(method) if method == "FutureStream"));
    }

    #[tokio::test]
    async fn dropping_checked_subscription_cancels_pending_server_stream() {
        let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel();
        let client = memory_client(Arc::new(CancelAwareService {
            dropped: Mutex::new(Some(dropped_tx)),
        }));
        let stream = client
            .subscribe_checked(
                methods::WATCH_CHECKOUT_CHANGE_REQUEST,
                serde_json::Value::Null,
            )
            .await
            .unwrap();

        drop(stream);

        tokio::time::timeout(std::time::Duration::from_secs(1), dropped_rx)
            .await
            .expect("server stream cancelled")
            .expect("drop signal");
    }

    #[tokio::test]
    async fn scoped_subscription_returns_before_first_item_and_cancels_silence() {
        let (dropped_tx, dropped_rx) = tokio::sync::oneshot::channel();
        let service = Arc::new(CancelAwareService {
            dropped: Mutex::new(Some(dropped_tx)),
        });
        let client = memory_client(service.clone());
        let stream = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.subscribe_scoped("Silent", serde_json::Value::Null),
        )
        .await
        .unwrap()
        .unwrap();
        while service.dropped.lock().unwrap().is_some() {
            tokio::task::yield_now().await;
        }
        drop(stream);
        tokio::time::timeout(std::time::Duration::from_secs(1), dropped_rx)
            .await
            .unwrap()
            .unwrap();
    }

    #[tokio::test]
    async fn dropping_one_device_update_watch_preserves_the_other() {
        let (first_tx, first_rx) = tokio::sync::oneshot::channel();
        let (second_tx, mut second_rx) = tokio::sync::oneshot::channel();
        let first = memory_client(Arc::new(CancelAwareService {
            dropped: Mutex::new(Some(first_tx)),
        }));
        let second = memory_client(Arc::new(CancelAwareService {
            dropped: Mutex::new(Some(second_tx)),
        }));
        let first_watch = first
            .subscribe_checked(methods::WATCH_HARNESS_UPDATES, serde_json::Value::Null)
            .await
            .unwrap();
        let second_watch = second
            .subscribe_checked(methods::WATCH_HARNESS_UPDATES, serde_json::Value::Null)
            .await
            .unwrap();

        drop(first_watch);
        tokio::time::timeout(std::time::Duration::from_secs(1), first_rx)
            .await
            .expect("first device's quiet stream cancelled")
            .expect("first drop signal");
        assert!(matches!(
            second_rx.try_recv(),
            Err(tokio::sync::oneshot::error::TryRecvError::Empty)
        ));

        drop(second_watch);
        tokio::time::timeout(std::time::Duration::from_secs(1), second_rx)
            .await
            .expect("second device's quiet stream cancelled")
            .expect("second drop signal");
    }

    #[tokio::test]
    async fn unary_null_reply_resolves_the_call() {
        let client = memory_client(Arc::new(TestService));
        let reply = tokio::time::timeout(
            std::time::Duration::from_secs(1),
            client.call("Echo", serde_json::Value::Null),
        )
        .await
        .expect("a null reply is a reply")
        .unwrap();
        assert_eq!(reply, serde_json::Value::Null);
        let frame: ServerFrame = serde_json::from_str(r#"{"id":1,"ok":null}"#).unwrap();
        assert_eq!(frame.ok, Some(serde_json::Value::Null));
        let frame: ServerFrame = serde_json::from_str(r#"{"id":1,"done":true}"#).unwrap();
        assert_eq!(frame.ok, None);
    }

    async fn serve_test(token: &str) -> u16 {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(serve_ws_listener(
            listener,
            Arc::new(TestService),
            token.to_string(),
        ));
        port
    }

    #[tokio::test]
    async fn websocket_round_trip() {
        let token = ipc_auth::generate_token().unwrap();
        let port = serve_test(&token).await;

        let client = connect_ws(&format!("ws://127.0.0.1:{port}"), Some(&token))
            .await
            .unwrap();
        let echoed = client
            .call("Echo", serde_json::json!("hello"))
            .await
            .unwrap();
        assert_eq!(echoed, serde_json::json!("hello"));

        let mut items = client
            .subscribe("Count", serde_json::json!({"n": 2}))
            .await
            .unwrap();
        assert_eq!(items.recv().await, Some(serde_json::json!(0)));
        assert_eq!(items.recv().await, Some(serde_json::json!(1)));
        assert_eq!(items.recv().await, None);
    }

    #[tokio::test]
    async fn websocket_carries_messages_past_the_default_frame_cap() {
        let token = ipc_auth::generate_token().unwrap();
        let port = serve_test(&token).await;
        let big = "é".repeat(9_500_000);

        let client = connect_ws(&format!("ws://127.0.0.1:{port}"), Some(&token))
            .await
            .unwrap();
        let echoed = client.call("Echo", serde_json::json!(big)).await.unwrap();
        assert_eq!(echoed.as_str().map(str::len), Some(big.len()));
        assert_eq!(client.close_reason(), None);

        use futures::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};
        let mut req = format!("ws://127.0.0.1:{port}")
            .into_client_request()
            .unwrap();
        req.headers_mut()
            .insert("authorization", format!("Bearer {token}").parse().unwrap());
        let (mut legacy, _) = tokio_tungstenite::connect_async(req).await.unwrap();
        let request = serde_json::to_string(&ClientFrame {
            id: 1,
            method: Some("Echo".into()),
            params: serde_json::json!(big),
            cancel: false,
        })
        .unwrap();
        assert!(request.len() > 16 << 20);
        legacy.send(Message::Text(request)).await.unwrap();
        let reply = loop {
            match legacy.next().await.unwrap().unwrap() {
                Message::Text(text) => break text,
                _ => continue,
            }
        };
        let frame: ServerFrame = serde_json::from_str(&reply).unwrap();
        assert_eq!(
            frame.ok.and_then(|v| v.as_str().map(str::len)),
            Some(big.len())
        );
    }

    async fn handshake_status(port: u16, headers: &[(&str, &str)]) -> Option<u16> {
        use tokio_tungstenite::tungstenite::client::IntoClientRequest;
        let mut req = format!("ws://127.0.0.1:{port}")
            .into_client_request()
            .unwrap();
        for (name, value) in headers {
            req.headers_mut().insert(
                tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(name.as_bytes())
                    .unwrap(),
                value.parse().unwrap(),
            );
        }
        match tokio_tungstenite::connect_async(req).await {
            Ok(_) => None,
            Err(tokio_tungstenite::tungstenite::Error::Http(response)) => {
                Some(response.status().as_u16())
            }
            Err(other) => panic!("unexpected handshake failure: {other}"),
        }
    }

    #[tokio::test]
    async fn handshake_with_origin_header_is_rejected() {
        let token = ipc_auth::generate_token().unwrap();
        let port = serve_test(&token).await;
        let bearer = format!("Bearer {token}");

        assert_eq!(
            handshake_status(
                port,
                &[
                    ("origin", "https://evil.example"),
                    ("authorization", &bearer)
                ]
            )
            .await,
            Some(403),
            "handshake carrying an Origin header must be rejected"
        );

        let client = connect_ws(&format!("ws://127.0.0.1:{port}"), Some(&token))
            .await
            .unwrap();
        let echoed = client.call("Echo", serde_json::json!("ok")).await.unwrap();
        assert_eq!(echoed, serde_json::json!("ok"));
    }

    struct WhoAsked;
    #[async_trait]
    impl RpcService for WhoAsked {
        async fn handle(&self, _method: &str, _params: serde_json::Value) -> Result<RpcReply, RpcError> {
            Ok(RpcReply::Value(serde_json::json!(format!("{:?}", crate::caller()))))
        }
    }

    #[tokio::test]
    async fn the_agent_token_refuses_everything_that_grants_power() {
        let tokens = ipc_auth::IpcTokens::generate().unwrap();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(serve_ws_listener_scoped(listener, Arc::new(WhoAsked), tokens.clone()));
        let url = format!("ws://127.0.0.1:{port}");

        let agent = connect_ws(&url, Some(&tokens.agent)).await.unwrap();
        for method in [
            methods::DECIDE_PLUGIN,
            methods::REVIEW_PLUGIN,
            methods::STAGE_PLUGIN_PACKAGE,
            methods::SIGN_PLUGIN,
            methods::PLUGIN_SIGNING_KEY,
            methods::DECIDE_TEMPLATE,
            methods::REVIEW_TEMPLATE,
            methods::UPDATE_PLUGIN,
            methods::UPDATE_TEMPLATE,
            methods::APPLY_UPDATE,
            methods::ACCESS_TOKEN,
            methods::STEP_UP,
            methods::DELETE_ACCOUNT,
            methods::SIGN_IN,
            methods::COMPLETE_SIGN_IN,
            methods::SIGN_OUT,
            methods::SET_PLUGIN_OFF,
            methods::REMOVE_PLUGIN,
            methods::SET_BUILTIN_PLUGINS,
            methods::OPEN_TERMINAL,
            methods::WRITE_TERMINAL,
            methods::WRITE_WORKSPACE_FILE,
            methods::WATCH_THEMES,
            methods::READ_TOOL_OUTPUT,
        ] {
            assert!(!agent_allowed(method), "{method}");
            match agent.call(method, serde_json::json!({})).await {
                Err(RpcError::Failed(message)) => assert!(message.contains("isn't open to agents"), "{method}: {message}"),
                other => panic!("an agent reached {method}: {other:?}"),
            }
        }
        let asked = agent.call(methods::LIST_PLUGINS, serde_json::json!({})).await.unwrap();
        assert!(asked.as_str().unwrap().starts_with("Agent"), "{asked}");
        let asked = agent.call(methods::EXPORT_PLUGIN, serde_json::json!({})).await.unwrap();
        assert!(asked.as_str().unwrap().starts_with("Agent"), "{asked}");
        let asked = agent
            .call(methods::RUN_COMMAND, serde_json::json!({}))
            .await
            .unwrap();
        assert!(asked.as_str().unwrap().starts_with("Agent"), "{asked}");
        for method in [methods::LIST_THEMES, methods::GET_THEME, methods::CREATE_THEME, methods::UPDATE_THEME, methods::DELETE_THEME, methods::USE_THEME] {
            assert!(agent_allowed(method), "{method}");
            let asked = agent.call(method, serde_json::json!({})).await.unwrap();
            assert!(asked.as_str().unwrap().starts_with("Agent"), "{method}: {asked}");
        }

        let app = connect_ws(&url, Some(&tokens.full)).await.unwrap();
        for method in [methods::DECIDE_PLUGIN, methods::ACCESS_TOKEN] {
            let asked = app.call(method, serde_json::json!({})).await.unwrap();
            assert_eq!(asked, serde_json::json!("Local"), "{method}");
        }
    }

    #[test]
    fn peers_may_review_allow_and_install_but_not_sign_or_name_a_path() {
        let hash = "ab".repeat(32);
        assert!(!peer_refused(methods::DECIDE_PLUGIN, &serde_json::json!({"id": "x", "allow": true, "hash": hash, "review": "r"})));
        assert!(!peer_refused(methods::DECIDE_PLUGIN, &serde_json::json!({"id": "x", "allow": false})));
        assert!(!peer_refused(methods::REVIEW_PLUGIN, &serde_json::json!({"id": "x", "hash": hash})));
        assert!(!peer_refused(methods::STAGE_PLUGIN_PACKAGE, &serde_json::json!({"data": ""})));
        assert!(!peer_refused(methods::INSTALL_PLUGIN, &serde_json::json!({"upload": "u"})));
        assert!(peer_refused(methods::INSTALL_PLUGIN, &serde_json::json!({"path": "/x"})));
        assert!(!peer_refused(methods::INSTALL_PLUGIN, &serde_json::json!({"url": "https://x", "path": null})));
        assert!(peer_refused(methods::REVIEW_TEMPLATE, &serde_json::json!({})));
        assert!(peer_refused(methods::SIGN_PLUGIN, &serde_json::json!({})));
        assert!(peer_refused(methods::DELETE_ACCOUNT, &serde_json::json!({})));
    }

    #[test]
    fn approvals_and_files_go_to_another_device_only_from_the_app() {
        for (method, params) in [
            (methods::REVIEW_PLUGIN, serde_json::json!({})),
            (methods::STAGE_PLUGIN_PACKAGE, serde_json::json!({})),
            (methods::DECIDE_PLUGIN, serde_json::json!({"allow": true})),
            (methods::DECIDE_PLUGIN, serde_json::json!({"allow": "yes"})),
            (methods::INSTALL_PLUGIN, serde_json::json!({"upload": "u"})),
        ] {
            assert!(app_forward_only(method, &params), "{method} {params}");
            assert!(!agent_allowed(method) || method == methods::INSTALL_PLUGIN, "{method}");
        }
        assert!(!app_forward_only(methods::DECIDE_PLUGIN, &serde_json::json!({"allow": false})));
        assert!(!app_forward_only(methods::INSTALL_PLUGIN, &serde_json::json!({"url": "https://x"})));
        assert!(!app_forward_only(methods::LIST_PLUGINS, &serde_json::json!({})));
    }

    #[tokio::test]
    async fn handshake_requires_the_engine_bearer() {
        let token = ipc_auth::generate_token().unwrap();
        let port = serve_test(&token).await;

        assert_eq!(handshake_status(port, &[]).await, Some(401));
        let wrong = format!("Bearer {}", ipc_auth::generate_token().unwrap());
        assert_eq!(
            handshake_status(port, &[("authorization", &wrong)]).await,
            Some(401)
        );
        assert_eq!(
            handshake_status(port, &[("authorization", &token)]).await,
            Some(401),
            "the Bearer scheme is required"
        );
        let url = format!("ws://127.0.0.1:{port}");
        assert!(connect_ws(&url, None).await.is_err());
        let error = match connect_ws(&url, Some("not-the-token")).await {
            Ok(_) => panic!("a wrong token must not be served"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("401"), "{error}");

        let right = format!("Bearer {token}");
        assert_eq!(
            handshake_status(port, &[("authorization", &right)]).await,
            None
        );
        let client = connect_ws(&url, Some(&token)).await.unwrap();
        assert_eq!(
            client.call("Echo", serde_json::json!(7)).await.unwrap(),
            serde_json::json!(7)
        );
    }

    #[tokio::test]
    async fn connect_ipc_reads_the_published_token_at_dial_time() {
        let dir = tempfile::tempdir().unwrap();
        let first = ipc_auth::issue_token(dir.path()).unwrap();
        let first_port = serve_test(&first).await;
        let client = connect_ipc(first_port, Some(dir.path())).await.unwrap();
        assert_eq!(
            client.call("Echo", serde_json::json!(1)).await.unwrap(),
            serde_json::json!(1)
        );

        let second = ipc_auth::issue_token(dir.path()).unwrap();
        let second_port = serve_test(&second).await;
        let client = connect_ipc(second_port, Some(dir.path())).await.unwrap();
        assert_eq!(
            client.call("Echo", serde_json::json!(2)).await.unwrap(),
            serde_json::json!(2)
        );

        let stale = tempfile::tempdir().unwrap();
        ipc_auth::write_token(&ipc_auth::token_path(stale.path()), &first).unwrap();
        let error = match connect_ipc(second_port, Some(stale.path())).await {
            Ok(_) => panic!("a rotated token must not be served"),
            Err(error) => error.to_string(),
        };
        assert!(error.contains("rejected"), "{error}");
    }

    #[tokio::test]
    async fn dropping_stream_receiver_cancels_server_side() {
        let client = memory_client(Arc::new(TestService));
        let items = client
            .subscribe("Never", serde_json::Value::Null)
            .await
            .unwrap();
        drop(items);
        let echoed = client.call("Echo", serde_json::json!(2)).await.unwrap();
        assert_eq!(echoed, serde_json::json!(2));
    }
}
