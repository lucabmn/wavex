import { invoke, invokeLocal, listenLocal as listen } from "./lib/transport";
import { nativeWindow, windowLabel } from "./lib/native";
import { ask, message } from "./lib/native";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { ProjectRail } from "./chrome/ProjectRail";
import type { SessionListProps } from "./chrome/SessionList";
import { ApprovalToasts } from "./chrome/ApprovalToasts";
import { WhatsNewDialog } from "./chrome/WhatsNewDialog";
import { HostProjectDialog } from "./chrome/HostProjectDialog";
import { getConnectSnapshot, onHostResynced, refreshConnect } from "./lib/connect";
import type { HostId } from "./lib/host";
import { TitleBar } from "./chrome/TitleBar";
import { MenuBar } from "./chrome/MenuBar";
import { FilePicker } from "./chrome/FilePicker";
import { SymbolPicker } from "./chrome/SymbolPicker";
import { UsageFooter } from "./chrome/UsageFooter";
import { useInboxUnseen } from "./hooks/useInboxUnseen";
import { useProjectBranches } from "./hooks/useProjectBranches";
import { useProjectDiffStats } from "./hooks/useProjectDiffStats";
import { loadProjectRailOpen, saveProjectRailOpen } from "./lib/appearance";
import { HAS_NATIVE_GLASS, IS_MAC } from "./lib/platform";
import {
  applyUiScale,
  loadUiScale,
  saveUiScale,
  UI_SCALE_DEFAULT,
  uiScaleCommand,
  zoomInUiScale,
  zoomOutUiScale,
} from "./lib/uiScale";
import { runUpdateFlow } from "./lib/updates/updater";
import { displayAttachments, prepareAttachments } from "./lib/attachments";
import {
  basename,
  notifyGitChanged,
  pickFolder,
  readTextFile,
  restoreSessionCheckout,
  writeTextFile,
  type GitHistoryCommit,
} from "./lib/fs";
import {
  invalidateProjectFiles,
  prefetchProjectFiles,
  rememberOpenedFile,
  resolveOpenablePath,
} from "./lib/files/fileIndex";
import { sameSettings, setsEqual } from "./lib/equality";
import { createStreamPump } from "./lib/harness/flush";
import {
  dropOpenFiles,
  nudgeOpenEditors,
  nudgeWorkspace,
  trackSessionEdits,
} from "./lib/workspace/workspaceEffects";
import { lastUserBlockId, userTurnCards, withHarnessChoice } from "./lib/sessions/sessionChoice";
import {
  isBlankSession,
  isBlankWorkspaceTab,
  openSessionIds,
  titleTabsEqual,
  toTitleTab,
  type TitleTab,
} from "./lib/workspace/titleTab";
import {
  closeLeaf,
  findSurfacePane,
  firstLeafId,
  focusedFileTab,
  isolateTerminalPanes,
  isCommitTab,
  isFilesystemTab,
  leaf,
  leafIds,
  movePane,
  neighborLeafId,
  newFileTab,
  newPlanTab,
  newSubagentTab,
  newReferencesTab,
  newTab,
  newTerminalFile,
  newTerminalWorkspaceTab,
  nextTerminalTitle,
  openChangesTab,
  openCommitTab,
  openEditorTab,
  openTerminalTab,
  removePane,
  replaceLeafId,
  setSplitRatio,
  siblingLeafId,
  splitPane,
  surfacePanes,
  updateTerminalTab,
  withSurfacePanes,
  type FilePaneTab,
  type FocusDir,
  type PaneEdge,
  type SplitDir,
  type WorkspaceTab,
} from "./lib/workspace/layout";
import { releaseNotesForVersion } from "./lib/updates/releaseNotes";
import { orderByIds } from "./lib/reorder";
import {
  addTerminalToDock,
  applyDockGridStyle,
  clampDocksToViewport,
  closeTerminalInDock,
  createProjectDock,
  findProjectDock,
  loadDockSide,
  mapProjectDock,
  nextDockTerminalTitle,
  patchProjectDocks,
  reorderDockTerminals,
  saveDockSide,
  selectDockTerminal,
  withDockBrowser,
  withDockOpen,
  withDockSide,
  withDockSize,
  withDockSurface,
  type DockSide,
  type DockSurface,
  type ProjectDock,
} from "./lib/workspace/projectDock";
import { setFocusedEditorPath } from "./lib/workspace/focusedFile";
import type { BrowserHistory } from "./lib/workspace/browserHistory";
import {
  applyGroupedReorder,
  insertTabBesideActive,
  removeTabFromGroup,
  tabGroupProject,
} from "./lib/workspace/tabGroups";
import { type WindowTransferPayload } from "./lib/windowTransfer";
import { confirmCloseTerminal, confirmCloseTerminals } from "./lib/terminal/terminalClose";
import { listRunningTerminals, type TerminalMetaPatch } from "./lib/terminal/terminalTab";
import {
  applyHarnessEvent,
  appendUser,
  appendSteerUser,
  bindHarnessSession,
  cancelHarnessTurn,
  canSteerHarness,
  forgetHarnessSession,
  generateHarnessTitle,
  harnessErrorMessage,
  isLiveHarness,
  probeHarnessAvailability,
  refreshHarnessCatalogs,
  registerBuiltinHarnesses,
  respondHarnessApproval,
  respondHarnessQuestion,
  sendHarnessTurn,
  steerHarnessTurn,
  startHarnessBridge,
  cancelPendingApprovals,
  stopStreaming,
  pickTextHarness,
  type ApprovalDecision,
  type HarnessEvent,
  type UserQuestionReply,
} from "./lib/harness";
import {
  appendPreparingHandoff,
  buildDeterministicHandoff,
  buildHandoffComposerCard,
  chooseHandoffBrief,
  completeHandoff,
  consumeHandoff,
  HANDOFF_TITLE,
  handoffTurnCard,
  isPreparingHandoff,
  pendingHandoff,
  planComposerSwitch,
  sessionChildHarnesses,
  sessionThroughTurn,
  shouldAskOutgoingAgent,
  userMessagesAfterHandoff,
  wrapHandoffPrompt,
  type HandoffComposerCard,
} from "./lib/handoff";
import { forgetOutgoingHandoff, requestOutgoingHandoff } from "./lib/handoffTurn";
import {
  beginSessionTurn,
  keepSessionChanges,
  notifyReviewChanged,
  syncSessionCheckpoint,
} from "./lib/checkpoint";
import { nudgeWatchedFiles } from "./lib/files/fileWatch";
import { type EditorNavigationTarget, type OpenFileFn } from "./lib/search";
import {
  codeNavigationBack,
  codeNavigationForward,
  EMPTY_CODE_NAVIGATION,
  pruneCodeNavigation,
  pushCodeLocation,
  type CodeLocation,
  type CodeNavigationHistory,
} from "./lib/editor/codeNavigation";
import type { LspWorkspaceCommands } from "./lib/editor/editorLsp";
import type { LspWorkspaceEdit } from "./lib/lsp/types";
import { planRename } from "./lib/lsp/rename";
import {
  mergeModelSettings,
  enabledModelsFor,
  preferredModelSettings,
  resolveModel,
  saveLastModelSettings,
} from "./lib/models";
import {
  assessQuota,
  availableQuotaFallbacks,
  confirmQuotaFallback,
  quotaNeedsFallback,
  type QuotaFallbackCandidate,
} from "./lib/quotaRouting";
import { fetchClaudePlanLimits, fetchCodexPlanLimits } from "./lib/usage/planLimitsFetch";
import { planTitle } from "./lib/plan";
import { displayPath, isEqualOrInside, pathKey, projectName, rebasePath } from "./lib/paths";
import { removeProjectData } from "./lib/project/projectData";
import {
  archiveProject,
  forgetProject,
  lastProjectPath,
  loadRecents,
  looksLikeProject,
  normalizeProjectPath,
  rememberProject,
  sameProjectPath,
} from "./lib/recents";
import {
  applyPlaceSessionOnPane,
  filterTabsForProject,
  planWorkspaceTabClose,
  workspaceTabCwd,
} from "./lib/workspace/workspaceTabGroups";
import { deckTabsForActive } from "./lib/workspace/projectDeck";
import { planProjectSwitch } from "./lib/workspace/projectSwitch";
import { runSessionRemoval } from "./lib/sessions/sessionRemoval";
import {
  HARNESS_LABEL,
  HARNESS_TITLE,
  canReplaceSessionTitle,
  findBlockDeep,
  formatSessionTitle,
  sessionNeedsInput,
  newDefaultSession,
  newSession,
  sessionDisplayTitle,
  sessionHostId,
  sessionWorkCwd,
  titleFromPrompt,
  type Attachment,
  type Block,
  type HarnessId,
  type RuntimeMode,
  type SecondOpinionMeta,
  type Session,
} from "./lib/session";
import {
  deleteSession,
  getSession,
  listSessionsByProject,
  persistFingerprint,
  replaceInFlightSessions,
  saveWorkspaceSnapshot,
  setSessionArchived,
  setSessionPinned,
  shouldPersistSession,
  upsertSession,
  type SessionSummary,
} from "./lib/sessions/sessionStore";
import { syncDockBadge } from "./lib/dockBadge";
import { liveAgentsFromSessions } from "./lib/liveAgents";
import { CommandPalette } from "./chrome/CommandPalette";
import type { CommandId } from "./lib/commands";
import {
  EMPTY_QUEUES,
  canDispatchQueuedHead,
  enqueuePrompt,
  isEditingQueuedHead,
  pruneQueues,
  queuedFor,
  queuedHead,
  queuedPromptForSubmit,
  removeQueuedPrompt,
  shouldQueuePrompt,
  type PromptQueues,
  updateQueuedPrompt,
} from "./lib/promptQueue";
import {
  ACTIVITY_STOP_SESSION,
  MENU_BAR_ANSWER_APPROVAL,
  MENU_BAR_FOCUS_SESSION,
  publishMenuBarAgents,
  type MenuBarApprovalAnswer,
} from "./lib/menuBar";
import { hiddenApprovalNotices } from "./lib/approvalToast";
import { nextUnseenFinishedSessions } from "./lib/sessions/sessionDone";
import { playCue } from "./lib/sounds";
import {
  deferUnhandledEscape,
  focusedBusyAgentSessionId,
  shouldStopFocusedTurnOnEscape,
  tabCommand,
} from "./lib/workspace/tabKeys";
import {
  canTabVisitBack,
  canTabVisitForward,
  emptyTabVisitHistory,
  pruneTabVisitHistory,
  recordTabVisit,
  tabVisitBack,
  tabVisitForward,
  type TabVisitHistory,
} from "./lib/workspace/tabVisitHistory";
import { preparePrompt } from "./lib/promptPreparation";
import { warmPiSkills } from "./lib/skills";
import { piSkillContextForSession } from "./lib/sessions/sessionSkills";
import { ADD_NOTE_TO_CHAT_EVENT, composeNoteMessage, type NoteComposerCard } from "./lib/notes";
import {
  SECOND_OPINION_TITLE,
  buildSecondOpinionCard,
  buildSecondOpinionPrompt,
  harnessForTurn,
  turnEditedFiles,
  turnReport,
  turnUserRequest,
} from "./lib/secondOpinion";
import { PaneTree } from "./surfaces/PaneTree";
import { RaceCompare } from "./surfaces/RaceCompare";
import {
  newRaceGroup,
  raceProgressLabels,
  raceSessionTitle,
  type RaceRunnerChoice,
} from "./lib/race/race";
import {
  closeRaceView,
  getRaceViewSnapshot,
  getRacesSnapshot,
  pruneRaces,
  startRaceGroup,
  subscribeRaces,
  viewRaceOfSession,
} from "./lib/race/raceStore";
import { DockPanel, type DockProject } from "./surfaces/DockPanel";
import { SearchView } from "./surfaces/SearchView";
import { SettingsView } from "./surfaces/SettingsView";
import { ActivityView } from "./surfaces/ActivityView";
import { OnboardingView } from "./surfaces/OnboardingView";
import { UsageView } from "./surfaces/UsageView";
import { InboxView } from "./surfaces/InboxView";
import { NotesView } from "./surfaces/NotesView";
import { AutomationsView } from "./surfaces/AutomationsView";
import {
  startAutomationScheduler,
  stopAutomationScheduler,
} from "./lib/automations/automationStore";
import { inboxComposerCard, type InboxComposerCard, type InboxItem } from "./lib/inbox/githubTasks";
import {
  loadDiffViewer,
  loadFollowUpBehavior,
  loadLiveAgentsEnabled,
  loadNotesEnabled,
  loadSettingsSection,
  saveSettingsSection,
  subscribeLiveAgentsEnabled,
  subscribeNotesEnabled,
  type SettingsSectionId,
} from "./lib/settings";
import { handleEditorFindKey, openFindInActiveEditor } from "./lib/editor/editorSearch";

import {
  mergeHistorySummary,
  mergeProjectHistorySummary,
  replaceProjectHistory,
  historyWithLiveSessions,
  summaryFromSession,
} from "./lib/sessions/sessionHistory";
import {
  CONTINUE_PROMPT,
  canAutoContinue,
  inFlightRefs,
  inFlightSessions,
  inFlightSnapshotKey,
  shouldWriteInFlightSnapshot,
} from "./lib/inFlight";
import { collectWorkspaceSnapshot, workspaceSnapshotKey } from "./lib/workspace/workspaceSnapshot";
import { otherAppMode, type AppMode } from "./lib/workspace/appMode";
import { isOnboarded, markOnboarded } from "./lib/onboarding";
import { WorkView } from "./surfaces/WorkView";
import { requestWorkChatCommand, type WorkChatCommand } from "./lib/sessions/workChats";
import { getWorkChatState } from "./lib/sessions/workChatStore";
import type { InstalledUpdate } from "./lib/updates/updateNotice";
import { listenProfileSwitch, loadProfiles, switchProfile } from "./lib/profiles/profileStore";
import { findProfile, type Profile } from "./lib/profiles/profile";
import { ProfileSwitchOverlay } from "./chrome/ProfileSwitchOverlay";
import { ProfileSwitchConfirm } from "./chrome/ProfileSwitchConfirm";
import {
  beginProfileSwitch,
  bindResumedSessions,
  hasInFlightSessions,
  hideCurrentWindow,
  closeCurrentWindow,
  isAppQuitting,
  isProfileSwitching,
  persistLiveTranscripts,
  persistQuitState,
  reapWindowRuntime,
  setQuitWorkspace,
  type ResumedWorkspace,
} from "./lib/appLifecycle";

/** Native sheet. `window.confirm` is swallowed when a macOS menu accelerator fires. */
function confirmDiscardUnsaved(message: string): Promise<boolean> {
  return ask(message, { title: "wavex", kind: "warning" });
}

async function quotaFallbackForSession(
  session: Session,
  hostId: HostId,
): Promise<{ risk: "warning" | "reached"; candidates: QuotaFallbackCandidate[] } | null> {
  if (session.harness !== "claude" && session.harness !== "codex") return null;

  const currentLimits =
    session.harness === "claude"
      ? await fetchClaudePlanLimits(false, hostId)
      : await fetchCodexPlanLimits(false, hostId);
  const risk = assessQuota(currentLimits);
  if (!quotaNeedsFallback(risk)) return null;

  // Availability is deliberately checked at the last responsible moment:
  // installations and sign-ins can change while wavex is open.
  const availability = await probeHarnessAvailability({ force: true, hostId });
  const fallbackIds: HarnessId[] = session.harness === "claude" ? ["codex"] : ["claude"];
  await refreshHarnessCatalogs(fallbackIds, hostId);

  const candidates: QuotaFallbackCandidate[] = [];
  for (const harness of fallbackIds) {
    const plan =
      harness === "claude"
        ? await fetchClaudePlanLimits(false, hostId)
        : await fetchCodexPlanLimits(false, hostId);
    const fallbackRisk = assessQuota(plan);
    const model = enabledModelsFor(harness)[0];
    candidates.push({
      harness,
      model: model?.id ?? "",
      label: HARNESS_TITLE[harness],
      cliAvailable: availability[harness],
      authenticated: plan.status === "ok" && plan.windows.length > 0,
      configured: model != null && fallbackRisk !== "unknown" && fallbackRisk !== "reached",
    });
  }

  return { risk, candidates: availableQuotaFallbacks(session.harness, candidates) };
}

function filesInWorkspaceTabs(tabs: readonly WorkspaceTab[]): FilePaneTab[] {
  return tabs.flatMap((tab) => [
    ...tab.editorPanes.flatMap((pane) => pane.files),
    ...(tab.terminalPanes ?? []).flatMap((pane) => pane.files),
  ]);
}

export default function App({
  windowTransfer = null,
  resumed = null,
  installedUpdate = null,
  history: bootHistory = [],
  historyCwd: bootHistoryCwd = null,
}: {
  windowTransfer?: WindowTransferPayload | null;
  resumed?: ResumedWorkspace | null;
  installedUpdate?: InstalledUpdate | null;
  history?: SessionSummary[];
  historyCwd?: string | null;
}) {
  const [projectCwd, setProjectCwd] = useState(
    () => windowTransfer?.projectCwd ?? resumed?.projectCwd ?? lastProjectPath() ?? "~",
  );
  const [recents, setRecents] = useState(() =>
    resumed?.projectCwd && looksLikeProject(resumed.projectCwd)
      ? rememberProject(resumed.projectCwd)
      : loadRecents(),
  );
  const [seed] = useState(() => {
    const cwd = lastProjectPath() ?? "~";
    const session = newDefaultSession(cwd);
    const tab = newTab(session.id);
    return { session, tab };
  });
  const [sessions, setSessions] = useState<Session[]>(
    () => windowTransfer?.sessions ?? resumed?.sessions ?? [seed.session],
  );
  const [tabs, setTabs] = useState<WorkspaceTab[]>(
    () => windowTransfer?.tabs ?? resumed?.tabs ?? [seed.tab],
  );
  const [projectDocks, setProjectDocks] = useState<ProjectDock[]>(
    () => windowTransfer?.projectDocks ?? resumed?.projectDocks ?? [],
  );
  const [projectDockFocused, setProjectDockFocused] = useState(false);
  // Chat vs Workspace. The workspace stays mounted behind Chat so live
  // terminals, editors, and streaming turns survive a mode switch.
  const [appMode, setAppMode] = useState<AppMode>(() => resumed?.mode ?? "coding");
  const [activeTabId, setActiveTabId] = useState(
    () => windowTransfer?.activeTabId ?? resumed?.activeTabId ?? seed.tab.id,
  );
  const [composerFocused, setComposerFocused] = useState(() => {
    if (windowTransfer) return true;
    if (!resumed) return false;
    const tab = resumed.tabs.find((entry) => entry.id === resumed.activeTabId) ?? resumed.tabs[0];
    return !!tab && resumed.sessions.some((session) => session.id === tab.focusedId);
  });
  /** Tab id -> project name, kept in sync with the rendered title tabs. */
  const tabProjectsRef = useRef(new Map<string, string>());
  const projectOfTab = useCallback((id: string) => tabProjectsRef.current.get(id), []);
  const [projectRailOpen, setProjectRailOpen] = useState(loadProjectRailOpen);
  const tabCloseScope = "project" as const;
  const currentProjectDock = findProjectDock(projectDocks, projectCwd);
  const dockVisible = !!currentProjectDock?.open;
  const [filesSearchOpen, setFilesSearchOpen] = useState(false);
  const [searchFocusToken, setSearchFocusToken] = useState(0);
  const [searchViewOpen, setSearchViewOpen] = useState(false);
  const [searchViewFocusToken, setSearchViewFocusToken] = useState(0);
  const [inboxViewOpen, setInboxViewOpen] = useState(false);
  const [notesViewOpen, setNotesViewOpen] = useState(false);
  const [usageViewOpen, setUsageViewOpen] = useState(false);
  const [activityViewOpen, setActivityViewOpen] = useState(false);
  const [automationsViewOpen, setAutomationsViewOpen] = useState(false);
  /**
   * The full-window surfaces are flex siblings of the workspace, so two open at
   * once split the window instead of one covering the other. Every entry point
   * closes all of them through here and then opens the one it wants.
   */
  const closeSurfaces = useCallback(() => {
    setSearchViewOpen(false);
    setInboxViewOpen(false);
    setNotesViewOpen(false);
    setUsageViewOpen(false);
    setActivityViewOpen(false);
    setAutomationsViewOpen(false);
  }, []);
  /** Live race groups. Never persisted: runners are ordinary sessions. */
  const races = useSyncExternalStore(subscribeRaces, getRacesSnapshot, getRacesSnapshot);
  const raceViewId = useSyncExternalStore(subscribeRaces, getRaceViewSnapshot, getRaceViewSnapshot);
  const [paletteOpen, setPaletteOpen] = useState(false);
  /** Prompts waiting on a running turn, per session. Never persisted. */
  const [queues, setQueues] = useState<PromptQueues>(EMPTY_QUEUES);
  const queuesRef = useRef(queues);
  queuesRef.current = queues;
  const notesEnabled = useSyncExternalStore(subscribeNotesEnabled, loadNotesEnabled, () => true);
  const liveAgentsEnabled = useSyncExternalStore(
    subscribeLiveAgentsEnabled,
    loadLiveAgentsEnabled,
    () => true,
  );
  const [settingsOpen, setSettingsOpen] = useState(false);
  const [updateNotice, setUpdateNotice] = useState(installedUpdate);
  const [whatsNewVersion, setWhatsNewVersion] = useState<string | null>(null);
  const [hostPickerOpen, setHostPickerOpen] = useState(false);
  const [settingsSection, setSettingsSection] = useState<SettingsSectionId>(loadSettingsSection);
  const [profileMenuOpen, setProfileMenuOpen] = useState(false);
  /** Set for every window from the moment a switch starts until the reload. */
  const [switchingToProfile, setSwitchingToProfile] = useState<Profile | null>(null);
  const [profileSwitchConfirm, setProfileSwitchConfirm] = useState<string | null>(null);
  /** First-run setup. Shown once per profile until completed or skipped. */
  const [onboardingDone, setOnboardingDone] = useState(isOnboarded);

  const onCompleteOnboarding = useCallback(() => {
    markOnboarded();
    setOnboardingDone(true);
  }, []);
  const [editorNavigation, setEditorNavigation] = useState<EditorNavigationTarget | null>(null);
  const editorNavigationToken = useRef(0);
  /**
   * Where code navigation has been. A ref rather than state: nothing renders
   * from it, and a jump through a call graph should not repaint the workspace.
   */
  const codeNavRef = useRef<{ history: CodeNavigationHistory; current: CodeLocation | null }>({
    history: EMPTY_CODE_NAVIGATION,
    current: null,
  });
  const [filePickerOpen, setFilePickerOpen] = useState(false);
  const [symbolPickerOpen, setSymbolPickerOpen] = useState(false);
  const [dirtyFiles, setDirtyFiles] = useState<Set<string>>(
    () => new Set(windowTransfer?.dirtyFileIds ?? []),
  );
  // Not carried across a window transfer the way dirty state is: the editor
  // re-lints whatever it mounts, so the counts rebuild themselves.
  const [fileErrorCounts, setFileErrorCounts] = useState<Map<string, number>>(() => new Map());
  const [history, setHistory] = useState<SessionSummary[]>(() => bootHistory);
  /**
   * Projects whose rows are already in `history`. This has to be state, not a
   * ref: `sidebarCwd` is derived during render, so the frame that first shows
   * a new project must already know the listing has not arrived yet.
   */
  const [loadedProjects, setLoadedProjects] = useState<ReadonlySet<string>>(() =>
    bootHistoryCwd ? new Set([normalizeProjectPath(bootHistoryCwd)]) : new Set(),
  );
  const loadedProjectsRef = useRef(loadedProjects);
  loadedProjectsRef.current = loadedProjects;
  const historyRef = useRef(history);
  historyRef.current = history;
  /** Project whose listing failed, so the error cannot leak to another one. */
  const [historyErrorCwd, setHistoryErrorCwd] = useState<string | null>(null);

  const sessionsRef = useRef(sessions);
  sessionsRef.current = sessions;
  const tabsRef = useRef(tabs);
  tabsRef.current = tabs;
  const dirtyFilesRef = useRef(dirtyFiles);
  dirtyFilesRef.current = dirtyFiles;
  const projectDocksRef = useRef(projectDocks);
  projectDocksRef.current = projectDocks;
  const projectDockFocusedRef = useRef(projectDockFocused);
  projectDockFocusedRef.current = projectDockFocused;
  const activeTabIdRef = useRef(activeTabId);
  activeTabIdRef.current = activeTabId;
  const projectCwdRef = useRef(projectCwd);
  projectCwdRef.current = projectCwd;
  const appModeRef = useRef(appMode);
  appModeRef.current = appMode;
  const searchViewOpenRef = useRef(searchViewOpen);
  searchViewOpenRef.current = searchViewOpen;
  const inboxViewOpenRef = useRef(inboxViewOpen);
  inboxViewOpenRef.current = inboxViewOpen;
  const notesViewOpenRef = useRef(notesViewOpen);
  notesViewOpenRef.current = notesViewOpen;
  const usageViewOpenRef = useRef(usageViewOpen);
  usageViewOpenRef.current = usageViewOpen;
  const activityViewOpenRef = useRef(activityViewOpen);
  activityViewOpenRef.current = activityViewOpen;
  const automationsViewOpenRef = useRef(automationsViewOpen);
  automationsViewOpenRef.current = automationsViewOpen;
  /**
   * Sessions whose current turn the user stopped. A queued prompt must not fire
   * into that gap; the queue stays paused until the user resumes it.
   */
  const stoppedSessions = useRef(new Set<string>());
  /**
   * Sessions with a resume in flight. The continued turn has not marked the
   * session busy yet, so without this the queue would flush its head before
   * the continuation starts.
   */
  const resumingSessions = useRef(new Set<string>());
  const queueDispatchingRef = useRef(new Set<string>());
  /** Open queue-row edits, per session. Only the head row holds dispatch. */
  const [editingQueued, setEditingQueued] = useState<Record<string, string>>({});
  const editingQueuedRef = useRef(editingQueued);
  editingQueuedRef.current = editingQueued;

  useEffect(() => {
    if (!notesEnabled) setNotesViewOpen(false);
  }, [notesEnabled]);

  // The project picker reads the paired hosts synchronously when it opens, so
  // they are loaded once here rather than only when Settings is visited.
  useEffect(() => {
    void refreshConnect();
  }, []);

  const tabVisitRef = useRef(emptyTabVisitHistory(activeTabId));
  const tabVisitFromHistoryRef = useRef(false);
  const [tabVisitNav, setTabVisitNav] = useState({
    canBack: false,
    canForward: false,
  });
  const turnGen = useRef(new Map<string, number>());
  const lastPersisted = useRef(new Map<string, string>());
  const lastBoundProvider = useRef(new Map<string, string>());
  const lastPersistedUserBlock = useRef(new Map<string, string>());
  const inFlightSyncKey = useRef<string | null>(null);
  const sawInFlight = useRef(false);
  const workspaceSyncKey = useRef<string | null>(null);
  const observedSessions = useRef(new Map<string, Session>());
  const pendingPersist = useRef(new Map<string, Session>());
  const removingSessionIds = useRef(new Set<string>());
  // Tokens arrive many times faster than a commit is worth; the pump collects
  // them and applies one batch per window so React, markdown, and the scroller
  // are not recomputed for every delta.
  const harnessQueued = useRef(new Map<string, HarnessEvent[]>());
  const skipForgetSessionIds = useRef(new Set<string>());
  const importedSessionsApplied = useRef(false);

  useEffect(() => {
    if (importedSessionsApplied.current) return;
    const imported = windowTransfer?.sessions ?? resumed?.sessions;
    if (!imported?.length) return;
    importedSessionsApplied.current = true;
    for (const session of imported) {
      observedSessions.current.set(session.id, session);
      lastPersisted.current.set(session.id, persistFingerprint(session));
      const userId = lastUserBlockId(session);
      if (userId) lastPersistedUserBlock.current.set(session.id, userId);
      if (session.providerSessionId) {
        lastBoundProvider.current.set(session.id, session.providerSessionId);
      }
    }
  }, [windowTransfer, resumed]);

  const drainHarnessEvents = useCallback(() => {
    const batches = harnessQueued.current;
    if (batches.size === 0) return;
    harnessQueued.current = new Map();
    const prev = sessionsRef.current;
    const next = prev.map((session) => {
      const events = batches.get(session.id);
      return events ? events.reduce(applyHarnessEvent, session) : session;
    });
    if (!next.some((session, index) => session !== prev[index])) return;
    sessionsRef.current = next;
    syncDockBadge(next);
    setSessions(next);
  }, []);

  const harnessPump = useMemo(() => createStreamPump(drainHarnessEvents), [drainHarnessEvents]);
  /** Drain on demand. A stop, a focus, or a profile switch cannot wait out the window. */
  const flushHarnessEvents = useCallback(() => harnessPump.flushNow(), [harnessPump]);

  const stopSessionForRemoval = useCallback(
    async (sessionId: string): Promise<Session | undefined> => {
      const open = sessionsRef.current.find((session) => session.id === sessionId);
      if (!open?.busy) return open;

      turnGen.current.set(sessionId, (turnGen.current.get(sessionId) ?? 0) + 1);
      flushHarnessEvents();
      await Promise.all(
        sessionChildHarnesses(open).map((harness) =>
          cancelHarnessTurn(harness, sessionId).catch(() => undefined),
        ),
      );
      flushHarnessEvents();
      return sessionsRef.current.find((session) => session.id === sessionId);
    },
    [flushHarnessEvents],
  );

  const applyApprovalEvent = useCallback((sessionId: string, event: HarnessEvent) => {
    const queued = harnessQueued.current.get(sessionId) ?? [];
    harnessQueued.current.delete(sessionId);
    const events = [...queued, event];
    const prev = sessionsRef.current;
    const next = prev.map((session) =>
      session.id === sessionId ? events.reduce(applyHarnessEvent, session) : session,
    );
    if (!next.some((session, index) => session !== prev[index])) return;
    sessionsRef.current = next;
    syncDockBadge(next);
    setSessions(next);
  }, []);

  const enqueueHarnessEvent = useCallback(
    (sessionId: string, event: HarnessEvent) => {
      if (
        event.type === "approval.requested" ||
        event.type === "approval.resolved" ||
        event.type === "question.asked" ||
        event.type === "question.resolved"
      ) {
        applyApprovalEvent(sessionId, event);
        return;
      }
      const queued = harnessQueued.current;
      const events = queued.get(sessionId);
      if (events) events.push(event);
      else queued.set(sessionId, [event]);
      harnessPump.schedule();
    },
    [applyApprovalEvent, harnessPump],
  );

  useEffect(() => {
    registerBuiltinHarnesses();
    if (resumed?.sessions.length) bindResumedSessions(resumed.sessions);
    const stopBridge = startHarnessBridge();
    const reap = () => {
      if (isAppQuitting() || isProfileSwitching()) return;
      void persistQuitState(
        sessionsRef.current,
        tabsRef.current,
        activeTabIdRef.current,
        projectCwdRef.current,
        "unload",
        projectDocksRef.current,
        appModeRef.current,
      ).finally(() => {
        void reapWindowRuntime(sessionsRef.current, tabsRef.current, projectDocksRef.current);
      });
    };
    window.addEventListener("pagehide", reap);
    window.addEventListener("beforeunload", reap);
    return () => {
      window.removeEventListener("pagehide", reap);
      window.removeEventListener("beforeunload", reap);
      stopBridge();
      harnessPump.cancel();
    };
  }, [harnessPump, resumed]);

  // A profile switch is a quit and a relaunch for one profile: persist, let the
  // native stores swap, then reload onto the profile that was chosen.
  useEffect(() => {
    const unlisten = listenProfileSwitch({
      onPrepare: async (profileId) => {
        // The shade goes up before the persist, which takes long enough to
        // read as a frozen app, and stays up over the reload behind it.
        setSwitchingToProfile(findProfile(loadProfiles(), profileId) ?? null);
        void invokeLocal("disable_window_glass").catch(() => undefined);
        flushHarnessEvents();
        await persistQuitState(
          sessionsRef.current,
          tabsRef.current,
          activeTabIdRef.current,
          projectCwdRef.current,
          "quit",
          projectDocksRef.current,
        ).catch(() => undefined);
        // Automations are the profile's, so the tick stops with the agents
        // and terminals of the profile being left.
        stopAutomationScheduler();
        beginProfileSwitch();
      },
      onChanged: () => window.location.reload(),
    });
    return () => {
      void unlisten.then((off) => off()).catch(() => undefined);
    };
  }, [flushHarnessEvents]);

  // One tick per window is safe: the host claims a due occurrence inside a
  // transaction, so whichever window asks first runs it and the rest are told
  // no.
  useEffect(() => {
    startAutomationScheduler();
    return () => stopAutomationScheduler();
  }, []);

  useEffect(() => {
    void probeHarnessAvailability();
    // Only the harnesses already in this window. Probing every installed CLI
    // at boot left unused agents (especially Pi) running in the background.
    const harnesses = [...new Set(sessionsRef.current.map((session) => session.harness))];
    void refreshHarnessCatalogs(harnesses).then(() => {
      setSessions((prev) =>
        prev.map((session) => {
          if (!isLiveHarness(session.harness)) return session;
          const resolved = resolveModel(session.harness, session.model);
          const modelSettings = mergeModelSettings(resolved, session.modelSettings);
          if (resolved.id === session.model && sameSettings(modelSettings, session.modelSettings)) {
            return session;
          }
          return { ...session, model: resolved.id, modelSettings };
        }),
      );
    });
  }, []);

  const activeTab = tabs.find((t) => t.id === activeTabId) ?? tabs[0];
  const active =
    sessions.find((session) => session.id === activeTab?.focusedId) ??
    sessions.find((session) => activeTab && leafIds(activeTab.layout).includes(session.id));
  const sessionDefaults = active ?? sessions[0];
  const activeSkillContext = active ? piSkillContextForSession(active) : null;
  const activeSkillCwd = activeSkillContext?.cwd;

  useEffect(() => {
    if (!activeSkillContext || !activeSkillCwd) return;
    warmPiSkills(activeSkillContext);
  }, [activeSkillCwd]);

  // Memoized so the body below runs when the active tab's project changes,
  // not on every streamed token that replaces the sessions array.
  const activeTabCwd = useMemo(
    () => (activeTab ? workspaceTabCwd(activeTab, sessions) : null),
    [activeTab, sessions],
  );

  // The tab strip, the project dock, and the rail read `projectCwd`, while the
  // sidebar follows the active tab. Focusing a session of another project —
  // from the inbox, from search, from an approval — moves the tab and not the
  // project, so the project is pulled back to whatever is on screen. Recents
  // are left alone: this repairs a drift, it is not a project the user picked.
  useEffect(() => {
    if (!activeTabCwd || !looksLikeProject(activeTabCwd)) return;
    const normalized = normalizeProjectPath(activeTabCwd);
    setProjectCwd((current) => (sameProjectPath(current, normalized) ? current : normalized));
  }, [activeTabCwd]);

  const sidebarCwd =
    active?.cwd ?? (activeTab ? focusedFileTab(activeTab)?.cwd : undefined) ?? projectCwd;
  const sidebarCwdRef = useRef(sidebarCwd);
  sidebarCwdRef.current = sidebarCwd;
  const sidebarCwdKey = sidebarCwd && sidebarCwd !== "~" ? normalizeProjectPath(sidebarCwd) : null;
  const historyFailed = sidebarCwdKey != null && historyErrorCwd === sidebarCwdKey;
  // True from the very first frame that shows a project we have never listed,
  // so the sidebar can stay blank instead of flashing "No sessions yet".
  const historyPending =
    sidebarCwdKey != null && !loadedProjects.has(sidebarCwdKey) && !historyFailed;
  const gitCwd = active ? sessionWorkCwd(active) : sidebarCwd;
  const gitCwdRef = useRef(gitCwd);
  gitCwdRef.current = gitCwd;
  const projectBranches = useProjectBranches(sidebarCwd, Boolean(sidebarCwd) && sidebarCwd !== "~");
  // One shared subscription: the tab strip and the panel's session cards both
  // render this project's uncommitted state, and the hook caches per cwd.
  const projectDiff = useProjectDiffStats(projectCwd, Boolean(projectCwd) && projectCwd !== "~");
  const nextBusySessionIds = useMemo(() => {
    const ids = new Set<string>();
    for (const session of sessions) {
      if (session.busy) ids.add(session.id);
    }
    return ids;
  }, [sessions]);
  const busySessionIdsRef = useRef(nextBusySessionIds);
  if (!setsEqual(busySessionIdsRef.current, nextBusySessionIds)) {
    busySessionIdsRef.current = nextBusySessionIds;
  }
  const busySessionIds = busySessionIdsRef.current;

  const usageProviders = useMemo(() => {
    if (active?.harness === "claude" || active?.harness === "codex") {
      return [active.harness];
    }
    return [];
  }, [active?.harness]);
  const usageSession = useMemo(() => {
    if (!active) return undefined;
    return { harness: active.harness };
  }, [active?.harness]);
  const runningTerminals = useMemo(() => {
    const files: FilePaneTab[] = [];
    const dock = findProjectDock(projectDocks, projectCwd);
    if (dock) files.push(...dock.pane.files);
    for (const tab of tabs) {
      for (const pane of tab.terminalPanes ?? []) {
        files.push(...pane.files);
      }
    }
    return listRunningTerminals(files);
  }, [projectCwd, projectDocks, tabs]);
  const runningTerminalOpen = useMemo(() => {
    const ids = new Set(runningTerminals.map((terminal) => terminal.id));
    if (
      currentProjectDock?.open &&
      currentProjectDock.pane.files.some((file) => ids.has(file.id))
    ) {
      return true;
    }
    const focused = activeTab ? focusedFileTab(activeTab) : undefined;
    return !!focused && ids.has(focused.id);
  }, [activeTab, currentProjectDock, runningTerminals]);

  /** The file the editor is on, for commands that ask about the current file. */
  const focusedEditorPath = useMemo(() => {
    const focused = activeTab ? focusedFileTab(activeTab) : undefined;
    return focused && isFilesystemTab(focused) ? focused.path : null;
  }, [activeTab]);
  const focusedEditorPathRef = useRef(focusedEditorPath);
  focusedEditorPathRef.current = focusedEditorPath;
  useEffect(() => {
    // Prompt preparation runs outside the tree and reads this for `{{file}}`.
    setFocusedEditorPath(focusedEditorPath);
  }, [focusedEditorPath]);

  const nextApprovalSessionIds = useMemo(() => {
    const ids = new Set<string>();
    for (const session of sessions) {
      if (sessionNeedsInput(session)) ids.add(session.id);
    }
    return ids;
  }, [sessions]);
  const approvalSessionIdsRef = useRef(nextApprovalSessionIds);
  if (!setsEqual(approvalSessionIdsRef.current, nextApprovalSessionIds)) {
    approvalSessionIdsRef.current = nextApprovalSessionIds;
  }
  const approvalSessionIds = approvalSessionIdsRef.current;

  const activeSessionId = active?.id;
  const busyForDoneRef = useRef(busySessionIds);
  const focusedForDoneRef = useRef(activeSessionId);
  const unseenFinishedRef = useRef<Set<string>>(new Set());
  if (busyForDoneRef.current !== busySessionIds || focusedForDoneRef.current !== activeSessionId) {
    unseenFinishedRef.current = nextUnseenFinishedSessions({
      previousBusyIds: busyForDoneRef.current,
      busyIds: busySessionIds,
      previousUnseenIds: unseenFinishedRef.current,
      focusedSessionId: activeSessionId,
    });
    busyForDoneRef.current = busySessionIds;
    focusedForDoneRef.current = activeSessionId;
  }
  const unseenFinishedIds = unseenFinishedRef.current;

  const menuBarAgents = useMemo(
    () => liveAgentsFromSessions(sessions, unseenFinishedIds),
    [sessions, unseenFinishedIds],
  );
  const liveAgents = liveAgentsEnabled ? menuBarAgents : [];

  useEffect(() => {
    publishMenuBarAgents(menuBarAgents);
  }, [menuBarAgents]);

  const hiddenApprovalToasts = useMemo(
    () => hiddenApprovalNotices(sessions, activeTabId, tabs, composerFocused),
    [sessions, activeTabId, tabs, composerFocused],
  );

  useEffect(() => {
    syncDockBadge(sessions);
  }, [sessions]);

  useEffect(() => {
    let unlisten: (() => void) | undefined;
    void nativeWindow()
      ?.onFocusChanged(({ payload: focused }) => {
        if (focused) {
          flushHarnessEvents();
          syncDockBadge(sessionsRef.current);
        }
      })
      .then((fn) => {
        unlisten = fn;
      });
    return () => {
      unlisten?.();
    };
  }, [flushHarnessEvents]);

  useEffect(() => {
    const onVisible = () => {
      if (!document.hidden) flushHarnessEvents();
    };
    document.addEventListener("visibilitychange", onVisible);
    return () => document.removeEventListener("visibilitychange", onVisible);
  }, [flushHarnessEvents]);

  useEffect(() => {
    let unlistenClose: (() => void) | undefined;
    const releaseQuit = setQuitWorkspace(
      () => sessionsRef.current,
      () => tabsRef.current,
      () => activeTabIdRef.current,
      () => projectCwdRef.current,
      () => projectDocksRef.current,
      flushHarnessEvents,
      () => appModeRef.current,
    );
    void nativeWindow()
      ?.onCloseRequested((event) => {
        // Listening here makes close our job. Letting the default path run
        // calls JS `window.destroy`, which Tauri denies without a permission.
        event.preventDefault();
        // A streaming work chat keeps the window alive too — closing on top of
        // one would drop the answer being written.
        const workChats = getWorkChatState().chats;
        if (hasInFlightSessions(sessionsRef.current) || hasInFlightSessions(workChats)) {
          flushHarnessEvents();
          void persistLiveTranscripts([...sessionsRef.current, ...workChats]);
          void hideCurrentWindow();
          return;
        }
        void persistQuitState(
          sessionsRef.current,
          tabsRef.current,
          activeTabIdRef.current,
          projectCwdRef.current,
          "unload",
          projectDocksRef.current,
          appModeRef.current,
        ).finally(() => {
          void closeCurrentWindow();
        });
      })
      .then((fn) => {
        unlistenClose = fn;
      });
    return () => {
      releaseQuit();
      unlistenClose?.();
    };
  }, [flushHarnessEvents]);

  const refreshHistory = useCallback(async (cwd: string) => {
    if (!cwd || cwd === "~") return;
    // `history` holds every visited project's rows and the sidebar filters it
    // by cwd, so a project loaded once paints from cache on the way back and
    // revalidates quietly underneath the cards already on screen. Whether the
    // first load is still pending is derived from `loadedProjects`, not
    // tracked here — a status set from this effect lands a render too late to
    // suppress the empty state.
    const key = normalizeProjectPath(cwd);
    setHistoryErrorCwd((prev) => (prev === key ? null : prev));
    try {
      const rows = await listSessionsByProject(cwd);
      if (cwd !== sidebarCwdRef.current) return;
      setHistory((current) => replaceProjectHistory(current, cwd, rows));
      setLoadedProjects((prev) => (prev.has(key) ? prev : new Set(prev).add(key)));
    } catch {
      if (cwd !== sidebarCwdRef.current) return;
      // A failed revalidate keeps the cached cards rather than replacing a
      // good list with an error.
      if (!loadedProjectsRef.current.has(key)) setHistoryErrorCwd(key);
    }
  }, []);

  useEffect(() => {
    void refreshHistory(sidebarCwd);
  }, [sidebarCwd, refreshHistory]);

  useEffect(() => {
    prefetchProjectFiles(sidebarCwd);
  }, [sidebarCwd]);

  /**
   * A host that fell too far behind this client is re-read, not patched.
   *
   * The host keeps a bounded journal. Once the events this client missed have
   * been overwritten there is nothing left to replay, so the transport raises
   * a barrier and the sessions belonging to that host are loaded again from
   * the machine that owns them. The barrier lifts only after this returns —
   * otherwise the stream would resume on top of a transcript that still has a
   * hole in it, and the hole would never close.
   */
  useEffect(
    () =>
      onHostResynced(async (hostId) => {
        const stale = sessionsRef.current.filter(
          (session) => sessionHostId(session) === hostId && shouldPersistSession(session),
        );
        if (stale.length === 0) return;
        const fresh = new Map<string, Session>();
        await Promise.all(
          stale.map(async (session) => {
            const reloaded = await getSession(session.id, hostId).catch(() => null);
            if (reloaded) fresh.set(session.id, reloaded);
          }),
        );
        if (fresh.size === 0) return;
        for (const session of fresh.values()) {
          // The host's copy is now what this client believes it wrote. Without
          // this the next persist would push the stale transcript back over it.
          lastPersisted.current.set(session.id, persistFingerprint(session));
        }
        const next = sessionsRef.current.map((session) => fresh.get(session.id) ?? session);
        sessionsRef.current = next;
        setSessions(next);
        void refreshHistory(sidebarCwdRef.current);
      }),
    [refreshHistory],
  );

  const persistSession = useCallback((session: Session | undefined) => {
    if (!session || !shouldPersistSession(session) || removingSessionIds.current.has(session.id))
      return;
    const fingerprint = persistFingerprint(session);
    void upsertSession(session)
      .then((summary) => {
        if (!summary) return;
        lastPersisted.current.set(session.id, fingerprint);
        if (summary.cwd === sidebarCwdRef.current) {
          setHistory((current) => mergeProjectHistorySummary(current, summary));
        }
      })
      .catch(() => undefined);
  }, []);

  useEffect(() => {
    const liveIds = new Set(sessions.map((session) => session.id));
    const visibleIds = openSessionIds(tabsRef.current);
    for (const session of sessions) {
      if (removingSessionIds.current.has(session.id)) continue;
      if (observedSessions.current.get(session.id) === session) continue;
      observedSessions.current.set(session.id, session);
      const parked = !visibleIds.has(session.id);
      const newlyBound =
        !!session.providerSessionId &&
        lastBoundProvider.current.get(session.id) !== session.providerSessionId;
      const lastUserId = lastUserBlockId(session);
      const newUserTurn =
        !!lastUserId && lastPersistedUserBlock.current.get(session.id) !== lastUserId;
      if (newlyBound && session.providerSessionId) {
        lastBoundProvider.current.set(session.id, session.providerSessionId);
      }
      if (newUserTurn && lastUserId) {
        lastPersistedUserBlock.current.set(session.id, lastUserId);
      }
      if ((newlyBound || newUserTurn) && shouldPersistSession(session)) {
        persistSession(session);
      }
      if (
        shouldPersistSession(session) &&
        (!session.busy ||
          parked ||
          newlyBound ||
          newUserTurn ||
          !lastPersisted.current.has(session.id))
      ) {
        pendingPersist.current.set(session.id, session);
      }
    }
    for (const sessionId of observedSessions.current.keys()) {
      if (liveIds.has(sessionId)) continue;
      observedSessions.current.delete(sessionId);
      pendingPersist.current.delete(sessionId);
    }
    if (pendingPersist.current.size === 0) return;

    const timer = window.setTimeout(() => {
      // The stores belong to the profile being left from the moment this
      // window acknowledged the switch; the workspace is already on disk.
      if (isProfileSwitching()) return;
      const dirty = [...pendingPersist.current.values()];
      pendingPersist.current.clear();
      void Promise.all(
        dirty.map(async (session) => {
          if (removingSessionIds.current.has(session.id)) return;
          const fingerprint = persistFingerprint(session);
          if (lastPersisted.current.get(session.id) === fingerprint) return;
          const summary = await upsertSession(session).catch(() => null);
          if (!summary) return;
          lastPersisted.current.set(session.id, fingerprint);
          if (summary.cwd === sidebarCwdRef.current) {
            setHistory((current) => mergeProjectHistorySummary(current, summary));
          }
        }),
      );
    }, 650);
    return () => window.clearTimeout(timer);
  }, [persistSession, sessions]);

  useEffect(() => {
    const refs = inFlightRefs(sessions, tabs);
    if (refs.length > 0) sawInFlight.current = true;
    const key = inFlightSnapshotKey(refs);
    if (!shouldWriteInFlightSnapshot(key, refs, inFlightSyncKey.current, sawInFlight.current)) {
      return;
    }
    inFlightSyncKey.current = key;
    if (isProfileSwitching()) return;
    void replaceInFlightSessions(refs).catch(() => undefined);
  }, [sessions, tabs]);

  useEffect(() => {
    if (windowTransfer) return;
    const snapshot = collectWorkspaceSnapshot(
      tabs,
      sessions,
      activeTabId,
      projectCwd,
      projectDocks,
      appMode,
    );
    const key = workspaceSnapshotKey(snapshot);
    if (workspaceSyncKey.current === key) return;
    workspaceSyncKey.current = key;
    const timer = window.setTimeout(() => {
      if (isProfileSwitching()) return;
      void saveWorkspaceSnapshot(snapshot).catch(() => undefined);
    }, 250);
    return () => window.clearTimeout(timer);
  }, [tabs, sessions, activeTabId, projectCwd, projectDocks, appMode, windowTransfer]);

  useEffect(() => {
    if (lastProjectPath()) return;
    void invoke<string>("default_cwd")
      .then((cwd) => {
        if (!looksLikeProject(cwd)) return;
        setProjectCwd(cwd);
        setRecents((prev) => (prev.length > 0 ? prev : rememberProject(cwd)));
        setSessions((prev) => prev.map((s) => (s.cwd === "~" ? { ...s, cwd } : s)));
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    setTabs((prev) => {
      let changed = false;
      const next = prev.map((tab) => {
        const isolated = isolateTerminalPanes(tab);
        if (isolated !== tab) changed = true;
        return isolated;
      });
      return changed ? next : prev;
    });
  }, [tabs]);

  // Tabs are views. Hidden idle sessions drop their child. A visible session
  // keeps its child for a few minutes after a turn so follow-ups stay instant,
  // then parks it and resumes on the next prompt.
  useEffect(() => {
    const visibleIds = openSessionIds(tabs);
    const keepUnseen = liveAgentsEnabled;
    const idleDetached = sessions.filter(
      (session) =>
        !visibleIds.has(session.id) &&
        !session.busy &&
        !(keepUnseen && unseenFinishedRef.current.has(session.id)),
    );
    if (idleDetached.length === 0) return;
    for (const session of idleDetached) {
      if (skipForgetSessionIds.current.has(session.id)) continue;
      persistSession(session);
      for (const harness of sessionChildHarnesses(session)) {
        void forgetHarnessSession(harness, session.id, sessionHostId(session));
      }
    }
    setSessions((prev) =>
      prev.filter(
        (session) =>
          visibleIds.has(session.id) ||
          session.busy ||
          (keepUnseen && unseenFinishedRef.current.has(session.id)) ||
          skipForgetSessionIds.current.has(session.id),
      ),
    );
  }, [sessions, tabs, persistSession, liveAgentsEnabled]);

  const activateTab = useCallback((id: string) => {
    setActiveTabId(id);
    const tab = tabsRef.current.find((entry) => entry.id === id);
    if (tab) {
      const cwd = workspaceTabCwd(tab, sessionsRef.current);
      if (cwd && looksLikeProject(cwd)) {
        const normalized = normalizeProjectPath(cwd);
        if (!sameProjectPath(normalized, projectCwdRef.current)) {
          setProjectCwd(normalized);
          setRecents(rememberProject(normalized));
        }
      }
    }
    setComposerFocused(
      !!tab && sessionsRef.current.some((session) => session.id === tab.focusedId),
    );
  }, []);

  const commitTabVisit = useCallback((history: TabVisitHistory) => {
    tabVisitRef.current = history;
    const canBack = canTabVisitBack(history);
    const canForward = canTabVisitForward(history);
    setTabVisitNav((prev) =>
      prev.canBack === canBack && prev.canForward === canForward ? prev : { canBack, canForward },
    );
  }, []);

  useEffect(() => {
    const openIds = new Set(tabs.map((tab) => tab.id));
    let next = pruneTabVisitHistory(tabVisitRef.current, openIds, activeTabId);
    if (tabVisitFromHistoryRef.current) {
      tabVisitFromHistoryRef.current = false;
    } else if (next.current !== activeTabId) {
      next = recordTabVisit(next, activeTabId);
    }
    commitTabVisit(pruneTabVisitHistory(next, openIds, activeTabId));
  }, [activeTabId, commitTabVisit, tabs]);

  /** `cwd` scopes group inheritance: a tab from another project starts alone. */
  const appendTab = useCallback(
    (tab: WorkspaceTab, cwd?: string) => {
      setTabs((prev) =>
        insertTabBesideActive(prev, tab, activeTabIdRef.current, (id) =>
          id === tab.id ? (cwd ? projectName(cwd) : undefined) : projectOfTab(id),
        ),
      );
    },
    [projectOfTab],
  );

  const onOpenWhatsNew = useCallback((version: string) => {
    const document = releaseNotesForVersion(version);
    if (!document) {
      void message("Release notes for this version are not available in this build.", {
        title: "wavex",
      });
      return;
    }
    setWhatsNewVersion(document.source.version);
  }, []);

  const onNew = useCallback(() => {
    closeSurfaces();
    const cwd = active?.cwd ?? sessionDefaults?.cwd ?? projectCwd;
    const session = newDefaultSession(cwd, sessionDefaults?.runtimeMode);
    const tab = newTab(session.id);
    setSessions((prev) => [...prev, session]);
    appendTab(tab, cwd);
    setActiveTabId(tab.id);
    setComposerFocused(true);
    return session.id;
  }, [
    active?.cwd,
    appendTab,
    closeSurfaces,
    sessionDefaults?.cwd,
    sessionDefaults?.runtimeMode,
    projectCwd,
  ]);

  const onStartInboxItem = useCallback(
    (item: InboxItem) => {
      const start = () => {
        closeSurfaces();
        const cwd = item.projectPath || active?.cwd || sessionDefaults?.cwd || projectCwd;
        const ref = `#${item.number}`;
        const session = {
          ...newDefaultSession(cwd, sessionDefaults?.runtimeMode),
          title: `${ref} ${item.title}`,
          inboxCard: inboxComposerCard(item),
        };
        const tab = newTab(session.id);
        setSessions((prev) => [...prev, session]);
        appendTab(tab, cwd);
        setActiveTabId(tab.id);
        setComposerFocused(true);
      };

      start();
    },
    [
      active?.cwd,
      appendTab,
      closeSurfaces,
      sessionDefaults?.cwd,
      sessionDefaults?.runtimeMode,
      projectCwd,
    ],
  );

  const onAddNoteToChat = useCallback(
    (card: NoteComposerCard) => {
      if (!card.id) return;
      closeSurfaces();
      const cwd =
        (card.sourceCwd && looksLikeProject(card.sourceCwd) ? card.sourceCwd : undefined) ||
        active?.cwd ||
        sessionDefaults?.cwd ||
        projectCwd;
      const title = card.title.trim();
      const session = {
        ...newDefaultSession(cwd, sessionDefaults?.runtimeMode),
        ...(title ? { title } : {}),
        noteCard: card,
      };
      const tab = newTab(session.id);
      setSessions((prev) => [...prev, session]);
      appendTab(tab, cwd);
      setActiveTabId(tab.id);
      setComposerFocused(true);
    },
    [active?.cwd, appendTab, sessionDefaults?.cwd, sessionDefaults?.runtimeMode, projectCwd],
  );

  useEffect(() => {
    const onAdd = (event: Event) => {
      const card = (event as CustomEvent<NoteComposerCard>).detail;
      if (!card?.id) return;
      onAddNoteToChat(card);
    };
    window.addEventListener(ADD_NOTE_TO_CHAT_EVENT, onAdd);
    return () => window.removeEventListener(ADD_NOTE_TO_CHAT_EVENT, onAdd);
  }, [onAddNoteToChat]);

  const onInboxCardDismiss = useCallback((sessionId: string) => {
    setSessions((prev) =>
      prev.map((session) =>
        session.id === sessionId && session.inboxCard
          ? { ...session, inboxCard: undefined }
          : session,
      ),
    );
  }, []);

  const onNoteCardDismiss = useCallback((sessionId: string) => {
    setSessions((prev) =>
      prev.map((session) =>
        session.id === sessionId && session.noteCard
          ? { ...session, noteCard: undefined }
          : session,
      ),
    );
  }, []);

  const onHandoffCardDismiss = useCallback((sessionId: string) => {
    setSessions((prev) =>
      prev.map((session) =>
        session.id === sessionId && session.handoffCard
          ? { ...session, handoffCard: undefined }
          : session,
      ),
    );
  }, []);

  const onSplit = useCallback(
    (dir: SplitDir) => {
      if (!activeTab) return;
      const session = newDefaultSession(
        sessionDefaults?.cwd ?? projectCwd,
        sessionDefaults?.runtimeMode,
      );
      setSessions((prev) => [...prev, session]);
      setTabs((prev) =>
        prev.map((t) => {
          if (t.id !== activeTab.id) return t;
          return {
            ...t,
            layout: splitPane(t.layout, t.focusedId, dir, session.id),
            focusedId: session.id,
          };
        }),
      );
      setComposerFocused(true);
    },
    [activeTab, projectCwd, sessionDefaults?.cwd, sessionDefaults?.runtimeMode],
  );

  const focusProjectDock = useCallback(() => {
    setProjectDockFocused(true);
    setComposerFocused(false);
  }, []);

  const openProjectDock = useCallback(
    (cwd: string) => {
      const workdir = cwd || projectCwdRef.current;
      const projectPath = projectCwdRef.current;
      if (!looksLikeProject(projectPath)) return false;
      setProjectDocks((prev) => {
        const existing = findProjectDock(prev, projectPath);
        const file = newTerminalFile(
          workdir,
          existing ? nextDockTerminalTitle(existing, workdir) : undefined,
        );
        if (!existing) {
          return [...prev, createProjectDock(projectPath, { file, side: loadDockSide() })];
        }
        return mapProjectDock(prev, projectPath, (dock) => addTerminalToDock(dock, file));
      });
      focusProjectDock();
      return true;
    },
    [focusProjectDock],
  );

  const onOpenTerminal = useCallback(
    (cwd: string, asWorkspaceTab = false, occupySessionId?: string) => {
      const workdir = cwd || active?.cwd || projectCwd;
      if (openProjectDock(workdir)) return;

      if (asWorkspaceTab || !activeTab) {
        const file = newTerminalFile(workdir);
        const tab = newTerminalWorkspaceTab(file);
        appendTab(tab, workdir);
        setActiveTabId(tab.id);
        setComposerFocused(false);
        return;
      }

      const occupying = sessionsRef.current.find(
        (session) => session.id === (occupySessionId ?? activeTab.focusedId),
      );
      const occupyPaneId = occupying && isBlankSession(occupying) ? occupying.id : undefined;
      if (occupyPaneId && occupying) {
        lastPersisted.current.delete(occupyPaneId);
        void forgetHarnessSession(occupying.harness, occupyPaneId, sessionHostId(occupying));
        setSessions((prev) => prev.filter((session) => session.id !== occupyPaneId));
      }

      const file = newTerminalFile(workdir, nextTerminalTitle(activeTab, workdir));
      setTabs((prev) =>
        prev.map((tab) =>
          tab.id === activeTab.id ? openTerminalTab(tab, file, occupyPaneId) : tab,
        ),
      );
      setComposerFocused(false);
    },
    [active?.cwd, activeTab, appendTab, openProjectDock, projectCwd],
  );

  const onNewTerminal = useCallback(() => {
    onOpenTerminal(active?.cwd ?? projectCwd);
  }, [active?.cwd, onOpenTerminal, projectCwd]);

  const onNewTerminalInSession = useCallback(
    (sessionId: string) => {
      const session = sessionsRef.current.find((entry) => entry.id === sessionId);
      onOpenTerminal(session ? sessionWorkCwd(session) : projectCwd, false, sessionId);
    },
    [onOpenTerminal, projectCwd],
  );

  const onToggleProjectDock = useCallback(() => {
    if (!looksLikeProject(projectCwd)) return;
    const dock = findProjectDock(projectDocksRef.current, projectCwd);
    // A project that has never opened the panel gets Sessions, which is what it
    // is mostly opened for; after that it comes back on whatever it was left on.
    if (!dock) {
      setProjectDocks((prev) => [
        ...prev,
        createProjectDock(projectCwd, { surface: "sessions", side: loadDockSide() }),
      ]);
      focusProjectDock();
      return;
    }
    if (!dock.open && dock.surface === "terminal" && dock.pane.files.length === 0) {
      openProjectDock(active?.cwd ?? projectCwd);
      return;
    }
    const nextOpen = !dock.open;
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwd, (entry) => withDockOpen(entry, nextOpen)),
    );
    if (nextOpen) focusProjectDock();
    else setProjectDockFocused(false);
  }, [active?.cwd, focusProjectDock, openProjectDock, projectCwd]);

  const onHideProjectDock = useCallback(() => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) => withDockOpen(dock, false)),
    );
    setProjectDockFocused(false);
  }, []);

  const onProjectDockSide = useCallback((side: DockSide) => {
    // Where the panel belongs is a preference, not a fact about this checkout,
    // so the next project's panel opens where this one was just put.
    saveDockSide(side);
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) =>
        withDockSide(dock, side, {
          width: window.innerWidth,
          height: window.innerHeight,
        }),
      ),
    );
  }, []);

  /**
   * Show a surface in the project's panel, opening the panel if it is away.
   * The panel belongs to a project, so a window with none has no panel to open.
   */
  const onShowDockSurface = useCallback(
    (surface: DockSurface) => {
      const projectPath = projectCwdRef.current;
      if (!looksLikeProject(projectPath)) return;
      if (surface === "terminal" && !findProjectDock(projectDocksRef.current, projectPath)) {
        openProjectDock(projectPath);
        return;
      }
      setProjectDocks((prev) => {
        if (!findProjectDock(prev, projectPath)) {
          return [...prev, createProjectDock(projectPath, { surface, side: loadDockSide() })];
        }
        return mapProjectDock(prev, projectPath, (dock) =>
          withDockOpen(withDockSurface(dock, surface), true),
        );
      });
      focusProjectDock();
    },
    [focusProjectDock, openProjectDock],
  );

  /**
   * Point the panel at a surface without summoning it. Opening a diff moves the
   * review list under it when the panel is already up; a panel that is away
   * stays away, and keeps the surface it will come back on.
   */
  const onRevealDockSurface = useCallback((surface: DockSurface) => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) =>
        dock.open ? withDockSurface(dock, surface) : dock,
      ),
    );
  }, []);

  const onDockSurfaceChange = useCallback((surface: DockSurface) => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) => withDockSurface(dock, surface)),
    );
  }, []);

  const onDockBrowserChange = useCallback((browser: BrowserHistory) => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) => withDockBrowser(dock, browser)),
    );
  }, []);

  const onProjectDockSize = useCallback((size: number) => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) =>
        withDockSize(dock, size, {
          width: window.innerWidth,
          height: window.innerHeight,
        }),
      ),
    );
  }, []);

  const onSelectProjectDock = useCallback(
    (fileId: string) => {
      setProjectDocks((prev) =>
        mapProjectDock(prev, projectCwdRef.current, (dock) => selectDockTerminal(dock, fileId)),
      );
      focusProjectDock();
    },
    [focusProjectDock],
  );

  const onReorderProjectDocks = useCallback((ids: string[]) => {
    setProjectDocks((prev) =>
      mapProjectDock(prev, projectCwdRef.current, (dock) =>
        reorderDockTerminals(dock, orderByIds(dock.pane.files, ids)),
      ),
    );
  }, []);

  const onCloseProjectDock = useCallback((fileId: string) => {
    const dock = findProjectDock(projectDocksRef.current, projectCwdRef.current);
    const file = dock?.pane.files.find((entry) => entry.id === fileId);
    if (!file) return;
    const finishClose = () => {
      setProjectDocks((prev) =>
        mapProjectDock(prev, projectCwdRef.current, (entry) => closeTerminalInDock(entry, fileId)),
      );
    };
    void confirmCloseTerminal(file).then((ok) => ok && finishClose());
  }, []);

  const onTerminalMetaChange = useCallback((fileId: string, patch: TerminalMetaPatch) => {
    setProjectDocks((prev) => patchProjectDocks(prev, fileId, patch));
    setTabs((prev) => prev.map((tab) => updateTerminalTab(tab, fileId, patch)));
  }, []);

  const onToggleRunningTerminal = useCallback(
    (fileId: string) => {
      const dock = projectDocksRef.current.find((entry) =>
        entry.pane.files.some((file) => file.id === fileId),
      );
      if (dock) {
        if (dock.open) {
          setProjectDocks((prev) =>
            mapProjectDock(prev, dock.projectPath, (entry) => withDockOpen(entry, false)),
          );
          setProjectDockFocused(false);
          return;
        }
        setProjectDocks((prev) =>
          mapProjectDock(prev, dock.projectPath, (entry) =>
            withDockOpen(selectDockTerminal(entry, fileId), true),
          ),
        );
        focusProjectDock();
        return;
      }
      for (const tab of tabsRef.current) {
        for (const pane of tab.terminalPanes ?? []) {
          if (!pane.files.some((file) => file.id === fileId)) continue;
          const showing =
            activeTabIdRef.current === tab.id &&
            tab.focusedId === pane.id &&
            pane.activeFileId === fileId;
          if (showing) {
            setComposerFocused(true);
            setProjectDockFocused(false);
            return;
          }
          setActiveTabId(tab.id);
          setTabs((prev) =>
            prev.map((entry) => {
              if (entry.id !== tab.id) return entry;
              return withSurfacePanes(
                { ...entry, focusedId: pane.id },
                "terminal",
                (entry.terminalPanes ?? []).map((item) =>
                  item.id === pane.id ? { ...item, activeFileId: fileId } : item,
                ),
              );
            }),
          );
          setProjectDockFocused(false);
          setComposerFocused(false);
          return;
        }
      }
    },
    [focusProjectDock],
  );

  const onNewTerminalTab = useCallback(() => {
    onOpenTerminal(active?.cwd ?? projectCwd, true);
  }, [active?.cwd, onOpenTerminal, projectCwd]);

  const onCloseTab = useCallback(
    (id: string, opts?: { confirmedTerminalIds?: string[] }) => {
      const current = tabsRef.current;
      const index = current.findIndex((t) => t.id === id);
      if (index < 0) return;
      const closePlan = planWorkspaceTabClose({
        tabs: current,
        sessions: sessionsRef.current,
        closingTabId: id,
        scope: tabCloseScope,
      });
      if (closePlan.action === "keep") return;
      const closing = current[index];
      const closingFiles = [
        ...closing.editorPanes.flatMap((pane) => pane.files),
        ...(closing.terminalPanes ?? []).flatMap((pane) => pane.files),
      ];
      const unsaved = closingFiles.filter(
        (file) => isFilesystemTab(file) && dirtyFilesRef.current.has(file.id),
      );
      const confirmed = new Set(opts?.confirmedTerminalIds ?? []);
      const terminals = closingFiles.filter((file) => file.terminal && !confirmed.has(file.id));

      const finishClose = () => {
        const nextActiveTabId = closePlan.nextActiveTabId;
        const next = current.filter((t) => t.id !== id);
        const gone = new Set(
          leafIds(closing.layout).filter((paneId) =>
            sessionsRef.current.some((session) => session.id === paneId),
          ),
        );
        for (const sessionId of gone) {
          persistSession(sessionsRef.current.find((s) => s.id === sessionId));
        }
        setDirtyFiles((prev) => {
          const updated = new Set(prev);
          for (const file of closingFiles) updated.delete(file.id);
          return updated;
        });
        setTabs(next);
        if (id === activeTabIdRef.current && nextActiveTabId) {
          activateTab(nextActiveTabId);
        }
        void refreshHistory(sidebarCwd);
      };

      void (async () => {
        if (unsaved.length > 0) {
          const ok = await confirmDiscardUnsaved("Close this tab with unsaved files?");
          if (!ok) return;
        }
        if (terminals.length > 0) {
          const ok = await confirmCloseTerminals(terminals);
          if (!ok) return;
        }
        finishClose();
      })();
    },
    [activateTab, persistSession, refreshHistory, sidebarCwd, tabCloseScope],
  );

  const onCloseOtherTabs = useCallback(() => {
    const current = tabsRef.current;
    const activeId = activeTabIdRef.current;
    const closing = current.filter((tab) => tab.id !== activeId);
    if (!current.some((tab) => tab.id === activeId) || closing.length === 0) return;

    const closingIds = new Set(closing.map((tab) => tab.id));
    const closingFiles = closing.flatMap((tab) => [
      ...tab.editorPanes.flatMap((pane) => pane.files),
      ...(tab.terminalPanes ?? []).flatMap((pane) => pane.files),
    ]);
    const unsaved = closingFiles.filter(
      (file) => isFilesystemTab(file) && dirtyFilesRef.current.has(file.id),
    );
    const terminals = closingFiles.filter((file) => file.terminal);

    const finishClose = () => {
      const sessionIds = new Set(
        closing.flatMap((tab) =>
          leafIds(tab.layout).filter((paneId) =>
            sessionsRef.current.some((session) => session.id === paneId),
          ),
        ),
      );
      for (const sessionId of sessionIds) {
        persistSession(sessionsRef.current.find((session) => session.id === sessionId));
      }
      setDirtyFiles((prev) => {
        const next = new Set(prev);
        for (const file of closingFiles) next.delete(file.id);
        return next;
      });
      setTabs((prev) => prev.filter((tab) => tab.id === activeId || !closingIds.has(tab.id)));
      void refreshHistory(sidebarCwd);
    };

    void (async () => {
      if (unsaved.length > 0) {
        const ok = await confirmDiscardUnsaved("Close other tabs with unsaved files?");
        if (!ok) return;
      }
      if (terminals.length > 0) {
        const ok = await confirmCloseTerminals(terminals);
        if (!ok) return;
      }
      finishClose();
    })();
  }, [persistSession, refreshHistory, sidebarCwd]);

  const onCloseFile = useCallback(
    (paneId: string, fileId: string) => {
      const tab = tabsRef.current.find((entry) => findSurfacePane(entry, paneId));
      if (!tab) return;
      const found = findSurfacePane(tab, paneId);
      if (!found) return;
      const { kind, pane } = found;
      const index = pane.files.findIndex((file) => file.id === fileId);
      if (index < 0) return;
      const file = pane.files[index];
      const needsUnsavedConfirm = isFilesystemTab(file) && dirtyFilesRef.current.has(fileId);

      const finishClose = () => {
        const files = pane.files.filter((entry) => entry.id !== fileId);
        let nextFocus = tab.focusedId;
        let nextLayout = tab.layout;
        let nextPanes = surfacePanes(tab, kind);
        if (files.length > 0) {
          nextFocus = paneId;
          const activeFileId =
            pane.activeFileId === fileId
              ? files[Math.min(index, files.length - 1)].id
              : pane.activeFileId;
          nextPanes = nextPanes.map((entry) =>
            entry.id === paneId ? { ...entry, files, activeFileId } : entry,
          );
        } else {
          const sibling = siblingLeafId(tab.layout, paneId);
          const withoutPane = removePane(tab.layout, paneId);
          if (!withoutPane) {
            setDirtyFiles((prev) => {
              const next = new Set(prev);
              next.delete(fileId);
              return next;
            });
            const closePlan = planWorkspaceTabClose({
              tabs: tabsRef.current,
              sessions: sessionsRef.current,
              closingTabId: tab.id,
              scope: tabCloseScope,
            });
            if (closePlan.action === "close") {
              onCloseTab(tab.id, file.terminal ? { confirmedTerminalIds: [fileId] } : undefined);
              return;
            }
            const seed = sessionsRef.current[0];
            const session = newSession(
              seed?.harness ?? "claude",
              file.cwd || projectCwd,
              seed?.model,
              seed?.runtimeMode,
              seed?.modelSettings,
            );
            setSessions((prev) => [...prev, session]);
            setTabs((prev) =>
              prev.map((entry) =>
                entry.id === tab.id
                  ? {
                      ...entry,
                      layout: leaf(session.id),
                      focusedId: session.id,
                      editorPanes: [],
                      terminalPanes: [],
                      diffOpen: false,
                      diffFocused: false,
                    }
                  : entry,
              ),
            );
            setComposerFocused(true);
            return;
          }
          nextLayout = withoutPane;
          nextFocus =
            tab.focusedId === paneId ? (sibling ?? firstLeafId(withoutPane)) : tab.focusedId;
          nextPanes = nextPanes.filter((entry) => entry.id !== paneId);
        }

        setTabs((prev) =>
          prev.map((entry) =>
            entry.id === tab.id
              ? withSurfacePanes(
                  {
                    ...entry,
                    layout: nextLayout,
                    focusedId: nextFocus,
                  },
                  kind,
                  nextPanes,
                )
              : entry,
          ),
        );
        setDirtyFiles((prev) => {
          const next = new Set(prev);
          next.delete(fileId);
          return next;
        });
        if (tab.id === activeTabId && files.length === 0) {
          setComposerFocused(sessionsRef.current.some((session) => session.id === nextFocus));
        }
      };

      void (async () => {
        if (needsUnsavedConfirm) {
          const ok = await confirmDiscardUnsaved(`Close ${basename(file.path)} without saving?`);
          if (!ok) return;
        }
        if (file.terminal) {
          const ok = await confirmCloseTerminal(file);
          if (!ok) return;
        }
        finishClose();
      })();
    },
    [activeTabId, onCloseTab, projectCwd, tabCloseScope],
  );

  const onClearTabSession = useCallback(
    (id: string) => {
      const tab = tabs.find((entry) => entry.id === id);
      if (!tab || isBlankWorkspaceTab(tab, sessionsRef.current)) return;

      const closingFiles = [
        ...tab.editorPanes.flatMap((pane) => pane.files),
        ...(tab.terminalPanes ?? []).flatMap((pane) => pane.files),
      ];
      const unsaved = closingFiles.filter(
        (file) => isFilesystemTab(file) && dirtyFilesRef.current.has(file.id),
      );

      const oldSessionId = leafIds(tab.layout).find((paneId) =>
        sessionsRef.current.some((session) => session.id === paneId),
      );
      const oldSession = sessionsRef.current.find((session) => session.id === oldSessionId);
      if (!oldSession) return;

      const finishClear = () => {
        persistSession(oldSession);

        const session = newSession(
          oldSession.harness,
          oldSession.cwd,
          oldSession.model,
          oldSession.runtimeMode,
          oldSession.modelSettings,
        );

        setSessions((prev) => [...prev, session]);
        setDirtyFiles((prev) => {
          const updated = new Set(prev);
          for (const file of closingFiles) updated.delete(file.id);
          return updated;
        });
        setTabs((prev) =>
          prev.map((entry) =>
            entry.id === id
              ? {
                  ...entry,
                  layout: leaf(session.id),
                  focusedId: session.id,
                  editorPanes: [],
                  terminalPanes: [],
                  diffOpen: false,
                  diffFocused: false,
                }
              : entry,
          ),
        );
        setComposerFocused(true);
        void refreshHistory(sidebarCwd);
      };

      if (unsaved.length === 0) {
        finishClear();
        return;
      }
      void confirmDiscardUnsaved("Close this conversation with unsaved files?").then(
        (ok) => ok && finishClear(),
      );
    },
    [tabs, persistSession, refreshHistory, sidebarCwd],
  );

  const onClosePane = useCallback(
    (sessionId?: string) => {
      if (sessionId === undefined && projectDockFocused) {
        const dock = findProjectDock(projectDocksRef.current, projectCwdRef.current);
        if (dock) {
          onCloseProjectDock(dock.pane.activeFileId);
          return;
        }
      }
      if (!activeTab) return;
      const focusedSurface = findSurfacePane(activeTab, activeTab.focusedId);
      if (sessionId === undefined && focusedSurface) {
        onCloseFile(focusedSurface.pane.id, focusedSurface.pane.activeFileId);
        return;
      }
      const closingId = sessionId ?? activeTab.focusedId;
      const ids = leafIds(activeTab.layout);
      const sessionIds = ids.filter((paneId) =>
        sessionsRef.current.some((session) => session.id === paneId),
      );
      if (!sessionIds.includes(closingId)) return;
      const nextTab = closeLeaf(activeTab, closingId);
      if (!nextTab) {
        const closePlan = planWorkspaceTabClose({
          tabs: tabsRef.current,
          sessions: sessionsRef.current,
          closingTabId: activeTab.id,
          scope: tabCloseScope,
        });
        if (closePlan.action === "keep") onClearTabSession(activeTab.id);
        else onCloseTab(activeTab.id);
        return;
      }
      persistSession(sessionsRef.current.find((s) => s.id === closingId));
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTab.id
            ? { ...t, layout: nextTab.layout, focusedId: nextTab.focusedId }
            : t,
        ),
      );
      if (closingId === activeTab.focusedId) {
        setComposerFocused(
          nextTab && sessionsRef.current.some((session) => session.id === nextTab.focusedId),
        );
      }
      void refreshHistory(sidebarCwd);
    },
    [
      activeTab,
      onCloseFile,
      onCloseProjectDock,
      onCloseTab,
      onClearTabSession,
      persistSession,
      projectDockFocused,
      refreshHistory,
      sidebarCwd,
      tabCloseScope,
    ],
  );

  const deckProjectTabs = useMemo(
    () => deckTabsForActive({ tabs, sessions, activeTabId, projectCwd }),
    [activeTabId, tabs, sessions, projectCwd],
  );

  const onNext = useCallback(() => {
    const index = deckProjectTabs.findIndex((t) => t.id === activeTabId);
    if (index >= 0) activateTab(deckProjectTabs[(index + 1) % deckProjectTabs.length].id);
  }, [activateTab, activeTabId, deckProjectTabs]);

  const onPrev = useCallback(() => {
    const index = deckProjectTabs.findIndex((t) => t.id === activeTabId);
    if (index >= 0) {
      activateTab(
        deckProjectTabs[(index - 1 + deckProjectTabs.length) % deckProjectTabs.length].id,
      );
    }
  }, [activateTab, activeTabId, deckProjectTabs]);

  const onVisitBack = useCallback(() => {
    const openIds = new Set(tabsRef.current.map((tab) => tab.id));
    const pruned = pruneTabVisitHistory(tabVisitRef.current, openIds, activeTabIdRef.current);
    const next = tabVisitBack(pruned);
    if (!next || !openIds.has(next.current)) return;
    tabVisitFromHistoryRef.current = true;
    commitTabVisit(next);
    activateTab(next.current);
  }, [activateTab, commitTabVisit]);

  const onVisitForward = useCallback(() => {
    const openIds = new Set(tabsRef.current.map((tab) => tab.id));
    const pruned = pruneTabVisitHistory(tabVisitRef.current, openIds, activeTabIdRef.current);
    const next = tabVisitForward(pruned);
    if (!next || !openIds.has(next.current)) return;
    tabVisitFromHistoryRef.current = true;
    commitTabVisit(next);
    activateTab(next.current);
  }, [activateTab, commitTabVisit]);

  const onActivate = useCallback(
    (slot: number) => {
      const tab = slot < 0 ? deckProjectTabs[deckProjectTabs.length - 1] : deckProjectTabs[slot];
      if (tab) activateTab(tab.id);
    },
    [activateTab, deckProjectTabs],
  );

  const onFocusPane = useCallback(
    (paneId: string) => {
      setProjectDockFocused(false);
      setTabs((prev) =>
        prev.map((t) =>
          t.id === activeTabId ? { ...t, focusedId: paneId, diffFocused: false } : t,
        ),
      );
      setComposerFocused(sessionsRef.current.some((session) => session.id === paneId));
    },
    [activeTabId],
  );

  const onOpenDiff = useCallback(
    (path?: string) => {
      void (async () => {
        const resolved = path
          ? ((await resolveOpenablePath(gitCwdRef.current, path)) ?? path)
          : undefined;
        if (resolved) rememberOpenedFile(sidebarCwdRef.current, resolved);
        setTabs((prev) =>
          prev.map((tab) => {
            if (tab.id !== activeTabId) return tab;
            if (loadDiffViewer() === "unified") {
              return openChangesTab(tab, sidebarCwdRef.current, resolved);
            }
            if (!resolved) return tab;
            return openEditorTab(tab, newFileTab(resolved, sidebarCwdRef.current, true));
          }),
        );
        onRevealDockSurface("review");
        setComposerFocused(false);
      })();
    },
    [activeTabId, onRevealDockSurface],
  );

  const onOpenCommit = useCallback(
    (commit: GitHistoryCommit) => {
      setTabs((prev) =>
        prev.map((tab) =>
          tab.id === activeTabId
            ? openCommitTab(tab, sidebarCwdRef.current, {
                sha: commit.sha,
                shortSha: commit.shortSha,
                subject: commit.subject,
              })
            : tab,
        ),
      );
      setComposerFocused(false);
    },
    [activeTabId],
  );

  const onShowSourceControl = useCallback(() => {
    onShowDockSurface("review");
  }, [onShowDockSurface]);

  const onToggleChanges = useCallback(() => {
    onShowSourceControl();
  }, [onShowSourceControl]);

  const onReorderTabs = useCallback(
    (ids: string[], movedId?: string) => {
      setTabs((prev) => {
        if (movedId) {
          return applyGroupedReorder(prev, ids, movedId, projectOfTab) ?? prev;
        }
        return orderByIds(prev, ids);
      });
    },
    [projectOfTab],
  );

  const onReorderFiles = useCallback((paneId: string, ids: string[]) => {
    setTabs((prev) =>
      prev.map((tab) => {
        const found = findSurfacePane(tab, paneId);
        if (!found) return tab;
        return withSurfacePanes(
          tab,
          found.kind,
          surfacePanes(tab, found.kind).map((pane) =>
            pane.id === paneId ? { ...pane, files: orderByIds(pane.files, ids) } : pane,
          ),
        );
      }),
    );
  }, []);

  const onMovePane = useCallback((fromId: string, toId: string, edge: PaneEdge) => {
    setTabs((prev) =>
      prev.map((tab) => {
        return leafIds(tab.layout).includes(fromId)
          ? {
              ...tab,
              layout: movePane(tab.layout, fromId, toId, edge),
              focusedId: fromId,
            }
          : tab;
      }),
    );
  }, []);

  const focusOpenSession = useCallback((sessionId: string) => {
    const tab = tabsRef.current.find((entry) => leafIds(entry.layout).includes(sessionId));
    if (!tab) return false;
    setActiveTabId(tab.id);
    setTabs((prev) =>
      prev.map((entry) => (entry.id === tab.id ? { ...entry, focusedId: sessionId } : entry)),
    );
    setComposerFocused(true);
    return true;
  }, []);

  const replaceBlankPaneWithSession = useCallback((session: Session) => {
    const tab =
      tabsRef.current.find((entry) => entry.id === activeTabIdRef.current) ?? tabsRef.current[0];
    if (!tab) return false;

    const paneId = isBlankSession(sessionsRef.current.find((entry) => entry.id === tab.focusedId))
      ? tab.focusedId
      : leafIds(tab.layout).find((id) =>
          isBlankSession(sessionsRef.current.find((entry) => entry.id === id)),
        );
    if (!paneId || paneId === session.id) return false;

    lastPersisted.current.delete(paneId);
    {
      const blank = sessionsRef.current.find((entry) => entry.id === paneId);
      if (blank) void forgetHarnessSession(blank.harness, paneId, sessionHostId(blank));
    }
    setSessions((prev) => {
      const next = prev.filter((entry) => entry.id !== paneId);
      return next.some((entry) => entry.id === session.id) ? next : [...next, session];
    });
    setTabs((prev) =>
      prev.map((entry) =>
        entry.id === tab.id
          ? {
              ...entry,
              layout: replaceLeafId(entry.layout, paneId, session.id),
              focusedId: session.id,
            }
          : entry,
      ),
    );
    setActiveTabId(tab.id);
    setComposerFocused(true);
    return true;
  }, []);

  const ensureOpenSession = useCallback(
    async (sessionId: string, hostId?: HostId): Promise<Session | null> => {
      const open = sessionsRef.current.find((session) => session.id === sessionId);
      if (open) return open;

      const loaded = await getSession(sessionId, hostId).catch(() => null);
      if (!loaded) {
        void refreshHistory(sidebarCwd);
        return null;
      }
      const restored = await restoreSessionCheckout(loaded);
      if (restored.providerSessionId && isLiveHarness(restored.harness)) {
        bindHarnessSession(
          restored.harness,
          restored.id,
          restored.providerSessionId,
          sessionWorkCwd(restored),
          sessionHostId(restored),
        );
      }
      lastPersisted.current.set(restored.id, persistFingerprint(restored));
      if (!sessionsRef.current.some((session) => session.id === restored.id)) {
        const next = [...sessionsRef.current, restored];
        sessionsRef.current = next;
        setSessions(next);
      }
      return restored;
    },
    [refreshHistory, sidebarCwd],
  );

  /** Resolves false when the row cannot be loaded, so a caller can fall back. */
  const onSelectHistorySession = useCallback(
    async (sessionId: string, hostId?: HostId): Promise<boolean> => {
      if (focusOpenSession(sessionId)) return true;
      const session = await ensureOpenSession(sessionId, hostId);
      if (!session) return false;
      if (replaceBlankPaneWithSession(session)) return true;
      const tab = newTab(session.id);
      appendTab(tab, session.cwd);
      setActiveTabId(tab.id);
      setComposerFocused(true);
      return true;
    },
    [appendTab, ensureOpenSession, focusOpenSession, replaceBlankPaneWithSession],
  );

  const onPlaceSessionOnPane = useCallback(
    async (sessionId: string, targetId: string, edge: PaneEdge) => {
      if (sessionId === targetId) return;
      const targetTab = tabsRef.current.find((tab) => leafIds(tab.layout).includes(targetId));
      if (!targetTab) return;

      const alreadyHere = leafIds(targetTab.layout).includes(sessionId);
      if (!alreadyHere) {
        const session = await ensureOpenSession(sessionId);
        if (!session) return;
      }

      const tab = tabsRef.current.find((entry) => entry.id === targetTab.id);
      if (!tab || !leafIds(tab.layout).includes(targetId)) return;

      const replaceTarget =
        !leafIds(tab.layout).includes(sessionId) &&
        isBlankSession(sessionsRef.current.find((entry) => entry.id === targetId));

      if (replaceTarget) {
        lastPersisted.current.delete(targetId);
        const blank = sessionsRef.current.find((entry) => entry.id === targetId);
        if (blank) void forgetHarnessSession(blank.harness, targetId, sessionHostId(blank));
      }

      const result = applyPlaceSessionOnPane({
        tabs: tabsRef.current,
        sessions: sessionsRef.current,
        sessionId,
        targetId,
        edge,
        replaceTarget,
        scope: tabCloseScope,
        createReplacement: (seed) =>
          newDefaultSession(seed?.cwd ?? projectCwdRef.current, seed?.runtimeMode),
      });
      if (!result) return;

      sessionsRef.current = result.sessions;
      tabsRef.current = result.tabs;
      setSessions(result.sessions);
      setTabs(result.tabs);
      setActiveTabId(result.activeTabId);
      setProjectDockFocused(false);
      setComposerFocused(true);
    },
    [ensureOpenSession, tabCloseScope],
  );

  const onRenameHistorySession = useCallback(
    async (sessionId: string, displayTitle: string) => {
      const trimmed = displayTitle.trim();
      if (!trimmed) return;

      const open = sessionsRef.current.find((session) => session.id === sessionId);
      if (open) {
        const title = formatSessionTitle(open.harness, trimmed);
        const updated = { ...open, title };
        setSessions((prev) =>
          prev.map((session) => (session.id === sessionId ? updated : session)),
        );
        persistSession(updated);
      } else {
        const restored = await getSession(sessionId).catch(() => null);
        if (!restored) {
          void refreshHistory(sidebarCwd);
          return;
        }
        const updated = {
          ...restored,
          title: formatSessionTitle(restored.harness, trimmed),
        };
        await upsertSession(updated).catch(() => undefined);
        lastPersisted.current.set(sessionId, persistFingerprint(updated));
      }
      void refreshHistory(sidebarCwd);
    },
    [persistSession, refreshHistory, sidebarCwd],
  );

  const onRemoveHistorySession = useCallback(
    async (sessionId: string, mode: "archive" | "delete") => {
      if (removingSessionIds.current.has(sessionId)) return;
      const open = sessionsRef.current.find((session) => session.id === sessionId);
      const summary = history.find((entry) => entry.id === sessionId);
      const seed = open ?? summary;
      const label = seed ? sessionDisplayTitle(seed.title, seed.harness) : "this session";
      if (mode === "delete") {
        const confirmed = await ask(`Delete “${label}”? This conversation cannot be recovered.`, {
          title: "Delete conversation",
          kind: "warning",
        });
        if (!confirmed) return;
      }

      removingSessionIds.current.add(sessionId);
      pendingPersist.current.delete(sessionId);
      let savedSummary: SessionSummary | undefined;
      try {
        await runSessionRemoval({
          sessionId,
          scope: tabCloseScope,
          readWorkspace: () => ({
            tabs: tabsRef.current,
            sessions: sessionsRef.current,
            activeTabId: activeTabIdRef.current,
            dirtyFiles: dirtyFilesRef.current,
          }),
          createReplacement: (latest) =>
            newSession(
              latest?.harness ?? seed?.harness ?? "cursor",
              latest?.cwd ?? seed?.cwd ?? sidebarCwd,
              latest?.model ?? seed?.model,
              latest?.runtimeMode ?? seed?.runtimeMode,
              latest?.modelSettings ?? open?.modelSettings,
            ),
          confirmClose: async (closedTabs) => {
            const files = filesInWorkspaceTabs(closedTabs);
            const unsaved = files.some(
              (file) => isFilesystemTab(file) && dirtyFilesRef.current.has(file.id),
            );
            if (
              unsaved &&
              !(await confirmDiscardUnsaved(
                `${mode === "archive" ? "Archive" : "Delete"} this conversation with unsaved files?`,
              ))
            )
              return false;
            const terminals = files.filter((file) => file.terminal);
            return terminals.length === 0 || (await confirmCloseTerminals(terminals));
          },
          stop: async () => {
            await stopSessionForRemoval(sessionId);
          },
          updateSession: (stopped) => {
            const next = sessionsRef.current.map((session) =>
              session.id === sessionId ? stopped : session,
            );
            sessionsRef.current = next;
            setSessions(next);
          },
          persist: async (latest) => {
            if (mode === "delete") {
              await deleteSession(sessionId);
              return;
            }
            if (latest && shouldPersistSession(latest)) {
              const saved = await upsertSession(latest);
              if (!saved) throw new Error("The conversation could not be saved.");
              savedSummary = saved;
            }
            await setSessionArchived(sessionId, true);
          },
          commit: (removal) => {
            const latest = sessionsRef.current.find((session) => session.id === sessionId);
            const harnesses: HarnessId[] = latest
              ? sessionChildHarnesses(latest)
              : [seed?.harness ?? "cursor"];
            for (const harness of harnesses) {
              void forgetHarnessSession(harness, sessionId);
            }
            lastPersisted.current.delete(sessionId);
            pendingPersist.current.delete(sessionId);
            const closingFiles = filesInWorkspaceTabs(removal.closedTabs);
            setDirtyFiles((current) => {
              const next = new Set(current);
              for (const file of closingFiles) next.delete(file.id);
              return next;
            });
            sessionsRef.current = removal.sessions;
            tabsRef.current = removal.tabs;
            setSessions(removal.sessions);
            setTabs(removal.tabs);
            if (removal.activeTabId !== activeTabIdRef.current) {
              activateTab(removal.activeTabId);
            }
            const activeTab = removal.tabs.find((tab) => tab.id === removal.activeTabId);
            setComposerFocused(
              removal.sessions.some((session) => session.id === activeTab?.focusedId),
            );
            if (mode === "archive") {
              const archived = savedSummary ?? summary ?? (latest && summaryFromSession(latest));
              if (archived) {
                setHistory((current) =>
                  mergeHistorySummary(current, { ...archived, archived: true }),
                );
              }
            } else {
              setHistory((current) => current.filter((entry) => entry.id !== sessionId));
              void refreshHistory(sidebarCwd);
            }
          },
        });
      } catch (error) {
        const detail = error instanceof Error ? error.message : String(error);
        void message(`Could not ${mode} this conversation.\n\n${detail}`, {
          title: "wavex",
          kind: "error",
        });
      } finally {
        removingSessionIds.current.delete(sessionId);
      }
    },
    [activateTab, history, refreshHistory, sidebarCwd, stopSessionForRemoval, tabCloseScope],
  );

  const onArchiveHistorySession = useCallback(
    async (sessionId: string, archived: boolean) => {
      if (archived) return onRemoveHistorySession(sessionId, "archive");
      if (removingSessionIds.current.has(sessionId)) return;
      try {
        await setSessionArchived(sessionId, false);
        setHistory((current) =>
          current.map((entry) => (entry.id === sessionId ? { ...entry, archived: false } : entry)),
        );
      } catch (error) {
        void message(`Could not unarchive this conversation.\n\n${String(error)}`, {
          title: "wavex",
          kind: "error",
        });
      }
    },
    [onRemoveHistorySession],
  );

  const onPinHistorySession = useCallback(async (sessionId: string, pinned: boolean) => {
    const open = sessionsRef.current.find((session) => session.id === sessionId);
    if (open && shouldPersistSession(open)) {
      await upsertSession(open).catch(() => undefined);
    }
    await setSessionPinned(sessionId, pinned).catch(() => undefined);
    setHistory((current) => {
      const existing = current.find((entry) => entry.id === sessionId);
      if (existing) {
        return mergeProjectHistorySummary(current, { ...existing, pinned });
      }
      if (!open) return current;
      return mergeProjectHistorySummary(current, {
        ...summaryFromSession(open),
        pinned,
      });
    });
  }, []);

  const onDeleteHistorySession = useCallback(
    (sessionId: string) => onRemoveHistorySession(sessionId, "delete"),
    [onRemoveHistorySession],
  );

  const onFocusDir = useCallback(
    (dir: FocusDir) => {
      if (!activeTab) return;
      const next = neighborLeafId(activeTab.layout, activeTab.focusedId, dir);
      if (next) onFocusPane(next);
    },
    [activeTab, onFocusPane],
  );

  const onRatio = useCallback((tabId: string, splitId: string, index: number, ratio: number) => {
    setTabs((prev) =>
      prev.map((t) =>
        t.id === tabId ? { ...t, layout: setSplitRatio(t.layout, splitId, index, ratio) } : t,
      ),
    );
  }, []);

  /**
   * A group only holds tabs that share one project, so a tab whose focused
   * pane just moved to another project drops out of the group it was in.
   */
  const dropTabFromForeignGroup = useCallback(
    (sessionId: string, cwd: string) => {
      setTabs((prev) => {
        const tab = prev.find((t) => leafIds(t.layout).includes(sessionId));
        // The tab's visible project follows its focused pane; a background
        // pane changing project doesn't change what the group check should see.
        if (!tab?.groupId || tab.focusedId !== sessionId) return prev;
        const newProject = projectName(cwd);
        const othersProject = tabGroupProject(
          prev.filter((t) => t.id !== tab.id),
          tab.groupId,
          projectOfTab,
        );
        if (othersProject && newProject && othersProject !== newProject) {
          return removeTabFromGroup(prev, tab.id);
        }
        return prev;
      });
    },
    [projectOfTab],
  );

  const onCwdChange = useCallback(
    (sessionId: string, cwd: string) => {
      const normalized = normalizeProjectPath(cwd);
      const current = sessionsRef.current.find((s) => s.id === sessionId);
      const previous = current?.cwd;
      // Threads stay bound to their project. Switching from the composer opens a
      // new tab instead of retargeting the conversation.
      if (
        current &&
        previous &&
        looksLikeProject(previous) &&
        !sameProjectPath(previous, normalized) &&
        !isBlankSession(current)
      ) {
        setProjectCwd(normalized);
        setRecents(rememberProject(normalized));
        const session = newSession(
          current.harness,
          normalized,
          current.model,
          current.runtimeMode,
          current.modelSettings,
        );
        const tab = newTab(session.id);
        setSessions((prev) => [...prev, session]);
        appendTab(tab, normalized);
        setActiveTabId(tab.id);
        setComposerFocused(true);
        return;
      }
      if (previous && !sameProjectPath(previous, normalized) && previous !== "~") {
        void keepSessionChanges(sessionId, previous).catch(() => undefined);
      }
      setProjectCwd(normalized);
      setRecents(rememberProject(normalized));
      setSessions((prev) =>
        prev.map((s) =>
          s.id === sessionId
            ? { ...s, cwd: normalized, branch: undefined, worktreeCwd: undefined }
            : s,
        ),
      );
      // The session's project just moved in place.
      dropTabFromForeignGroup(sessionId, normalized);
      notifyReviewChanged(sessionId);
    },
    [appendTab, dropTabFromForeignGroup],
  );

  const onBranchChange = useCallback(
    (sessionId: string) => {
      notifyGitChanged();
      const current = sessionsRef.current.find((s) => s.id === sessionId);
      if (!current || (!current.branch && !current.worktreeCwd)) return;
      if (current.worktreeCwd && current.providerSessionId) {
        void forgetHarnessSession(current.harness, sessionId, sessionHostId(current));
      }
      const next = {
        ...current,
        branch: undefined,
        worktreeCwd: undefined,
        ...(current.worktreeCwd ? { providerSessionId: undefined } : {}),
      };
      setSessions((prev) => prev.map((s) => (s.id === sessionId ? next : s)));
      persistSession(next);
      notifyReviewChanged(sessionId);
    },
    [persistSession],
  );

  const applyProjectSwitch = useCallback(
    (normalized: string, rows: SessionSummary[]) => {
      const plan = planProjectSwitch({
        tabs: tabsRef.current,
        sessions: sessionsRef.current,
        activeTabId: activeTabIdRef.current,
        rows,
        path: normalized,
      });
      if (plan.kind === "stay") return;
      if (plan.kind === "retargetBlank") {
        onCwdChange(plan.sessionId, normalized);
        return;
      }

      setRecents(rememberProject(normalized));
      // Both of these land on a tab, and the project follows the tab that is
      // active. Moving the project first would only put the rail ahead of a
      // conversation still being read from the store.
      if (plan.kind === "focusTab") {
        activateTab(plan.tabId);
        return;
      }
      if (plan.kind === "openSession") {
        void onSelectHistorySession(plan.sessionId, plan.hostId).then((opened) => {
          // The conversation may have landed in a blank pane of a tab that
          // still belongs to the project being left.
          if (opened) dropTabFromForeignGroup(plan.sessionId, normalized);
          // A row the store cannot load leaves the switch with nothing to
          // show, so fall back to the project's empty state.
          else applyProjectSwitchRef.current(normalized, []);
        });
        return;
      }

      const activeWorkspace = tabsRef.current.find((entry) => entry.id === activeTabIdRef.current);
      const seed =
        (activeWorkspace
          ? sessionsRef.current.find((session) => session.id === activeWorkspace.focusedId)
          : undefined) ?? sessionsRef.current[0];
      const session = newSession(
        seed?.harness ?? "claude",
        normalized,
        seed?.model,
        seed?.runtimeMode,
        seed?.modelSettings,
      );
      const tab = newTab(session.id);
      setProjectCwd(normalized);
      setSessions((prev) => [...prev, session]);
      appendTab(tab, normalized);
      setActiveTabId(tab.id);
      setComposerFocused(true);
    },
    [activateTab, appendTab, dropTabFromForeignGroup, onCwdChange, onSelectHistorySession],
  );
  const applyProjectSwitchRef = useRef(applyProjectSwitch);
  applyProjectSwitchRef.current = applyProjectSwitch;

  /**
   * Only the newest switch may land. Listing a project's sessions can take a
   * moment, and a second click while the first is in flight would otherwise
   * open the project the user already moved on from.
   */
  const projectSwitchToken = useRef(0);

  const onSelectProject = useCallback(
    (path: string) => {
      closeSurfaces();
      const normalized = normalizeProjectPath(path);
      if (!looksLikeProject(normalized)) return;

      const cached = historyRef.current.filter((entry) => sameProjectPath(entry.cwd, normalized));
      if (cached.length > 0 || loadedProjectsRef.current.has(normalized)) {
        applyProjectSwitch(normalized, cached);
        return;
      }

      // A project opened for the first time this run has no cached rows yet,
      // and deciding without them would make a new session for a project that
      // is full of conversations.
      const token = (projectSwitchToken.current += 1);
      void listSessionsByProject(normalized)
        .then((rows) => {
          if (token !== projectSwitchToken.current) return;
          setHistory((current) => replaceProjectHistory(current, normalized, rows));
          setLoadedProjects((prev) =>
            prev.has(normalized) ? prev : new Set(prev).add(normalized),
          );
          applyProjectSwitch(normalized, rows);
        })
        .catch(() => {
          if (token !== projectSwitchToken.current) return;
          applyProjectSwitch(normalized, []);
        });
    },
    [applyProjectSwitch],
  );

  const pickLocalProject = useCallback(async () => {
    setHostPickerOpen(false);
    const path = await pickFolder();
    if (path) onSelectProject(path);
  }, [onSelectProject]);

  /**
   * The native folder dialog only sees this machine's disk. Once a host is
   * paired, the choice of machine has to come first, so the picker asks which
   * one — and an install that has never paired one goes straight to the dialog
   * it always opened.
   */
  const pickProject = useCallback(async () => {
    if (getConnectSnapshot().hosts.length > 0) {
      setHostPickerOpen(true);
      return;
    }
    await pickLocalProject();
  }, [pickLocalProject]);

  const onRemoveProject = useCallback(
    (path: string, options: { purgeData: boolean }) => {
      const normalized = normalizeProjectPath(path);
      const wasCurrent = sameProjectPath(projectCwdRef.current, normalized);
      const remaining = options.purgeData ? forgetProject(normalized) : archiveProject(normalized);
      setRecents(remaining);

      const tabs = tabsRef.current;
      const sessions = sessionsRef.current;
      const projectTabs = filterTabsForProject(tabs, sessions, normalized);
      const projectTabIds = new Set(projectTabs.map((tab) => tab.id));
      const projectSessions = sessions.filter((session) =>
        sameProjectPath(session.cwd, normalized),
      );
      const projectSessionIds = new Set(projectSessions.map((session) => session.id));

      if (options.purgeData) {
        for (const session of projectSessions) {
          pendingPersist.current.delete(session.id);
          if (session.busy) {
            turnGen.current.set(session.id, (turnGen.current.get(session.id) ?? 0) + 1);
            for (const id of sessionChildHarnesses(session)) {
              void cancelHarnessTurn(id, session.id);
            }
          }
          for (const id of sessionChildHarnesses(session)) {
            void forgetHarnessSession(id, session.id, sessionHostId(session));
          }
          lastPersisted.current.delete(session.id);
        }
        void removeProjectData(normalized);
      } else {
        for (const session of projectSessions) {
          if (session.busy) continue;
          persistSession(session);
          pendingPersist.current.delete(session.id);
          for (const id of sessionChildHarnesses(session)) {
            void forgetHarnessSession(id, session.id, sessionHostId(session));
          }
        }
      }

      let nextTabs = tabs.filter((tab) => !projectTabIds.has(tab.id));
      let nextSessions = sessions.filter((session) => {
        if (!projectSessionIds.has(session.id)) return true;
        return !options.purgeData && session.busy;
      });
      let nextActiveTabId = activeTabIdRef.current;

      if (nextTabs.length === 0) {
        const fallback = nextSessions[0];
        const session = newDefaultSession("~", fallback?.runtimeMode);
        const tab = newTab(session.id);
        nextSessions = [...nextSessions, session];
        nextTabs = [tab];
        nextActiveTabId = tab.id;
      } else if (projectTabIds.has(nextActiveTabId)) {
        nextActiveTabId = nextTabs[0]?.id ?? nextActiveTabId;
      }

      sessionsRef.current = nextSessions;
      tabsRef.current = nextTabs;
      activeTabIdRef.current = nextActiveTabId;
      setSessions(nextSessions);
      setTabs(nextTabs);
      if (nextActiveTabId !== activeTabId) {
        setActiveTabId(nextActiveTabId);
      }
      setDirtyFiles((prev) => {
        const updated = new Set(prev);
        for (const tab of projectTabs) {
          for (const file of [
            ...tab.editorPanes.flatMap((pane) => pane.files),
            ...(tab.terminalPanes ?? []).flatMap((pane) => pane.files),
          ]) {
            updated.delete(file.id);
          }
        }
        return updated;
      });
      setProjectDocks((prev) =>
        prev.filter((dock) => !sameProjectPath(dock.projectPath, normalized)),
      );

      if (wasCurrent) {
        const next = remaining.find((item) => looksLikeProject(item.path));
        if (next) {
          onSelectProject(next.path);
          setProjectCwd(next.path);
        } else {
          setProjectCwd("~");
          setComposerFocused(true);
        }
      }
    },
    [activeTabId, onSelectProject, persistSession],
  );

  const onRestoreProject = useCallback(
    (path: string) => {
      setRecents(rememberProject(path));
      onSelectProject(path);
    },
    [onSelectProject],
  );

  const onFileMoved = useCallback((from: string, to: string) => {
    invalidateProjectFiles();
    setTabs((prev) =>
      prev.map((tab) => {
        return {
          ...tab,
          editorPanes: tab.editorPanes.map((pane) => ({
            ...pane,
            files: pane.files.map((file) =>
              isFilesystemTab(file) ? { ...file, path: rebasePath(file.path, from, to) } : file,
            ),
          })),
        };
      }),
    );
  }, []);

  const onFileDeleted = useCallback((path: string) => {
    invalidateProjectFiles();
    const dropped = new Set<string>();
    for (const tab of tabsRef.current) {
      for (const pane of tab.editorPanes) {
        for (const file of pane.files) {
          if (isFilesystemTab(file) && isEqualOrInside(file.path, path)) {
            dropped.add(file.id);
          }
        }
      }
    }
    setTabs((prev) =>
      prev.map((tab) => dropOpenFiles(tab, (filePath) => isEqualOrInside(filePath, path))),
    );
    if (dropped.size === 0) return;
    setDirtyFiles((prev) => {
      const next = new Set(prev);
      for (const id of dropped) next.delete(id);
      return next;
    });
  }, []);

  const onOpenFile = useCallback<OpenFileFn>(
    (path, navigation) => {
      void (async () => {
        const resolved = (await resolveOpenablePath(gitCwdRef.current, path)) ?? path;
        rememberOpenedFile(sidebarCwdRef.current, resolved);
        const tab = tabsRef.current.find((entry) => entry.id === activeTabId);
        if (!tab) return;
        const file = newFileTab(resolved, sidebarCwdRef.current);
        setTabs((prev) =>
          prev.map((entry) => (entry.id === tab.id ? openEditorTab(entry, file) : entry)),
        );
        if (navigation) {
          editorNavigationToken.current += 1;
          setEditorNavigation({
            path: resolved,
            ...navigation,
            token: editorNavigationToken.current,
          });
        }
        setComposerFocused(false);
      })();
    },
    [activeTabId],
  );

  /**
   * Carry out a rename the server planned.
   *
   * The edits address the files as they are on disk. A file with unsaved
   * changes would have those changes overwritten, so the rename stops instead
   * of silently choosing one of the two versions.
   */
  const applyRenameEdit = useCallback(
    async (symbol: string, edit: LspWorkspaceEdit): Promise<string | null> => {
      const plan = await planRename(
        symbol,
        edit,
        dirtyFilePaths(tabsRef.current, dirtyFilesRef.current),
        (path) => readTextFile(path).catch(() => null),
      );
      if (!plan.ok) return plan.reason;
      if (plan.files.length === 0) return null;

      const failed: string[] = [];
      for (const file of plan.files) {
        await writeTextFile(file.path, file.text).catch(() => failed.push(basename(file.path)));
      }
      invalidateProjectFiles();
      notifyGitChanged();
      return failed.length > 0 ? `Couldn’t write ${failed.join(", ")}` : null;
    },
    [],
  );

  /**
   * A language server result opens the way anything else does — in the focused
   * editor pane, reusing the tab when the file is already open — and records
   * where it came from so Go Back returns to the call site rather than to
   * whatever tab happened to be behind it.
   */
  const lspCommands = useMemo<LspWorkspaceCommands>(
    () => ({
      goToTarget: (target, origin) => {
        const destination: CodeLocation = {
          path: target.path,
          line: target.line,
          column: target.column,
        };
        codeNavRef.current = {
          history: pushCodeLocation(codeNavRef.current.history, origin, destination),
          current: destination,
        };
        onOpenFile(target.path, { line: target.line, column: target.column });
      },
      showReferences: (symbol, targets) => {
        const tab = tabsRef.current.find((entry) => entry.id === activeTabIdRef.current);
        if (!tab) return;
        const file = newReferencesTab(sidebarCwdRef.current, { symbol, targets });
        setTabs((prev) =>
          prev.map((entry) => (entry.id === tab.id ? openEditorTab(entry, file) : entry)),
        );
        setComposerFocused(false);
      },
      applyWorkspaceEdit: applyRenameEdit,
    }),
    [applyRenameEdit, onOpenFile],
  );

  /**
   * Go Back spends the code navigation history first.
   *
   * A definition jump inside one file, or between two files that are both
   * already open, never changes the workspace tab — so the tab history has
   * nothing to unwind and Back would jump somewhere the user did not come from.
   */
  const codeNavigationStep = useCallback(
    (direction: "back" | "forward") => {
      const openPaths = openEditorPaths(tabsRef.current);
      const history = pruneCodeNavigation(codeNavRef.current.history, openPaths);
      // Only the location this history put the user at is worth remembering on
      // the way past it. Once they have moved somewhere else themselves — a tab
      // click, a search hit — the stored location is no longer where they are,
      // and pushing it onto the forward stack would send Forward somewhere they
      // have never been.
      const current = codeNavRef.current.current;
      const at =
        current && pathKey(current.path) === pathKey(focusedEditorPathRef.current ?? "")
          ? current
          : null;
      const step =
        direction === "back" ? codeNavigationBack(history, at) : codeNavigationForward(history, at);
      if (!step) {
        codeNavRef.current = { ...codeNavRef.current, history };
        return false;
      }
      codeNavRef.current = { history: step.history, current: step.location };
      onOpenFile(step.location.path, {
        line: step.location.line,
        column: step.location.column,
      });
      return true;
    },
    [onOpenFile],
  );

  const codeNavigationStepRef = useRef(codeNavigationStep);
  codeNavigationStepRef.current = codeNavigationStep;

  const onOpenPlan = useCallback(
    (sessionId: string, blockId: string) => {
      const tab = tabsRef.current.find((entry) => entry.id === activeTabId);
      const session = sessionsRef.current.find((entry) => entry.id === sessionId);
      const block = session?.blocks.find((entry) => entry.id === blockId);
      if (!tab || !session || !block) return;
      const file = newPlanTab(session.id, block.id, planTitle(block.text), session.cwd);
      setTabs((prev) =>
        prev.map((entry) => (entry.id === tab.id ? openEditorTab(entry, file) : entry)),
      );
      setComposerFocused(false);
    },
    [activeTabId],
  );

  const onOpenSubagent = useCallback(
    (sessionId: string, blockId: string) => {
      const tab = tabsRef.current.find((entry) => entry.id === activeTabId);
      const session = sessionsRef.current.find((entry) => entry.id === sessionId);
      // A subagent card may itself render inside a nested transcript.
      const block = session ? findBlockDeep(session.blocks, blockId) : undefined;
      if (!tab || !session || !block || !block.subagent) return;
      const file = newSubagentTab(
        session.id,
        block.id,
        block.text || block.tool?.title || "Subagent",
        session.cwd,
      );
      setTabs((prev) =>
        prev.map((entry) => (entry.id === tab.id ? openEditorTab(entry, file) : entry)),
      );
      setComposerFocused(false);
    },
    [activeTabId],
  );

  const onFileDirtyChange = useCallback((fileId: string, dirty: boolean) => {
    setDirtyFiles((prev) => {
      if (prev.has(fileId) === dirty) return prev;
      const next = new Set(prev);
      if (dirty) next.add(fileId);
      else next.delete(fileId);
      return next;
    });
  }, []);

  /** The editor reports 0 as it unmounts, so closed tabs drop out on their own. */
  const onFileErrorCountChange = useCallback((fileId: string, count: number) => {
    setFileErrorCounts((prev) => {
      if ((prev.get(fileId) ?? 0) === count) return prev;
      const next = new Map(prev);
      if (count > 0) next.set(fileId, count);
      else next.delete(fileId);
      return next;
    });
  }, []);

  const onSelectFileSurface = useCallback((paneId: string, fileId: string) => {
    setTabs((prev) =>
      prev.map((tab) => {
        const found = findSurfacePane(tab, paneId);
        if (!found) return tab;
        return withSurfacePanes(
          { ...tab, focusedId: paneId },
          found.kind,
          surfacePanes(tab, found.kind).map((pane) =>
            pane.id === paneId ? { ...pane, activeFileId: fileId } : pane,
          ),
        );
      }),
    );
    setComposerFocused(false);
  }, []);

  const onModelChange = useCallback((sessionId: string, harness: HarnessId, model: string) => {
    const current = sessionsRef.current.find((s) => s.id === sessionId);
    if (!current) return;
    if (isPreparingHandoff(current)) return;
    const resolved = resolveModel(harness, model);
    if (current.modelSettings) {
      saveLastModelSettings(current.modelSettings, "fill");
    }
    const modelSettings = preferredModelSettings(resolved, current.modelSettings);
    const plan = planComposerSwitch(current, harness);
    if (plan.kind === "empty") {
      void forgetHarnessSession(plan.forget, sessionId, sessionHostId(current));
    }
    setSessions((prev) =>
      prev.map((s) => {
        if (s.id !== sessionId) return s;
        const next = withHarnessChoice(s, harness, resolved.id, modelSettings);
        if (plan.kind === "arm") {
          return { ...next, pendingSwitch: plan.pending };
        }
        if (plan.kind === "revert") {
          return {
            ...next,
            pendingSwitch: undefined,
            ...(plan.restoreProviderSessionId
              ? { providerSessionId: plan.restoreProviderSessionId }
              : { providerSessionId: undefined }),
          };
        }
        if (plan.kind === "empty") {
          return { ...next, pendingSwitch: undefined };
        }
        return next;
      }),
    );
  }, []);

  const onModelSettingsChange = useCallback(
    (sessionId: string, modelSettings: Record<string, string>) => {
      saveLastModelSettings(modelSettings);
      setSessions((prev) => prev.map((s) => (s.id === sessionId ? { ...s, modelSettings } : s)));
    },
    [],
  );

  const onRuntimeModeChange = useCallback((sessionId: string, runtimeMode: RuntimeMode) => {
    setSessions((prev) => prev.map((s) => (s.id === sessionId ? { ...s, runtimeMode } : s)));
  }, []);

  const onSubmit = useCallback(
    (
      sessionId: string,
      text: string,
      attachments: Attachment[] = [],
      options?: {
        secondOpinion?: SecondOpinionMeta;
        steer?: boolean;
        queuedPromptId?: string;
        noteCard?: NoteComposerCard;
        handoffCard?: HandoffComposerCard;
        inboxCard?: InboxComposerCard;
        /** Internal retry after the quota confirmation gate. */
        quotaChecked?: boolean;
        quotaFallback?: QuotaFallbackCandidate;
      },
    ) => {
      const current = sessionsRef.current.find((s) => s.id === sessionId);
      if (!current) return;
      const quotaFallback = options?.quotaFallback;
      if (
        !options?.quotaChecked &&
        !quotaFallback &&
        !options?.steer &&
        !current.busy &&
        !current.pendingSwitch
      ) {
        void quotaFallbackForSession(current, sessionHostId(current))
          .then(async (offer) => {
            if (!offer || offer.candidates.length === 0) {
              onSubmit(sessionId, text, attachments, { ...options, quotaChecked: true });
              return;
            }
            const candidate = await confirmQuotaFallback({
              providerLabel: HARNESS_TITLE[current.harness],
              risk: offer.risk,
              candidates: offer.candidates,
              confirm: (prompt) =>
                ask(prompt, {
                  title: "Continue with another provider?",
                  kind: "warning",
                  okLabel: `Continue with ${offer.candidates[0].label}`,
                  cancelLabel: "Stay with current provider",
                }),
            });
            if (!candidate) return;
            onSubmit(sessionId, text, attachments, {
              ...options,
              quotaChecked: true,
              quotaFallback: candidate,
            });
          })
          .catch(() => {
            // Usage probes are advisory; an unexpected probe failure must not
            // block an otherwise valid turn.
            onSubmit(sessionId, text, attachments, { ...options, quotaChecked: true });
          });
        return;
      }
      // A queued row stays queued until this submit actually starts a turn: a
      // preparing handoff, a re-queue, or a no-op must not swallow it.
      if (options?.queuedPromptId) {
        const mode = options.steer ? "steer" : "dispatch";
        if (!queuedPromptForSubmit(queuesRef.current, sessionId, options.queuedPromptId, mode)) {
          return;
        }
      }
      const noteCard = options && "noteCard" in options ? options.noteCard : current.noteCard;
      const handoffCard =
        options && "handoffCard" in options ? options.handoffCard : current.handoffCard;
      const inboxCard = options && "inboxCard" in options ? options.inboxCard : current.inboxCard;
      if (!text.trim() && attachments.length === 0 && !noteCard && !handoffCard) {
        resumingSessions.current.delete(sessionId);
        return;
      }
      if (isPreparingHandoff(current)) {
        resumingSessions.current.delete(sessionId);
        return;
      }
      const workCwd = sessionWorkCwd(current);
      // A worktree cwd is a bare child path, so the machine has to come from
      // the session, not from parsing the directory it happens to run in.
      const workHostId = sessionHostId(current);
      const harnessText = composeNoteMessage(noteCard, text);
      const routedHarness = quotaFallback?.harness ?? current.harness;
      const routedModel = quotaFallback?.model ?? current.model;
      const routedSettings = quotaFallback
        ? preferredModelSettings(resolveModel(routedHarness, routedModel), current.modelSettings)
        : current.modelSettings;

      const pendingSwitch = quotaFallback
        ? {
            from: current.harness,
            fromModel: current.model,
            fromSettings: current.modelSettings,
            ...(current.providerSessionId
              ? { fromProviderSessionId: current.providerSessionId }
              : {}),
          }
        : current.pendingSwitch && current.pendingSwitch.from !== current.harness
          ? current.pendingSwitch
          : null;

      // A follow-up written mid-turn waits in the queue, where it stays visible
      // and removable — unless follow-ups steer. ⌥Enter always tries to steer
      // the running turn instead, where the harness supports it. Steering that
      // is asked for but impossible queues anyway, because the alternative
      // was dropping the message.
      const canSteer = isLiveHarness(current.harness) && canSteerHarness(current.harness);
      if (
        !pendingSwitch &&
        shouldQueuePrompt({
          steerRequested: !!options?.steer,
          busy: !!current.busy,
          canSteer,
          followUpBehavior: loadFollowUpBehavior(),
        })
      ) {
        // Already queued (a steer that landed back here, or a raced dispatch):
        // keep the row where it is instead of duplicating it.
        if (options?.queuedPromptId) return;
        setQueues((prev) =>
          enqueuePrompt(prev, sessionId, {
            id: crypto.randomUUID(),
            text,
            attachments,
            queuedAt: Date.now(),
            noteCard,
            handoffCard,
            inboxCard,
          }),
        );
        // The chips moved into the queue; the composer must not send them twice.
        setSessions((prev) =>
          prev.map((s) =>
            s.id === sessionId
              ? { ...s, inboxCard: undefined, noteCard: undefined, handoffCard: undefined }
              : s,
          ),
        );
        return;
      }

      // A stop pauses everything queued behind it, so writing a fresh prompt
      // does not release the queue. Only resuming does.
      if (queuedFor(queuesRef.current, sessionId).length === 0) {
        stoppedSessions.current.delete(sessionId);
      }
      if (options?.queuedPromptId) {
        setQueues((prev) => removeQueuedPrompt(prev, sessionId, options.queuedPromptId as string));
      }

      if (current.busy && !pendingSwitch) {
        const visible = displayAttachments(attachments);
        const cards = userTurnCards(noteCard);
        setSessions((prev) =>
          prev.map((s) =>
            s.id === sessionId
              ? appendSteerUser(
                  {
                    ...s,
                    inboxCard: undefined,
                    noteCard: undefined,
                    handoffCard: undefined,
                  },
                  text,
                  visible,
                  cards,
                )
              : s,
          ),
        );
        void (async () => {
          try {
            const prepared = await prepareAttachments(attachments);
            const prompt = await preparePrompt(harnessText, {
              harness: current.harness,
              cwd: workCwd,
              hostId: workHostId,
            });
            await steerHarnessTurn({
              harness: current.harness,
              sessionId,
              hostId: workHostId,
              cwd: workCwd,
              model: current.model,
              modelSettings: current.modelSettings,
              text: prompt,
              attachments: prepared,
            });
          } catch (error: unknown) {
            const message =
              error instanceof Error
                ? error.message
                : `${current.harness} could not steer the active turn`;
            enqueueHarnessEvent(sessionId, {
              type: "session.error",
              message,
            });
            flushHarnessEvents();
          }
        })();
        return;
      }

      const gen = (turnGen.current.get(sessionId) ?? 0) + 1;
      turnGen.current.set(sessionId, gen);
      const isFirstTurn = current.blocks.length === 0;
      const placeholderTitle = canReplaceSessionTitle(
        current.title,
        routedHarness,
        HARNESS_LABEL[routedHarness],
      );
      const titleSeed =
        isFirstTurn && !current.inboxCard && !current.noteCard && placeholderTitle
          ? titleFromPrompt(text, routedHarness, attachments)
          : current.title;
      const visible = displayAttachments(attachments);
      const card =
        options?.secondOpinion ?? (handoffCard ? handoffTurnCard(handoffCard) : undefined);
      const visibleText = card?.kind === "handoff" ? text : card ? SECOND_OPINION_TITLE : text;
      const cards = userTurnCards(noteCard, card);
      const live = isLiveHarness(routedHarness);
      const queuedHandoff = live && !pendingSwitch ? pendingHandoff(current) : null;

      if (pendingSwitch && current.busy) {
        void cancelHarnessTurn(pendingSwitch.from, sessionId);
      }

      setSessions((prev) =>
        prev.map((s) => {
          if (s.id !== sessionId) return s;
          const titled = isFirstTurn ? titleSeed : s.title;
          const next = {
            ...(quotaFallback
              ? withHarnessChoice(s, routedHarness, routedModel, routedSettings)
              : s),
            inboxCard: undefined,
            noteCard: undefined,
            handoffCard: undefined,
          };
          if (!live) {
            return {
              ...next,
              title: titled,
              pendingSwitch: undefined,
              busy: false,
              blocks: [
                ...next.blocks,
                {
                  id: crypto.randomUUID(),
                  role: "user",
                  text: visibleText,
                  ...(visible.length > 0 ? { attachments: visible } : {}),
                  ...cards,
                },
                {
                  id: crypto.randomUUID(),
                  role: "system",
                  text: `${next.harness} is not connected yet — install and sign in to that provider, then retry.`,
                },
              ],
            };
          }
          if (pendingSwitch) {
            const sealed = stopStreaming({
              ...next,
              title: titled,
              pendingSwitch: undefined,
            });
            return appendUser(
              appendPreparingHandoff(sealed, pendingSwitch.from, next.harness),
              visibleText,
              visible,
              cards,
            );
          }
          return appendUser({ ...next, title: titled }, visibleText, visible, cards);
        }),
      );

      if (isFirstTurn && live && placeholderTitle) {
        void generateHarnessTitle(routedHarness, {
          sessionId,
          cwd: workCwd,
          hostId: workHostId,
          message: harnessText || attachments.map((file) => file.name).join(", "),
        })
          .then((title) => {
            if (!title) return;
            setSessions((prev) =>
              prev.map((s) => {
                if (s.id !== sessionId) return s;
                if (!canReplaceSessionTitle(s.title, s.harness, titleSeed)) {
                  return s;
                }
                return { ...s, title: formatSessionTitle(s.harness, title) };
              }),
            );
          })
          .catch(() => undefined);
      }

      if (!live) {
        if (pendingSwitch) {
          void forgetHarnessSession(pendingSwitch.from, sessionId, workHostId);
        }
        return;
      }

      void (async () => {
        let wrap = handoffCard
          ? {
              from: handoffCard.from,
              to: routedHarness,
              text: handoffCard.brief,
            }
          : queuedHandoff;
        const revealHandoff = (brief: string) => {
          setSessions((prev) =>
            prev.map((s) => {
              if (s.id !== sessionId || !isPreparingHandoff(s)) return s;
              return { ...completeHandoff(s, brief), busy: true };
            }),
          );
        };

        try {
          if (pendingSwitch) {
            let agentText = "";
            const outgoingSession = quotaFallback ? { ...current, pendingSwitch } : current;
            if (shouldAskOutgoingAgent(outgoingSession) && isLiveHarness(pendingSwitch.from)) {
              agentText = await requestOutgoingHandoff({
                harness: pendingSwitch.from,
                sessionId,
                hostId: workHostId,
                cwd: workCwd,
                model: pendingSwitch.fromModel,
                modelSettings: pendingSwitch.fromSettings,
                userRequest: text,
              });
            }
            if (turnGen.current.get(sessionId) !== gen) return;
            const latest = sessionsRef.current.find((s) => s.id === sessionId);
            const brief = chooseHandoffBrief(
              agentText,
              buildDeterministicHandoff(latest ?? current, text),
            );
            // Set the fallback before cleanup: if stopping the outgoing child
            // fails, the catch below can still unlock the preparing divider.
            wrap = { from: pendingSwitch.from, to: routedHarness, text: brief };
            await forgetOutgoingHandoff({
              harness: pendingSwitch.from,
              sessionId,
              hostId: workHostId,
            });
            if (turnGen.current.get(sessionId) !== gen) return;
          }

          await beginSessionTurn(sessionId, workCwd).catch(() => undefined);
          if (turnGen.current.get(sessionId) !== gen) return;
          const prepared = await prepareAttachments(attachments);
          const prompt = await preparePrompt(harnessText, {
            harness: routedHarness,
            cwd: workCwd,
            hostId: workHostId,
          });
          const earlier = queuedHandoff ? userMessagesAfterHandoff(current) : [];
          await sendHarnessTurn({
            harness: routedHarness,
            sessionId,
            hostId: workHostId,
            cwd: workCwd,
            model: routedModel,
            modelSettings: routedSettings,
            runtimeMode: current.runtimeMode,
            text: wrap
              ? wrapHandoffPrompt(wrap.text, wrap.from, prompt.trim() || CONTINUE_PROMPT, earlier)
              : prompt,
            attachments: prepared,
            onEvent: (event) => {
              if (turnGen.current.get(sessionId) !== gen) return;
              if (
                wrap &&
                (event.type === "session.started" || event.type === "session.providerBound")
              ) {
                revealHandoff(wrap.text);
              }
              nudgeOpenEditors(event, workCwd);
              trackSessionEdits(sessionId, workCwd, event);
              enqueueHarnessEvent(sessionId, event);
            },
          });
          if (turnGen.current.get(sessionId) !== gen) return;
          const completedWrap = wrap;
          if (completedWrap) {
            setSessions((prev) =>
              prev.map((s) => {
                if (s.id !== sessionId) return s;
                const ready = isPreparingHandoff(s) ? completeHandoff(s, completedWrap.text) : s;
                return consumeHandoff(ready);
              }),
            );
          }
        } catch (error: unknown) {
          if (turnGen.current.get(sessionId) !== gen) return;
          if (wrap) revealHandoff(wrap.text);
          const message = harnessErrorMessage(error, routedHarness);
          enqueueHarnessEvent(sessionId, {
            type: "session.error",
            message,
          });
        } finally {
          // A stale turn must not flush or publish cleanup for a newer turn.
          // oxlint-disable-next-line no-unsafe-finally
          if (turnGen.current.get(sessionId) !== gen) return;
          flushHarnessEvents();
          setSessions((prev) => prev.map((s) => (s.id === sessionId ? stopStreaming(s) : s)));
          playCue("turnFinished");
          await syncSessionCheckpoint(sessionId, workCwd).catch(() => undefined);
          notifyReviewChanged(sessionId);
          notifyGitChanged();
          nudgeWorkspace(workCwd);
          nudgeWatchedFiles();
          window.setTimeout(() => nudgeWatchedFiles(), 150);
        }
      })();
    },
    [enqueueHarnessEvent, flushHarnessEvents],
  );

  const openSessionBeside = useCallback(
    (sourceId: string, session: Session, cwd: string, focusComposer = false) => {
      const nextSessions = [...sessionsRef.current, session];
      sessionsRef.current = nextSessions;
      setSessions(nextSessions);

      const tab = tabsRef.current.find((entry) => leafIds(entry.layout).includes(sourceId));
      if (tab) {
        const nextTabs = tabsRef.current.map((entry) =>
          entry.id === tab.id
            ? {
                ...entry,
                layout: splitPane(entry.layout, sourceId, "right", session.id),
                focusedId: session.id,
                diffFocused: false,
              }
            : entry,
        );
        tabsRef.current = nextTabs;
        setTabs(nextTabs);
        if (tab.id !== activeTabIdRef.current) setActiveTabId(tab.id);
      } else {
        const nextTab = newTab(session.id);
        appendTab(nextTab, cwd);
        setActiveTabId(nextTab.id);
      }

      setProjectDockFocused(false);
      setComposerFocused(focusComposer);
    },
    [appendTab],
  );

  const onSecondOpinion = useCallback(
    (sourceId: string, harness: HarnessId, turn: Block[], model: string) => {
      const source = sessionsRef.current.find((session) => session.id === sourceId);
      if (!source) return;
      const cwd = sessionWorkCwd(source);
      const from = harnessForTurn(source.blocks, turn, source.harness);
      const userRequest = turnUserRequest(turn);
      const files = turnEditedFiles(turn, cwd);
      const prompt = buildSecondOpinionPrompt({
        from,
        userRequest,
        report: turnReport(turn),
        files,
      });
      const session = {
        ...newSession(harness, cwd, model, source.runtimeMode),
        title: formatSessionTitle(harness, SECOND_OPINION_TITLE),
      };
      openSessionBeside(sourceId, session, cwd);
      onSubmit(session.id, prompt, [], {
        secondOpinion: buildSecondOpinionCard({
          from,
          to: harness,
          userRequest,
          files,
        }),
      });
    },
    [onSubmit, openSessionBeside],
  );

  const onHandoff = useCallback(
    (sourceId: string, harness: HarnessId, turn: Block[], model: string) => {
      const source = sessionsRef.current.find((session) => session.id === sourceId);
      if (!source) return;
      const cwd = sessionWorkCwd(source);
      const from = harnessForTurn(source.blocks, turn, source.harness);
      const sliced = sessionThroughTurn(source, turn);
      const userRequest = turnUserRequest(turn);
      const files = turnEditedFiles(sliced.blocks, cwd);
      const display = sessionDisplayTitle(source.title, source.harness);
      const session = {
        ...newSession(harness, cwd, model, source.runtimeMode),
        title: formatSessionTitle(harness, display === "New session" ? HANDOFF_TITLE : display),
        handoffCard: buildHandoffComposerCard({
          from,
          to: harness,
          brief: buildDeterministicHandoff(sliced),
          userRequest,
          files,
        }),
      };
      openSessionBeside(sourceId, session, cwd, true);
    },
    [openSessionBeside],
  );

  /**
   * Race: one new session per runner in a chained split, the composer's draft
   * sent to all of them unchanged. Reuses the normal submit path, so session
   * bind, stop, forget, cancel, and idle-park semantics are the harness
   * defaults — no second lifecycle. The source session is never touched.
   */
  const onStartRace = useCallback(
    (sourceId: string, text: string, attachments: Attachment[], runners: RaceRunnerChoice[]) => {
      const source = sessionsRef.current.find((session) => session.id === sourceId);
      if (!source || runners.length === 0) return;
      const cwd = sessionWorkCwd(source);
      const title = raceSessionTitle(text);
      const created: Session[] = runners.map((runner) => ({
        ...newSession(runner.harness, cwd, runner.model, source.runtimeMode),
        title: formatSessionTitle(runner.harness, title),
      }));

      const nextSessions = [...sessionsRef.current, ...created];
      sessionsRef.current = nextSessions;
      setSessions(nextSessions);

      const tab = tabsRef.current.find((entry) => leafIds(entry.layout).includes(sourceId));
      if (tab) {
        let layout = tab.layout;
        let anchor = sourceId;
        for (const session of created) {
          layout = splitPane(layout, anchor, "right", session.id);
          anchor = session.id;
        }
        const finished = layout;
        const nextTabs = tabsRef.current.map((entry) =>
          entry.id === tab.id
            ? { ...entry, layout: finished, focusedId: created[0].id, diffFocused: false }
            : entry,
        );
        tabsRef.current = nextTabs;
        setTabs(nextTabs);
        if (tab.id !== activeTabIdRef.current) setActiveTabId(tab.id);
      } else {
        for (const session of created) appendTab(newTab(session.id), cwd);
        const last = tabsRef.current[tabsRef.current.length - 1];
        if (last) setActiveTabId(last.id);
      }

      startRaceGroup(
        newRaceGroup({
          sourceId: source.id,
          cwd,
          prompt: text,
          runners,
          runnerIds: created.map((session) => session.id),
        }),
      );
      setProjectDockFocused(false);
      for (const session of created) onSubmit(session.id, text, attachments);
    },
    [appendTab, onSubmit],
  );

  const onViewRace = useCallback((sessionId: string) => viewRaceOfSession(sessionId), []);

  useEffect(() => {
    pruneRaces(sessions);
  }, [sessions]);

  const raceProgress = useMemo(() => raceProgressLabels(races, sessions), [races, sessions]);

  const raceView = races.find((race) => race.id === raceViewId) ?? null;

  const autoContinueKey = sessions
    .filter((session) => canAutoContinue(session) && isLiveHarness(session.harness))
    .map((session) => session.id)
    .join("\n");

  useEffect(() => {
    if (!autoContinueKey) return;
    const ids = autoContinueKey.split("\n");
    // Delay past React StrictMode's dev remount so Continue is not claimed
    // against a discarded tree (sessionStorage also survives Vite reloads).
    const timer = window.setTimeout(() => {
      for (const id of ids) {
        const session = sessionsRef.current.find((entry) => entry.id === id);
        if (!session || !canAutoContinue(session) || !isLiveHarness(session.harness)) {
          continue;
        }
        onSubmit(id, CONTINUE_PROMPT);
      }
    }, 0);
    return () => window.clearTimeout(timer);
  }, [autoContinueKey, onSubmit]);

  const onRemoveQueued = useCallback((sessionId: string, promptId: string) => {
    setQueues((prev) => removeQueuedPrompt(prev, sessionId, promptId));
  }, []);

  const onEditQueued = useCallback((sessionId: string, promptId: string, text: string) => {
    setQueues((prev) => updateQueuedPrompt(prev, sessionId, promptId, text));
    setEditingQueued((prev) => {
      if (prev[sessionId] == null) return prev;
      const next = { ...prev };
      delete next[sessionId];
      return next;
    });
  }, []);

  const onQueuedEditingChange = useCallback((sessionId: string, promptId?: string) => {
    setEditingQueued((prev) => {
      if (promptId == null) {
        if (prev[sessionId] == null) return prev;
        const next = { ...prev };
        delete next[sessionId];
        return next;
      }
      return prev[sessionId] === promptId ? prev : { ...prev, [sessionId]: promptId };
    });
  }, []);

  /**
   * Steer one queued row into the running turn now. The row stays queued until
   * the steer actually starts, so a harness that cannot take it swallows
   * nothing. This is also the deliberate send a paused queue waits for.
   */
  const onSteerQueued = useCallback(
    (sessionId: string, promptId: string) => {
      const prompt = queuedPromptForSubmit(queuesRef.current, sessionId, promptId, "steer");
      if (!prompt) return;
      stoppedSessions.current.delete(sessionId);
      onSubmit(sessionId, prompt.text, prompt.attachments, {
        steer: true,
        queuedPromptId: prompt.id,
        noteCard: prompt.noteCard,
        handoffCard: prompt.handoffCard,
        inboxCard: prompt.inboxCard,
      });
    },
    [onSubmit],
  );

  const onResumeQueue = useCallback(
    (sessionId: string) => {
      const session = sessionsRef.current.find((entry) => entry.id === sessionId);
      if (!session || session.busy || !stoppedSessions.current.has(sessionId)) {
        return;
      }
      if (queuedFor(queuesRef.current, sessionId).length === 0) {
        stoppedSessions.current.delete(sessionId);
        return;
      }
      stoppedSessions.current.delete(sessionId);
      // Hold auto-dispatch until the continued turn marks the session busy,
      // so the head does not jump ahead of the continuation.
      resumingSessions.current.add(sessionId);
      onSubmit(sessionId, CONTINUE_PROMPT, [], { steer: true });
    },
    [onSubmit],
  );

  // A closed session cannot flush, so its queue — and the stop that blocks
  // that queue — would outlive it and greet the same id on reopen.
  useEffect(() => {
    const live = new Set(sessions.map((session) => session.id));
    setQueues((prev) => pruneQueues(prev, live));
    for (const id of stoppedSessions.current) {
      if (!live.has(id)) stoppedSessions.current.delete(id);
    }
    for (const id of resumingSessions.current) {
      if (!live.has(id)) resumingSessions.current.delete(id);
    }
    setEditingQueued((prev) => {
      const next: Record<string, string> = {};
      let changed = false;
      for (const [id, promptId] of Object.entries(prev)) {
        if (live.has(id)) next[id] = promptId;
        else changed = true;
      }
      return changed ? next : prev;
    });
  }, [sessions]);

  // The continued turn marks the session busy once it starts; until then the
  // resume bridge holds auto-dispatch.
  useEffect(() => {
    for (const session of sessions) {
      if (session.busy) resumingSessions.current.delete(session.id);
    }
  }, [sessions]);

  /**
   * One queued head per pass, revalidated in a timer: the head must still be
   * the head and the session still dispatchable when the submit actually
   * runs, otherwise a follow-up could disappear or steer into the wrong turn.
   * Sending it changes the queues, which runs this again for the next one —
   * in order, and never two turns at once.
   */
  useEffect(() => {
    const timers: number[] = [];
    const scheduled = new Set<string>();
    for (const session of sessions) {
      if (session.busy || queueDispatchingRef.current.has(session.id)) continue;
      const head = queuedHead(queues, session.id);
      if (!head) continue;
      if (
        !canDispatchQueuedHead({
          busy: !!session.busy,
          needsInput: sessionNeedsInput(session),
          stopped: stoppedSessions.current.has(session.id),
          resuming: resumingSessions.current.has(session.id),
          hasHead: true,
          editingHead: isEditingQueuedHead(queues, session.id, editingQueued[session.id]),
          preparingHandoff: isPreparingHandoff(session),
        })
      ) {
        continue;
      }
      queueDispatchingRef.current.add(session.id);
      scheduled.add(session.id);
      timers.push(
        window.setTimeout(() => {
          queueDispatchingRef.current.delete(session.id);
          const latest = sessionsRef.current.find((entry) => entry.id === session.id);
          const current = queuedHead(queuesRef.current, session.id);
          if (!latest || !current || current.id !== head.id) return;
          if (
            !canDispatchQueuedHead({
              busy: !!latest.busy,
              needsInput: sessionNeedsInput(latest),
              stopped: stoppedSessions.current.has(session.id),
              resuming: resumingSessions.current.has(session.id),
              hasHead: true,
              editingHead: isEditingQueuedHead(
                queuesRef.current,
                session.id,
                editingQueuedRef.current[session.id],
              ),
              preparingHandoff: isPreparingHandoff(latest),
            })
          ) {
            return;
          }
          onSubmit(session.id, current.text, current.attachments, {
            queuedPromptId: current.id,
            noteCard: current.noteCard,
            handoffCard: current.handoffCard,
            inboxCard: current.inboxCard,
          });
        }, 0),
      );
    }
    return () => {
      for (const timer of timers) window.clearTimeout(timer);
      for (const id of scheduled) queueDispatchingRef.current.delete(id);
    };
  }, [onSubmit, sessions, queues, editingQueued]);

  const onStop = useCallback(
    (sessionId: string) => {
      // Stopping is the user rejecting this turn. Anything queued behind it
      // pauses instead of firing into the gap; resuming continues the turn
      // first, then the queue.
      stoppedSessions.current.add(sessionId);
      const session = sessionsRef.current.find((s) => s.id === sessionId);
      turnGen.current.set(sessionId, (turnGen.current.get(sessionId) ?? 0) + 1);
      flushHarnessEvents();
      if (session) {
        for (const id of sessionChildHarnesses(session)) {
          void cancelHarnessTurn(id, sessionId);
        }
      }
      setSessions((prev) =>
        prev.map((s) => {
          if (s.id !== sessionId) return s;
          const stopped = cancelPendingApprovals(stopStreaming(s));
          return isPreparingHandoff(stopped)
            ? completeHandoff(stopped, buildDeterministicHandoff(stopped))
            : stopped;
        }),
      );
      if (session) {
        void syncSessionCheckpoint(sessionId, sessionWorkCwd(session))
          .catch(() => undefined)
          .then(() => notifyReviewChanged(sessionId));
        nudgeWorkspace(sessionWorkCwd(session));
        notifyGitChanged();
        nudgeWatchedFiles();
        window.setTimeout(() => nudgeWatchedFiles(), 150);
      } else {
        notifyReviewChanged(sessionId);
      }
    },
    [flushHarnessEvents],
  );

  const stopRaceAll = useCallback(
    (runnerIds: string[]) => {
      for (const runnerId of runnerIds) onStop(runnerId);
    },
    [onStop],
  );

  useEffect(() => {
    const onEscape = (event: KeyboardEvent) => {
      // Work hides the project workspace, so its tabs and sessions are not
      // what Escape is aimed at while the chat surface is in front.
      if (appModeRef.current === "work") return;
      const target = event.target instanceof Element ? event.target : null;
      const inTerminal = Boolean(target?.closest(".wavex-terminal"));
      const activeTabId = activeTabIdRef.current;
      const sessionId = focusedBusyAgentSessionId(
        activeTabId,
        tabsRef.current,
        sessionsRef.current,
        projectDockFocusedRef.current,
      );
      if (
        !sessionId ||
        !shouldStopFocusedTurnOnEscape(event, { inTerminal, focusedSessionBusy: true })
      ) {
        return;
      }

      // Other surfaces (drag/reorder included) can claim Escape later in the
      // same keydown dispatch. Defer the destructive stop until every handler
      // has had a chance to preventDefault, then verify focus did not move.
      deferUnhandledEscape(event, () => {
        const stillFocusedSessionId = focusedBusyAgentSessionId(
          activeTabIdRef.current,
          tabsRef.current,
          sessionsRef.current,
          projectDockFocusedRef.current,
        );
        if (activeTabIdRef.current !== activeTabId || stillFocusedSessionId !== sessionId) {
          return;
        }
        onStop(sessionId);
      });
    };
    window.addEventListener("keydown", onEscape);
    return () => window.removeEventListener("keydown", onEscape);
  }, [onStop]);

  const onApproval = useCallback(
    (sessionId: string, requestId: number, decision: ApprovalDecision) => {
      const session = sessionsRef.current.find((s) => s.id === sessionId);
      if (!session) return;
      // The menu bar answers from a snapshot that lags the window by one
      // publish, so it can arrive for a request the window already resolved.
      // Answering twice would reach the harness twice.
      const undecided = session.blocks.some(
        (block) => block.approval?.requestId === requestId && !block.approval.decided,
      );
      if (!undecided) return;
      respondHarnessApproval(session.harness, sessionId, requestId, decision);
    },
    [],
  );

  const onQuestionReply = useCallback(
    (sessionId: string, requestId: number, reply: UserQuestionReply) => {
      const session = sessionsRef.current.find((s) => s.id === sessionId);
      if (!session) return;
      respondHarnessQuestion(session.harness, sessionId, requestId, reply);
    },
    [],
  );

  const onOpenApprovalSession = useCallback(
    (sessionId: string) => {
      if (!focusOpenSession(sessionId)) {
        void onSelectHistorySession(sessionId);
      }
    },
    [focusOpenSession, onSelectHistorySession],
  );

  const onSelectLiveAgent = useCallback(
    (sessionId: string) => {
      closeSurfaces();
      onOpenApprovalSession(sessionId);
    },
    [closeSurfaces, onOpenApprovalSession],
  );

  const nextTitleTabs: TitleTab[] = deckProjectTabs.map((tab) =>
    toTitleTab(tab, sessions, dirtyFiles, {
      unreadIds: unseenFinishedIds,
      fileErrorCounts,
      git: {
        ...(projectBranches?.current ? { branch: projectBranches.current } : {}),
        ...(projectDiff
          ? {
              files: projectDiff.files,
              additions: projectDiff.additions,
              deletions: projectDiff.deletions,
            }
          : {}),
      },
    }),
  );
  tabProjectsRef.current = new Map(nextTitleTabs.map((tab) => [tab.id, tab.project]));
  const titleTabsRef = useRef(nextTitleTabs);
  if (!titleTabsEqual(titleTabsRef.current, nextTitleTabs)) {
    titleTabsRef.current = nextTitleTabs;
  }
  const titleTabs = titleTabsRef.current;

  // `history` now spans every visited project; consumers that expect the
  // current project only get this slice.
  const projectHistory = useMemo(
    () => history.filter((entry) => sameProjectPath(entry.cwd, sidebarCwd)),
    [history, sidebarCwd],
  );

  const sidebarHistory = useMemo(
    () =>
      historyWithLiveSessions(history, sessions, sidebarCwd, {
        ...(projectBranches?.current ? { branch: projectBranches.current } : {}),
        ...(sidebarCwd && sidebarCwd !== "~" ? { repo: projectName(sidebarCwd) } : {}),
      }),
    [history, projectBranches, sessions, sidebarCwd],
  );
  const openProjectSessions = useMemo(
    () =>
      sessions
        .filter((session) => sameProjectPath(session.cwd, sidebarCwd))
        .map((session) =>
          summaryFromSession(session, {
            ...(projectBranches?.current ? { branch: projectBranches.current } : {}),
            ...(sidebarCwd && sidebarCwd !== "~" ? { repo: projectName(sidebarCwd) } : {}),
          }),
        ),
    [projectBranches, sessions, sidebarCwd],
  );

  const onToggleSidebar = useCallback(() => {
    setProjectRailOpen((open) => {
      const next = !open;
      saveProjectRailOpen(next);
      return next;
    });
  }, []);

  const onToggleProjectRail = useCallback(() => {
    setProjectRailOpen((open) => {
      const next = !open;
      saveProjectRailOpen(next);
      return next;
    });
  }, []);

  const onGoToFile = useCallback(() => {
    closeSurfaces();
    setFilePickerOpen(true);
  }, [closeSurfaces]);

  const onGoToSymbol = useCallback(() => {
    closeSurfaces();
    setSymbolPickerOpen(true);
  }, [closeSurfaces]);

  const onFindInProject = useCallback(() => {
    closeSurfaces();
    onShowDockSurface("files");
    setFilesSearchOpen(true);
    setSearchFocusToken((token) => token + 1);
  }, [closeSurfaces, onShowDockSurface]);

  const onOpenSearch = useCallback(() => {
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setSearchViewOpen(true);
    setSearchViewFocusToken((token) => token + 1);
  }, [closeSurfaces]);

  const onLeaveSearch = useCallback(() => {
    setSearchViewOpen(false);
  }, []);

  const onOpenInbox = useCallback(() => {
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setInboxViewOpen(true);
  }, [closeSurfaces]);

  const onLeaveInbox = useCallback(() => {
    setInboxViewOpen(false);
  }, []);

  const onOpenNotes = useCallback(() => {
    if (!loadNotesEnabled()) return;
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setNotesViewOpen(true);
  }, [closeSurfaces]);

  const onLeaveNotes = useCallback(() => {
    setNotesViewOpen(false);
  }, []);

  const onOpenUsage = useCallback(() => {
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setUsageViewOpen(true);
  }, [closeSurfaces]);

  const onLeaveUsage = useCallback(() => {
    setUsageViewOpen(false);
  }, []);

  const onOpenActivity = useCallback(() => {
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setActivityViewOpen(true);
  }, [closeSurfaces]);

  const onLeaveActivity = useCallback(() => {
    setActivityViewOpen(false);
  }, []);

  /**
   * A full-window surface is in front of the workspace.
   *
   * One name rather than the condition written out at each site: it was
   * spelled six times and had already fallen one surface behind, which left
   * the workspace visible underneath.
   */
  const surfaceOpen =
    searchViewOpen ||
    settingsOpen ||
    inboxViewOpen ||
    notesViewOpen ||
    usageViewOpen ||
    activityViewOpen ||
    automationsViewOpen;

  const automationProjects = useMemo(() => recents.map((entry) => entry.path), [recents]);

  const onOpenAutomations = useCallback(() => {
    setFilePickerOpen(false);
    setSettingsOpen(false);
    closeSurfaces();
    setAutomationsViewOpen(true);
  }, [closeSurfaces]);

  const onLeaveAutomations = useCallback(() => {
    setAutomationsViewOpen(false);
  }, []);

  const openSettings = useCallback(
    (section?: SettingsSectionId) => {
      setFilePickerOpen(false);
      closeSurfaces();
      if (section) {
        setSettingsSection(section);
        saveSettingsSection(section);
      }
      setSettingsOpen(true);
    },
    [closeSurfaces],
  );

  const onOpenSettings = useCallback(() => openSettings(), [openSettings]);

  const onCloseSettings = useCallback(() => {
    setSettingsOpen(false);
  }, []);

  const onSelectSettingsSection = useCallback((section: SettingsSectionId) => {
    setSettingsSection(section);
    saveSettingsSection(section);
  }, []);

  const onManageProfiles = useCallback(() => openSettings("profiles"), [openSettings]);

  /** The switcher lives at the foot of the project rail, so reveal it first. */
  const onToggleProfileMenu = useCallback(() => {
    setSettingsOpen(false);
    setProjectRailOpen((open) => {
      if (open) return open;
      saveProjectRailOpen(true);
      return true;
    });
    setProfileMenuOpen((open) => !open);
  }, []);

  /**
   * Swaps the whole app onto another profile. Every window persists first and
   * the agents of the profile being left are stopped, so a confirmation names
   * the running work that is about to pause instead of quoting a bare count.
   */
  const runProfileSwitch = useCallback((profileId: string) => {
    void switchProfile(profileId).catch((error: unknown) => {
      // Only a rejected id gets here, which Rust checks before it asks any
      // window to prepare, so the shade is not up yet. Restoring both anyway
      // costs nothing and keeps the window usable if that ever stops holding.
      setSwitchingToProfile(null);
      void invokeLocal("enable_window_glass").catch(() => undefined);
      void message(error instanceof Error ? error.message : "Could not switch profile", {
        title: "wavex",
        kind: "error",
      });
    });
  }, []);

  const onSwitchProfile = useCallback(
    (profileId: string) => {
      // Unknown id: let the switch fail through to the error toast below.
      if (!findProfile(loadProfiles(), profileId)) {
        runProfileSwitch(profileId);
        return;
      }
      const running = inFlightSessions(sessionsRef.current, tabsRef.current);
      const terminals = projectDocksRef.current.reduce(
        (count, dock) => count + dock.pane.files.length,
        0,
      );
      if (running.length === 0 && terminals === 0) {
        runProfileSwitch(profileId);
        return;
      }
      setProfileSwitchConfirm(profileId);
    },
    [runProfileSwitch],
  );

  const onConfirmProfileSwitch = useCallback(() => {
    if (profileSwitchConfirm === null) return;
    const target = profileSwitchConfirm;
    setProfileSwitchConfirm(null);
    runProfileSwitch(target);
  }, [profileSwitchConfirm, runProfileSwitch]);

  const onOpenArchivedSession = useCallback(
    (sessionId: string) => {
      setSettingsOpen(false);
      void onSelectHistorySession(sessionId);
    },
    [onSelectHistorySession],
  );

  const onRailBack = useCallback(() => {
    if (settingsOpen) {
      setSettingsOpen(false);
      return;
    }
    if (searchViewOpen) {
      setSearchViewOpen(false);
      return;
    }
    if (inboxViewOpen) {
      setInboxViewOpen(false);
      return;
    }
    if (notesViewOpen) {
      setNotesViewOpen(false);
      return;
    }
    if (usageViewOpen) {
      setUsageViewOpen(false);
      return;
    }
    if (activityViewOpen) {
      setActivityViewOpen(false);
      return;
    }
    if (automationsViewOpen) {
      setAutomationsViewOpen(false);
      return;
    }
    if (codeNavigationStepRef.current("back")) return;
    onVisitBack();
  }, [
    onVisitBack,
    searchViewOpen,
    settingsOpen,
    inboxViewOpen,
    notesViewOpen,
    usageViewOpen,
    activityViewOpen,
    automationsViewOpen,
  ]);

  const onRailForward = useCallback(() => {
    setSettingsOpen(false);
    closeSurfaces();
    if (codeNavigationStepRef.current("forward")) return;
    onVisitForward();
  }, [closeSurfaces, onVisitForward]);

  useEffect(() => {
    if (!dockVisible) setProjectDockFocused(false);
  }, [dockVisible]);

  const openFilePaths = useMemo(() => {
    const paths: string[] = [];
    const seen = new Set<string>();
    for (const tab of tabs) {
      for (const pane of tab.editorPanes) {
        for (const file of pane.files) {
          if (!isFilesystemTab(file) || seen.has(file.path)) continue;
          seen.add(file.path);
          paths.push(file.path);
        }
      }
    }
    return paths;
  }, [tabs]);

  useEffect(() => {
    void invokeLocal("set_traffic_lights_visible", { visible: true }).catch(() => {});
  }, []);

  const actions = useRef({
    onNew,
    onCloseOtherTabs,
    onClosePane,
    onNext,
    onPrev,
    onVisitBack,
    onVisitForward,
    onActivate,
    onSplit,
    onFocusDir,
    onToggleSidebar,
    onGoToFile,
    onGoToSymbol,
    onFindInProject,
    onOpenSearch,
    onOpenInbox,
    onOpenNotes,
    onOpenUsage,
    onOpenActivity,
    onOpenAutomations,
    onSelectLiveAgent,
    onApproval,
    onStop,
    pickProject,
    onNewTerminal,
    onNewTerminalTab,
    onToggleProjectDock,
    onShowDockSurface,
    openSettings,
    onToggleProfileMenu,
  });
  actions.current = {
    onNew,
    onCloseOtherTabs,
    onClosePane,
    onNext,
    onPrev,
    onVisitBack,
    onVisitForward,
    onActivate,
    onSplit,
    onFocusDir,
    onToggleSidebar,
    onGoToFile,
    onGoToSymbol,
    onFindInProject,
    onOpenSearch,
    onOpenInbox,
    onOpenNotes,
    onOpenUsage,
    onOpenActivity,
    onOpenAutomations,
    onSelectLiveAgent,
    onApproval,
    onStop,
    pickProject,
    onNewTerminal,
    onNewTerminalTab,
    onToggleProjectDock,
    onShowDockSurface,
    openSettings,
    onToggleProfileMenu,
  };

  const debounce = useRef({ name: "", at: 0 });
  const run = useCallback((name: string, fn: () => void) => {
    const now = performance.now();
    if (name === debounce.current.name && now - debounce.current.at < 80) return;
    debounce.current = { name, at: now };
    fn();
  }, []);

  /**
   * A menu item that opens something — a project, a file, Search, Inbox. The
   * user asked for a workspace surface, so bring it forward rather than running
   * the action behind the chat.
   */
  const runInCoding = useCallback(
    (name: string, fn: () => void) => {
      if (appModeRef.current === "work") setAppMode("coding");
      run(name, fn);
    },
    [run],
  );

  /**
   * A menu item that acts on the workspace itself — tabs, panes, terminals.
   *
   * The macOS menu owns these accelerators, so the keydown guard never sees
   * them. Where Work has its own meaning for the key it runs that instead
   * (⌘T is New Chat there); otherwise the item does nothing, because
   * mutating tabs the user cannot see is worse than no response.
   */
  const runInWorkspace = useCallback(
    (name: string, fn: () => void, inWork?: WorkChatCommand) => {
      if (appModeRef.current === "work") {
        if (inWork) requestWorkChatCommand(inWork);
        return;
      }
      run(name, fn);
    },
    [run],
  );

  /**
   * Bring Work forward with an empty chat, focused. This is what the global
   * shortcut and the palette's Quick Ask both mean.
   */
  const onQuickAsk = useCallback(() => {
    setPaletteOpen(false);
    setAppMode("work");
    requestWorkChatCommand("new");
  }, []);

  /**
   * The palette's half of the command catalog: the ids this window can run.
   * A command listed in `APP_COMMANDS` without an entry here is documentation
   * for a key handled elsewhere, not a dead row in the palette.
   */
  const paletteHandlers = useMemo<Partial<Record<CommandId, () => void>>>(
    () => ({
      "app.search": () => runInCoding("open_search", actions.current.onOpenSearch),
      "app.goToFile": () => runInCoding("go_to_file", actions.current.onGoToFile),
      "app.goToSymbol": () => runInCoding("go_to_symbol", actions.current.onGoToSymbol),
      "app.findInFiles": () => runInCoding("find_in_project", actions.current.onFindInProject),
      "app.openProject": () =>
        runInCoding("open_project", () => {
          void actions.current.pickProject();
        }),
      "app.toggleSidebar": () => runInWorkspace("toggle_sidebar", actions.current.onToggleSidebar),
      "app.switchProfile": () => run("toggle_profile_menu", actions.current.onToggleProfileMenu),
      "app.settings": () => run("open_settings", () => actions.current.openSettings()),
      "app.toggleMode": () =>
        run("toggle_mode", () => setAppMode(otherAppMode(appModeRef.current))),
      "app.quickAsk": onQuickAsk,
      "app.activity": () => runInCoding("open_activity", actions.current.onOpenActivity),
      "app.inbox": () => runInCoding("open_inbox", actions.current.onOpenInbox),
      "app.notes": () => runInCoding("open_notes", actions.current.onOpenNotes),
      "app.usage": () => runInCoding("open_usage", actions.current.onOpenUsage),
      "app.automations": () => runInCoding("open_automations", actions.current.onOpenAutomations),
      "tab.new": () => runInWorkspace("new", actions.current.onNew, "new"),
      "tab.closeOthers": () => runInWorkspace("close-others", actions.current.onCloseOtherTabs),
      "tab.next": () => runInWorkspace("next", actions.current.onNext, "next"),
      "tab.prev": () => runInWorkspace("prev", actions.current.onPrev, "previous"),
      "tab.back": () => runInWorkspace("back", actions.current.onVisitBack),
      "tab.forward": () => runInWorkspace("forward", actions.current.onVisitForward),
      "tab.activateLast": () =>
        runInWorkspace("activate-last", () => actions.current.onActivate(-1)),
      "pane.close": () => runInWorkspace("close", actions.current.onClosePane),
      "pane.splitRight": () =>
        runInWorkspace("split-right", () => actions.current.onSplit("right")),
      "pane.splitDown": () => runInWorkspace("split-down", () => actions.current.onSplit("down")),
      "pane.focusLeft": () =>
        runInWorkspace("focus-left", () => actions.current.onFocusDir("left")),
      "pane.focusRight": () =>
        runInWorkspace("focus-right", () => actions.current.onFocusDir("right")),
      "pane.focusUp": () => runInWorkspace("focus-up", () => actions.current.onFocusDir("up")),
      "pane.focusDown": () =>
        runInWorkspace("focus-down", () => actions.current.onFocusDir("down")),
      "terminal.new": () => runInWorkspace("new-terminal", actions.current.onNewTerminal),
      "terminal.newTab": () => runInWorkspace("new-terminal-tab", actions.current.onNewTerminalTab),
      "panel.toggle": () => runInWorkspace("toggle-terminal", actions.current.onToggleProjectDock),
      "panel.showSessions": () =>
        runInWorkspace("panel-sessions", () => actions.current.onShowDockSurface("sessions")),
      "panel.showBrowser": () =>
        runInWorkspace("panel-browser", () => actions.current.onShowDockSurface("browser")),
      "panel.showTerminal": () =>
        runInWorkspace("panel-terminal", () => actions.current.onShowDockSurface("terminal")),
      "panel.showFiles": () =>
        runInWorkspace("panel-files", () => actions.current.onShowDockSurface("files")),
      "panel.showReview": () =>
        runInWorkspace("panel-review", () => actions.current.onShowDockSurface("review")),
    }),
    [onQuickAsk, run, runInCoding, runInWorkspace],
  );

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      // Browser-standard UI zoom. Runs before tabCommand and always applies —
      // even in inputs and the terminal — so Ctrl/Cmd + - 0 behave like a browser.
      if ((e.metaKey || e.ctrlKey) && !e.altKey && !e.isComposing) {
        const zoom = uiScaleCommand(e);
        if (zoom) {
          e.preventDefault();
          e.stopPropagation();
          if (zoom === "zoom-in") {
            const next = saveUiScale(zoomInUiScale(loadUiScale()));
            void applyUiScale(next);
          } else if (zoom === "zoom-out") {
            const next = saveUiScale(zoomOutUiScale(loadUiScale()));
            void applyUiScale(next);
          } else {
            saveUiScale(UI_SCALE_DEFAULT);
            void applyUiScale(UI_SCALE_DEFAULT);
          }
          return;
        }
      }
      // Chat owns its own bindings. Every shortcut below acts on the project
      // workspace — tabs, panes, the file picker — which is hidden behind the
      // chat surface, so none of them may fire while Chat is in front. The
      // mode toggle itself is bound outside this handler.
      if (appModeRef.current === "work") return;
      const cmd = tabCommand(e);
      if (cmd) {
        const target = e.target instanceof Element ? e.target : null;
        if (
          target?.closest(".wavex-terminal") &&
          e.ctrlKey &&
          !e.metaKey &&
          (cmd === "back" || cmd === "forward" || /Mac|iPhone|iPad/.test(navigator.platform))
        ) {
          return;
        }
        if ((cmd === "split-right" || cmd === "split-down") && target?.closest(".cm-editor")) {
          return;
        }
        const inPicker =
          target &&
          target.closest(
            "[data-model-picker], [data-file-picker], [data-branch-picker], [data-skill-picker], [data-mention-picker], [data-app-search], [data-command-palette]",
          );
        if (inPicker && typeof cmd === "object" && "activate" in cmd) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        const a = actions.current;
        if (cmd === "new") run("new", a.onNew);
        else if (cmd === "close-others") run("close-others", a.onCloseOtherTabs);
        else if (cmd === "close") run("close", a.onClosePane);
        else if (cmd === "next") run("next", a.onNext);
        else if (cmd === "prev") run("prev", a.onPrev);
        else if (cmd === "back") run("back", a.onVisitBack);
        else if (cmd === "forward") run("forward", a.onVisitForward);
        else if (cmd === "split-right") run("split-right", () => a.onSplit("right"));
        else if (cmd === "split-down") run("split-down", () => a.onSplit("down"));
        else if (cmd === "new-terminal") run("new-terminal", a.onNewTerminal);
        else if (cmd === "new-terminal-tab") run("new-terminal-tab", a.onNewTerminalTab);
        else if (cmd === "toggle-terminal") run("toggle-terminal", a.onToggleProjectDock);
        else if ("focus" in cmd) run(`focus-${cmd.focus}`, () => a.onFocusDir(cmd.focus));
        else run(`activate-${cmd.activate}`, () => a.onActivate(cmd.activate));
        return;
      }
      if (
        !searchViewOpenRef.current &&
        !inboxViewOpenRef.current &&
        !notesViewOpenRef.current &&
        !usageViewOpenRef.current &&
        !activityViewOpenRef.current &&
        !automationsViewOpenRef.current &&
        handleEditorFindKey(e)
      ) {
        e.stopPropagation();
        return;
      }
      const mod = e.metaKey || e.ctrlKey;
      if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "b") {
        e.preventDefault();
        e.stopPropagation();
        run("toggle_sidebar", actions.current.onToggleSidebar);
        return;
      }
      if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        e.stopPropagation();
        run("go_to_file", actions.current.onGoToFile);
        return;
      }
      if (mod && !e.altKey && e.shiftKey && e.key.toLowerCase() === "o") {
        e.preventDefault();
        e.stopPropagation();
        run("go_to_symbol", actions.current.onGoToSymbol);
        return;
      }
      if (mod && !e.altKey && !e.shiftKey && e.key.toLowerCase() === "f") {
        const target = e.target instanceof Element ? e.target : null;
        // Ctrl+F is the shell's forward-char off macOS.
        if (target?.closest(".wavex-terminal") && e.ctrlKey && !e.metaKey) {
          return;
        }
        e.preventDefault();
        e.stopPropagation();
        run("open_search", actions.current.onOpenSearch);
        return;
      }
      if (mod && !e.altKey && !e.shiftKey && e.key === ",") {
        e.preventDefault();
        e.stopPropagation();
        run("open_settings", () => actions.current.openSettings());
        return;
      }
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === "p") {
        e.preventDefault();
        e.stopPropagation();
        run("toggle_profile_menu", actions.current.onToggleProfileMenu);
        return;
      }
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === "f") {
        e.preventDefault();
        e.stopPropagation();
        run("find_in_project", actions.current.onFindInProject);
        return;
      }
      if (mod && e.shiftKey && !e.altKey && e.key.toLowerCase() === "a") {
        const target = e.target instanceof Element ? e.target : null;
        // Ctrl+Shift+A belongs to the shell off macOS, where `mod` is Ctrl.
        if (target?.closest(".wavex-terminal") && e.ctrlKey && !e.metaKey) return;
        e.preventDefault();
        e.stopPropagation();
        run("open_activity", actions.current.onOpenActivity);
      }
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [run]);

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      const mod = e.metaKey || e.ctrlKey;
      if (!mod || !e.shiftKey || e.altKey || e.key.toLowerCase() !== "m") return;
      e.preventDefault();
      e.stopPropagation();
      run("toggle_mode", () => setAppMode(otherAppMode(appModeRef.current)));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [run]);

  // The palette is the one shortcut both modes share: it is how a command with
  // no key of its own is reached at all.
  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (e.isComposing) return;
      const mod = e.metaKey || e.ctrlKey;
      if (!mod || e.shiftKey || e.altKey || e.key.toLowerCase() !== "k") return;
      const target = e.target instanceof Element ? e.target : null;
      if (target?.closest(".wavex-terminal") && e.ctrlKey && !e.metaKey) return;
      e.preventDefault();
      e.stopPropagation();
      run("command_palette", () => setPaletteOpen((open) => !open));
    };
    window.addEventListener("keydown", onKey, true);
    return () => window.removeEventListener("keydown", onKey, true);
  }, [run]);

  useEffect(() => {
    const unlisten: Array<Promise<() => void>> = [
      listen("new_tab", () => runInWorkspace("new", actions.current.onNew, "new")),
      listen("close_other_tabs", () =>
        runInWorkspace("close-others", actions.current.onCloseOtherTabs),
      ),
      listen("close_tab", () => runInWorkspace("close", actions.current.onClosePane)),
      listen("next_tab", () => runInWorkspace("next", actions.current.onNext, "next")),
      listen("prev_tab", () => runInWorkspace("prev", actions.current.onPrev, "previous")),
      listen("back_tab", () => runInWorkspace("back", actions.current.onVisitBack)),
      listen("forward_tab", () => runInWorkspace("forward", actions.current.onVisitForward)),
      listen("split_right", () =>
        runInWorkspace("split-right", () => actions.current.onSplit("right")),
      ),
      listen("split_down", () =>
        runInWorkspace("split-down", () => actions.current.onSplit("down")),
      ),
      listen("new_terminal", () => runInWorkspace("new-terminal", actions.current.onNewTerminal)),
      listen("new_terminal_tab", () =>
        runInWorkspace("new-terminal-tab", actions.current.onNewTerminalTab),
      ),
      listen("toggle_terminal", () =>
        runInWorkspace("toggle-terminal", actions.current.onToggleProjectDock),
      ),
      listen("focus_left", () =>
        runInWorkspace("focus-left", () => actions.current.onFocusDir("left")),
      ),
      listen("focus_right", () =>
        runInWorkspace("focus-right", () => actions.current.onFocusDir("right")),
      ),
      listen("focus_up", () => runInWorkspace("focus-up", () => actions.current.onFocusDir("up"))),
      listen("focus_down", () =>
        runInWorkspace("focus-down", () => actions.current.onFocusDir("down")),
      ),
      listen("toggle_sidebar", () =>
        runInWorkspace("toggle_sidebar", actions.current.onToggleSidebar),
      ),
      listen("open_project", () =>
        runInCoding("open_project", () => {
          void actions.current.pickProject();
        }),
      ),
      listen("go_to_file", () => runInCoding("onGoToFile", () => actions.current.onGoToFile())),
      listen("go_to_symbol", () =>
        runInCoding("onGoToSymbol", () => actions.current.onGoToSymbol()),
      ),
      listen("open_search", () =>
        runInCoding("onOpenSearch", () => actions.current.onOpenSearch()),
      ),
      listen("open_inbox", () => runInCoding("onOpenInbox", () => actions.current.onOpenInbox())),
      listen("open_notes", () => runInCoding("onOpenNotes", () => actions.current.onOpenNotes())),
      listen("open_usage", () => runInCoding("onOpenUsage", () => actions.current.onOpenUsage())),
      listen("quick_ask", () => onQuickAsk()),
      listen<string>(MENU_BAR_FOCUS_SESSION, ({ payload }) =>
        runInCoding("focus_session", () => actions.current.onSelectLiveAgent(payload)),
      ),
      // Answered from the menu bar, so resolve the request where it lives and
      // leave the window exactly as the user left it.
      // Scoped to this window's label: a bare listener registers EventTarget::Any
      // and would receive the host's targeted emit anyway, so every window would
      // answer the same request.
      listen<MenuBarApprovalAnswer>(
        MENU_BAR_ANSWER_APPROVAL,
        ({ payload }) =>
          actions.current.onApproval(payload.sessionId, payload.requestId, payload.decision),
        { target: windowLabel() },
      ),
      // Stopped from Activity, which may be a different window's surface. Same
      // routing as an approval: only the window that owns the session answers.
      listen<string>(ACTIVITY_STOP_SESSION, ({ payload }) => actions.current.onStop(payload), {
        target: windowLabel(),
      }),
      listen("open_settings", () => actions.current.openSettings()),
      listen("check_for_updates", () => {
        void runUpdateFlow(true);
      }),
      listen("zoom_in", () => {
        const next = zoomInUiScale(loadUiScale());
        saveUiScale(next);
        void applyUiScale(next);
      }),
      listen("zoom_out", () => {
        const next = zoomOutUiScale(loadUiScale());
        saveUiScale(next);
        void applyUiScale(next);
      }),
      listen("zoom_reset", () => {
        saveUiScale(UI_SCALE_DEFAULT);
        void applyUiScale(UI_SCALE_DEFAULT);
      }),
      listen("sidebar_opacity", () => {
        actions.current.openSettings("appearance");
      }),
      listen("find_in_project", () =>
        runInCoding("find_in_project", () => actions.current.onFindInProject()),
      ),
      // One accelerator, two meanings: the editor's find bar when an editor
      // holds focus, app-wide Search otherwise. The macOS menu owns ⌘F, so the
      // choice cannot be made by a key handler in the webview.
      listen("find", () => {
        runInWorkspace(
          "find",
          () => {
            if (openFindInActiveEditor()) return;
            actions.current.onOpenSearch();
          },
          "find",
        );
      }),
      listen("command_palette", () =>
        run("command_palette", () => setPaletteOpen((open) => !open)),
      ),
      listen("open_model_picker", () => {
        window.dispatchEvent(new Event("open_model_picker"));
      }),
    ];
    return () => {
      void Promise.all(unlisten).then((fns) => fns.forEach((fn) => fn()));
    };
  }, [run, runInCoding, runInWorkspace]);

  const dockGridRef = useRef<HTMLDivElement>(null);
  const dockDragSize = useRef<number | null>(null);
  const inboxUnseen = useInboxUnseen(recents, sidebarCwd);
  // Settings hang their nav off the rail, so they keep it up even when the rail
  // is collapsed — and Work brings its own left column, so the rail stands down
  // for it unless Settings is the thing in front.
  const railVisible = (projectRailOpen || settingsOpen) && !(appMode === "work" && !settingsOpen);

  const dockProject = useMemo<DockProject>(
    () => ({
      gitCwd,
      searchOpen: filesSearchOpen,
      searchFocusToken,
      onSearchOpenChange: setFilesSearchOpen,
      textHarness: pickTextHarness(active?.harness),
      selectedDiffPath: activeTab ? selectedChangePath(activeTab, gitCwd) : undefined,
      selectedCommitSha: activeTab ? selectedCommitSha(activeTab) : undefined,
      onOpenFile,
      onOpenDiff,
      onOpenCommit,
      onOpenTerminal: (cwd: string) => onOpenTerminal(cwd),
      onFileMoved,
      onFileDeleted,
      onSearch: onFindInProject,
    }),
    [
      active?.harness,
      activeTab,
      filesSearchOpen,
      gitCwd,
      onFileDeleted,
      onFileMoved,
      onFindInProject,
      onOpenCommit,
      onOpenDiff,
      onOpenFile,
      onOpenTerminal,
      searchFocusToken,
    ],
  );

  /**
   * The session list is a panel surface, so it is handed the same project view
   * the sidebar used to draw. `active` belongs to the panel and is filled in
   * there, per dock.
   */
  const dockSessions = useMemo<Omit<SessionListProps, "active">>(
    () => ({
      cwd: sidebarCwd,
      gitCwd,
      sessions: sidebarHistory,
      openSessions: openProjectSessions,
      busySessionIds,
      approvalSessionIds,
      activeSessionId: active?.id,
      status: historyFailed ? "error" : "idle",
      pending: historyPending,
      unseenFinishedIds,
      onRetrySessions: () => void refreshHistory(sidebarCwd),
      onSelectSession: onSelectHistorySession,
      onPlaceSessionOnPane,
      onRenameSession: onRenameHistorySession,
      onArchiveSession: onArchiveHistorySession,
      onPinSession: onPinHistorySession,
      onDeleteSession: onDeleteHistorySession,
      onNew,
    }),
    [
      active?.id,
      approvalSessionIds,
      busySessionIds,
      gitCwd,
      historyFailed,
      historyPending,
      onArchiveHistorySession,
      onDeleteHistorySession,
      onNew,
      onPinHistorySession,
      onPlaceSessionOnPane,
      onRenameHistorySession,
      onSelectHistorySession,
      openProjectSessions,
      refreshHistory,
      sidebarCwd,
      sidebarHistory,
      unseenFinishedIds,
    ],
  );

  // A window narrowed past the panel's share of it leaves no room for the
  // workspace, so the panel gives the width back rather than keeping it. A drag
  // of the window edge fires this per frame, so the clamp runs once per paint.
  useEffect(() => {
    let frame: number | null = null;
    const onResize = () => {
      if (frame != null) return;
      frame = requestAnimationFrame(() => {
        frame = null;
        setProjectDocks((prev) =>
          clampDocksToViewport(prev, { width: window.innerWidth, height: window.innerHeight }),
        );
      });
    };
    window.addEventListener("resize", onResize);
    return () => {
      window.removeEventListener("resize", onResize);
      if (frame != null) cancelAnimationFrame(frame);
    };
  }, []);

  const paintDockSize = useCallback((size: number) => {
    const dock = findProjectDock(projectDocksRef.current, projectCwdRef.current);
    const el = dockGridRef.current;
    if (!dock || !el) return;
    dockDragSize.current = size;
    applyDockGridStyle(el, dock.side, size);
  }, []);
  const commitDockSize = useCallback(
    (size: number) => {
      dockDragSize.current = null;
      onProjectDockSize(size);
    },
    [onProjectDockSize],
  );
  useLayoutEffect(() => {
    if (dockDragSize.current != null) return;
    const el = dockGridRef.current;
    if (!el) return;
    applyDockGridStyle(
      el,
      dockVisible && currentProjectDock ? currentProjectDock.side : null,
      currentProjectDock?.size ?? 0,
    );
  }, [currentProjectDock, dockVisible]);

  // Settings renders inside the workspace shell, so Chat steps aside for it
  // rather than hiding the surface that is supposed to show it.
  const workMode = appMode === "work" && !settingsOpen;

  // Coming back from Chat, the workspace body lifts in. Chat gets the same
  // motion from mounting; the workspace never unmounts, so the class has to be
  // added by hand and taken off again once the animation is done. A layout
  // effect rather than an effect: the shell stops being `hidden` in the same
  // commit, and a class applied after paint would show one frame at full
  // opacity before snapping back to the start of the animation.
  const [surfaceEnter, setSurfaceEnter] = useState(false);
  const enteredMode = useRef(appMode);
  useLayoutEffect(() => {
    if (enteredMode.current === appMode) return;
    enteredMode.current = appMode;
    setSurfaceEnter(appMode === "coding");
  }, [appMode]);

  /**
   * First-run setup: no stored projects, no resumed work, nothing written yet.
   * Existing installs (recents, history, a non-blank session) never see it.
   */
  const showOnboarding =
    !onboardingDone &&
    !windowTransfer &&
    recents.length === 0 &&
    sessions.every((session) => isBlankSession(session));

  return (
    <div
      className={`flex h-full text-content ${
        HAS_NATIVE_GLASS ? "bg-background-base/40" : "bg-background-base"
      }`}
    >
      {railVisible ? (
        <ProjectRail
          cwd={sidebarCwd}
          recents={recents}
          inboxUnseen={inboxUnseen}
          busyPaths={sessions.flatMap((session) =>
            session.busy && session.cwd ? [session.cwd] : [],
          )}
          liveAgents={liveAgents}
          activeSessionId={active?.id}
          onSelectAgent={onSelectLiveAgent}
          canGoBack={tabVisitNav.canBack || surfaceOpen}
          canGoForward={tabVisitNav.canForward}
          onGoBack={onRailBack}
          onGoForward={onRailForward}
          onSearch={onOpenSearch}
          searchActive={searchViewOpen}
          onOpenInbox={onOpenInbox}
          inboxActive={inboxViewOpen}
          notesEnabled={notesEnabled}
          onOpenNotes={notesEnabled ? onOpenNotes : undefined}
          notesActive={notesViewOpen}
          onOpenUsage={onOpenUsage}
          usageActive={usageViewOpen}
          onOpenActivity={onOpenActivity}
          activityActive={activityViewOpen}
          onOpenAutomations={onOpenAutomations}
          automationsActive={automationsViewOpen}
          onTogglePanel={onToggleProjectRail}
          mode={appMode}
          onModeChange={setAppMode}
          onSelectProject={onSelectProject}
          onOpenProject={pickProject}
          onRemoveProject={onRemoveProject}
          settingsOpen={settingsOpen}
          settingsSection={settingsSection}
          onOpenSettings={onOpenSettings}
          onSelectSettingsSection={onSelectSettingsSection}
          onCloseSettings={onCloseSettings}
          profileMenuOpen={profileMenuOpen}
          onProfileMenuOpenChange={setProfileMenuOpen}
          onSwitchProfile={onSwitchProfile}
          onManageProfiles={onManageProfiles}
          updateNotice={updateNotice}
          onOpenWhatsNew={onOpenWhatsNew}
          onDismissUpdate={() => setUpdateNotice(null)}
        />
      ) : null}

      {/* Workspace stays mounted while Chat is in front — terminals, editors, and
          streaming turns must not be torn down by a mode switch — but it is
          display:none and inert, not merely covered by a translucent panel. */}
      <div
        className={workMode ? "hidden" : "body-glass flex min-h-0 min-w-0 flex-1 flex-col"}
        inert={workMode || undefined}
      >
        <div
          className={surfaceOpen ? "hidden" : "flex min-h-0 min-w-0 flex-1 flex-col"}
          aria-hidden={surfaceOpen}
          inert={surfaceOpen || undefined}
        >
          {!IS_MAC ? (
            <MenuBar
              onNew={onNew}
              onNewTerminal={onNewTerminal}
              onToggleTerminal={onToggleProjectDock}
              onGoToFile={onGoToFile}
              onGoToSymbol={onGoToSymbol}
              onToggleSidebar={onToggleSidebar}
              onShowSourceControl={onToggleChanges}
              onCloseCurrentTab={activeTabId ? () => onCloseTab(activeTabId) : undefined}
              onCloseOtherTabs={onCloseOtherTabs}
              onPickProject={pickProject}
              onFindInProject={onFindInProject}
              onSearch={onOpenSearch}
              onCommandPalette={() => setPaletteOpen((open) => !open)}
              onOpenInbox={onOpenInbox}
              onOpenNotes={notesEnabled ? onOpenNotes : undefined}
              onZoomIn={() => {
                const next = saveUiScale(zoomInUiScale(loadUiScale()));
                void applyUiScale(next);
              }}
              onZoomOut={() => {
                const next = saveUiScale(zoomOutUiScale(loadUiScale()));
                void applyUiScale(next);
              }}
              onZoomReset={() => {
                saveUiScale(UI_SCALE_DEFAULT);
                void applyUiScale(UI_SCALE_DEFAULT);
              }}
            />
          ) : null}
          <TitleBar
            tabs={titleTabs}
            activeId={activeTabId}
            cwd={sidebarCwd}
            projectRailOpen={projectRailOpen}
            onToggleSidebar={onToggleSidebar}
            onSelect={activateTab}
            onNew={onNew}
            onNewTerminal={onNewTerminal}
            projectDockActive={!!currentProjectDock && currentProjectDock.pane.files.length > 0}
            dockSurface={currentProjectDock?.surface ?? null}
            dockOpen={dockVisible}
            onShowDockSurface={onShowDockSurface}
            onToggleDock={onToggleProjectDock}
            onOpenSettings={onOpenSettings}
            onOpenInbox={onOpenInbox}
            onOpenNotes={notesEnabled ? onOpenNotes : undefined}
            onClose={onCloseTab}
            onReorder={onReorderTabs}
            onGoToFile={onGoToFile}
            recents={recents}
            onSelectProject={onSelectProject}
            mode={appMode}
            onModeChange={setAppMode}
          />

          <main
            className={`relative min-h-0 min-w-0 flex-1 ${surfaceEnter ? "surface-enter" : ""}`}
            onAnimationEnd={(event) => {
              // Everything streaming inside the workspace animates too, so only
              // this element's own run ends the entrance.
              if (event.target === event.currentTarget) setSurfaceEnter(false);
            }}
          >
            <div ref={dockGridRef} className="absolute inset-0 grid h-full min-h-0 min-w-0">
              {projectDocks.map((dock) => {
                const show = dock.open && sameProjectPath(dock.projectPath, projectCwd);
                return (
                  <div
                    key={dock.projectPath}
                    className={show ? "h-full min-h-0 min-w-0 w-full overflow-hidden" : "hidden"}
                    style={show ? { gridArea: "dock" } : undefined}
                    aria-hidden={!show}
                  >
                    <DockPanel
                      dock={dock}
                      focused={show && projectDockFocused}
                      visible={show}
                      project={dockProject}
                      sessions={dockSessions}
                      onFocus={focusProjectDock}
                      onHide={onHideProjectDock}
                      onSideChange={onProjectDockSide}
                      onSurfaceChange={onDockSurfaceChange}
                      onBrowserChange={onDockBrowserChange}
                      onSizePaint={paintDockSize}
                      onSizeCommit={commitDockSize}
                      onAddTerminal={() => onOpenTerminal(active?.cwd ?? projectCwd)}
                      onSelectTerminal={onSelectProjectDock}
                      onCloseTerminal={onCloseProjectDock}
                      onReorderTerminals={onReorderProjectDocks}
                      onTerminalMetaChange={onTerminalMetaChange}
                    />
                  </div>
                );
              })}
              <div className="relative flex min-h-0 min-w-0 flex-row" style={{ gridArea: "main" }}>
                <div className="relative min-h-0 min-w-0 flex-1">
                  {tabs.map((tab) => (
                    <div
                      key={tab.id}
                      aria-hidden={tab.id !== activeTabId}
                      className={
                        tab.id === activeTabId
                          ? "absolute inset-0 flex h-full min-h-0 flex-col"
                          : "hidden"
                      }
                    >
                      <div className="flex h-full min-h-0 min-w-0 flex-1 flex-col">
                        <PaneTree
                          visible={tab.id === activeTabId}
                          layout={tab.layout}
                          sessions={sessions}
                          editorPanes={[...tab.editorPanes, ...(tab.terminalPanes ?? [])]}
                          dirtyFileIds={dirtyFiles}
                          fileErrorCounts={fileErrorCounts}
                          focusedId={
                            tab.id === activeTabId && !tab.diffFocused && !projectDockFocused
                              ? tab.focusedId
                              : ""
                          }
                          composerFocused={composerFocused && !projectDockFocused}
                          recents={recents}
                          hideProjectPicker
                          onFocus={onFocusPane}
                          onClose={onClosePane}
                          onSelectFile={onSelectFileSurface}
                          onCloseFile={onCloseFile}
                          onReorderFiles={onReorderFiles}
                          onFileDirtyChange={onFileDirtyChange}
                          onFileErrorCountChange={onFileErrorCountChange}
                          onRatio={(splitId, index, ratio) =>
                            onRatio(tab.id, splitId, index, ratio)
                          }
                          onCwdChange={onCwdChange}
                          onBranchChange={onBranchChange}
                          onModelChange={onModelChange}
                          onModelSettingsChange={onModelSettingsChange}
                          onRuntimeModeChange={onRuntimeModeChange}
                          onSubmit={onSubmit}
                          queues={queues}
                          queuePausedIds={stoppedSessions.current}
                          onRemoveQueued={onRemoveQueued}
                          onEditQueued={onEditQueued}
                          onQueuedEditingChange={onQueuedEditingChange}
                          onSteerQueued={onSteerQueued}
                          onResumeQueue={onResumeQueue}
                          onStop={onStop}
                          onInboxCardDismiss={onInboxCardDismiss}
                          onNoteCardDismiss={onNoteCardDismiss}
                          onHandoffCardDismiss={onHandoffCardDismiss}
                          onApproval={onApproval}
                          onQuestionReply={onQuestionReply}
                          onOpenFile={onOpenFile}
                          editorNavigation={editorNavigation}
                          lspCommands={lspCommands}
                          onOpenDiff={onOpenDiff}
                          onOpenPlan={onOpenPlan}
                          onOpenSubagent={onOpenSubagent}
                          onSecondOpinion={onSecondOpinion}
                          onHandoff={onHandoff}
                          onStartRace={onStartRace}
                          raceProgress={raceProgress}
                          onViewRace={onViewRace}
                          onMovePane={onMovePane}
                          onNewTerminal={onNewTerminalInSession}
                          onTerminalMetaChange={onTerminalMetaChange}
                        />
                      </div>
                    </div>
                  ))}
                </div>
              </div>
            </div>
          </main>
        </div>
        {/* One chain, not six independent branches: these surfaces are flex
            siblings, so a missed close would split the window between two of
            them rather than replace one with the other. */}
        {searchViewOpen ? (
          <SearchView
            open
            cwd={sidebarCwd}
            recents={recents}
            history={projectHistory}
            sessions={sessions}
            focusToken={searchViewFocusToken}
            besideRail={projectRailOpen}
            onClose={onLeaveSearch}
            onToggleSidebar={onToggleSidebar}
            onOpenFile={onOpenFile}
            onOpenSession={onSelectHistorySession}
            onOpenProject={onSelectProject}
          />
        ) : inboxViewOpen ? (
          <InboxView
            cwd={sidebarCwd}
            recents={recents}
            besideRail={projectRailOpen}
            onClose={onLeaveInbox}
            onToggleSidebar={onToggleSidebar}
            onStart={onStartInboxItem}
          />
        ) : usageViewOpen ? (
          <UsageView
            besideRail={projectRailOpen}
            onClose={onLeaveUsage}
            onToggleSidebar={onToggleSidebar}
          />
        ) : activityViewOpen ? (
          <ActivityView
            sessions={history}
            besideRail={projectRailOpen}
            onClose={onLeaveActivity}
            onToggleSidebar={onToggleSidebar}
            onOpenSession={onSelectHistorySession}
          />
        ) : automationsViewOpen ? (
          <AutomationsView
            projects={automationProjects}
            besideRail={projectRailOpen}
            onClose={onLeaveAutomations}
            onToggleSidebar={onToggleSidebar}
            onOpenSession={(sessionId, hostId) => {
              onLeaveAutomations();
              void onSelectHistorySession(sessionId, hostId);
            }}
          />
        ) : notesViewOpen ? (
          <NotesView
            besideRail={projectRailOpen}
            cwd={projectCwd}
            onClose={onLeaveNotes}
            onToggleSidebar={onToggleSidebar}
          />
        ) : settingsOpen ? (
          <SettingsView
            section={settingsSection}
            cwd={sidebarCwd}
            sessions={sidebarHistory}
            besideRail
            onClose={onCloseSettings}
            onOpenSession={onOpenArchivedSession}
            onArchiveSession={onArchiveHistorySession}
            onDeleteSession={onDeleteHistorySession}
            onRestoreProject={onRestoreProject}
            onDeleteProject={(path) => onRemoveProject(path, { purgeData: true })}
            onSwitchProfile={onSwitchProfile}
            onOpenWhatsNew={onOpenWhatsNew}
          />
        ) : null}
        {raceView ? (
          <RaceCompare
            race={raceView}
            sessions={sessions}
            onStopOne={onStop}
            onStopAll={() => stopRaceAll(raceView.runnerIds)}
            onClose={closeRaceView}
          />
        ) : null}
        {surfaceOpen ? null : (
          <UsageFooter
            providers={usageProviders}
            onOpenUsage={onOpenUsage}
            session={usageSession}
            terminals={runningTerminals}
            terminalOpen={runningTerminalOpen}
            onToggleTerminal={onToggleRunningTerminal}
          />
        )}
      </div>

      {workMode ? (
        <WorkView
          mode={appMode}
          onModeChange={setAppMode}
          onOpenSettings={onOpenSettings}
          profileMenuOpen={profileMenuOpen}
          onProfileMenuOpenChange={setProfileMenuOpen}
          onSwitchProfile={onSwitchProfile}
          onManageProfiles={onManageProfiles}
          updateNotice={updateNotice}
          onOpenWhatsNew={onOpenWhatsNew}
          onDismissUpdate={() => setUpdateNotice(null)}
        />
      ) : null}

      <CommandPalette
        open={paletteOpen}
        handlers={paletteHandlers}
        onClose={() => setPaletteOpen(false)}
      />

      {filePickerOpen ? (
        <FilePicker
          open
          cwd={gitCwd}
          openPaths={openFilePaths}
          onOpenFile={onOpenFile}
          onClose={() => setFilePickerOpen(false)}
        />
      ) : null}

      {symbolPickerOpen ? (
        <SymbolPicker
          open
          cwd={gitCwd}
          path={focusedEditorPath}
          onOpenFile={onOpenFile}
          onClose={() => setSymbolPickerOpen(false)}
        />
      ) : null}

      <ApprovalToasts
        notices={hiddenApprovalToasts}
        onFocusSession={onOpenApprovalSession}
        onApproval={onApproval}
      />
      {whatsNewVersion ? (
        <WhatsNewDialog version={whatsNewVersion} onClose={() => setWhatsNewVersion(null)} />
      ) : null}
      {hostPickerOpen ? (
        <HostProjectDialog
          onCancel={() => setHostPickerOpen(false)}
          onPickLocal={() => void pickLocalProject()}
          onOpen={(ref) => {
            setHostPickerOpen(false);
            onSelectProject(ref);
          }}
        />
      ) : null}
      {switchingToProfile ? <ProfileSwitchOverlay target={switchingToProfile} /> : null}
      {profileSwitchConfirm !== null ? (
        <ProfileSwitchConfirm
          target={findProfile(loadProfiles(), profileSwitchConfirm) ?? null}
          running={inFlightSessions(sessions, tabs)}
          terminalCount={projectDocks.reduce((count, dock) => count + dock.pane.files.length, 0)}
          onCancel={() => setProfileSwitchConfirm(null)}
          onConfirm={onConfirmProfileSwitch}
        />
      ) : null}
      {showOnboarding ? (
        <OnboardingView
          cwd={projectCwd}
          onPickProject={() => void pickProject()}
          onComplete={onCompleteOnboarding}
        />
      ) : null}
    </div>
  );
}

/** Every file path open in an editor pane, across every tab. */
function openEditorPaths(tabs: WorkspaceTab[]): string[] {
  const paths: string[] = [];
  for (const tab of tabs) {
    for (const pane of tab.editorPanes) {
      for (const file of pane.files) {
        if (isFilesystemTab(file)) paths.push(file.path);
      }
    }
  }
  return paths;
}

/** `pathKey` of every open file with unsaved changes, across every tab. */
function dirtyFilePaths(tabs: WorkspaceTab[], dirtyFileIds: ReadonlySet<string>): Set<string> {
  const paths = new Set<string>();
  for (const tab of tabs) {
    for (const pane of tab.editorPanes) {
      for (const file of pane.files) {
        if (isFilesystemTab(file) && dirtyFileIds.has(file.id)) paths.add(pathKey(file.path));
      }
    }
  }
  return paths;
}

function selectedChangePath(tab: WorkspaceTab, gitCwd?: string): string | undefined {
  const file = focusedFileTab(tab);
  if (!file || !isFilesystemTab(file) || !file.review) return undefined;
  return displayPath(file.path, gitCwd || file.cwd);
}

function selectedCommitSha(tab: WorkspaceTab): string | undefined {
  const focused = focusedFileTab(tab);
  if (focused && isCommitTab(focused)) return focused.commit.sha;
  for (const pane of tab.editorPanes) {
    const file = pane.files.find((entry) => entry.id === pane.activeFileId);
    if (file && isCommitTab(file)) return file.commit.sha;
  }
}
