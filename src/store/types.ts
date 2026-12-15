import type {
  AiAgentId, ClaudeCliInfo, AgentPermissionDefaults, SessionLaunchOptions,
  GitCloneTask, GitCommitMessageProfile, ProjectOpenBehavior, Session,
  TerminalQuickCommand, QuickCommandUsage, WindowMode, WindowProjectContext,
} from "@/types";
import type { AttentionItem } from "@/lib/attention";
import type { PixelPetConfig } from "@/lib/pixelPetConfig";

import type {
  AgentHookDiagnostic, AttentionDiagnostics, AttentionEventDiagnostic,
  NotificationDeliveryDiagnostic,
} from "@/lib/attentionDiagnostics";
import type { MimoAuthMode } from "@/lib/mimoAsr";
import type { AsrLanguage } from "@/lib/asrLanguage";
import type { RemoteNotificationProvider } from "@/lib/remoteNotifications";
import type { NetworkProxySlice } from "./slices/networkProxy";
import type { TerminalCompletionNotificationSlice } from "./slices/terminalCompletionNotification";
import type { TerminalCompletionRuntimeSlice } from "./slices/terminalCompletionRuntime";
import type { VoicePolishSlice } from "./slices/voicePolish";
import type { ProjectInfo, RecentProjectEntry } from "./utils/recentProjects";
import type { RemoteAgentId, RemoteConnection, RemoteHost, RemoteHostDraft, RemoteInspection, RemoteSession, RemoteSessionTab } from "@/lib/remote";
import type { ShortcutAction, ShortcutOverrides } from "@/constants/shortcuts";

/** 所有项目窗口共享的宠物外观、行为及角色文件。 */
export interface PixelPetSettings {
  visible: boolean;
  config: PixelPetConfig;
  filePath: string | null;
}

export interface GitConflictDraft {
  detail: import("@/types").GitConflictDetail;
  result: string;
  initialResult: string;
}

export interface GitConflictDraftState {
  drafts: Record<string, GitConflictDraft>;
  busy: Record<string, boolean>;
  setOperationBusy: (projectPath: string, busy: boolean) => boolean;
  setDraft: (key: string, detail: import("@/types").GitConflictDetail) => void;
  setResult: (key: string, result: string) => void;
  clearDraft: (key: string) => void;
}

export type { ProjectInfo, RecentProjectEntry } from "./utils/recentProjects";
export type { RemoteNotificationProvider } from "@/lib/remoteNotifications";

export interface QuickCommandUsageState {
  usageByProject: QuickCommandUsage;
  selectedByProject: Record<string, string>;
  setProjectUsage: (projectPath: string, usage: Record<string, number>) => void;
  setSelectedCommand: (projectPath: string, commandId: string) => void;
  setCommandUsed: (projectPath: string, commandId: string) => Promise<void>;
}

export interface ProjectIconPreference {
  color: number;
  mode: "auto" | "initials" | "emoji" | "image";
  emoji?: string;
  image?: string;
  revision: number;
}

export interface ProjectIconEntry {
  src: string | null;
  checkedAt: number;
}

export interface ProjectIconEditor {
  loaded: boolean;
  project: ProjectInfo;
  draft: ProjectIconPreference;
  loading: boolean;
  saving: boolean;
  importing: boolean;
  error: string | null;
}

export interface ProjectIconsState {
  icons: Record<string, ProjectIconEntry>;
  loading: Record<string, boolean>;
  preferences: Record<string, ProjectIconPreference>;
  colors: Record<string, number>;
  initialized: boolean;
  editor: ProjectIconEditor | null;
  setInitialized: (legacyPaths: string[]) => Promise<void>;
  setPreference: (path: string, preference: ProjectIconPreference) => void;
  setProjectIcon: (path: string) => Promise<void>;
  setProjectIconFailed: (path: string, src: string) => void;
  setEditor: (project: ProjectInfo) => Promise<void>;
  setEditorDraft: (patch: Partial<ProjectIconPreference>) => void;
  setEditorClosed: () => void;
  setEditorImage: () => Promise<void>;
  setEditorSaved: () => Promise<void>;
}

export interface AgentInstructionDocument {
  exists: boolean | null;
  content: string;
  draft: string;
  encoding?: string | null;
  loading: boolean;
  saving: boolean;
  loaded: boolean;
  error: string | null;
}

export interface AgentInstructionsState {
  documents: Record<string, AgentInstructionDocument>;
  setDraft: (filePath: string, draft: string) => void;
}

export interface AsrLanguageSlice {
  asrLanguage: AsrLanguage;
  setAsrLanguage: (language: AsrLanguage) => void;
}

export interface ShortcutSettingsState {
  overrides: ShortcutOverrides;
  pendingOverrides: boolean;
  recordingAction: ShortcutAction | null;
  preparing: boolean;
  setShortcut: (action: Exclude<ShortcutAction, "voiceInput">, keys: string) => void;
  setDefaultShortcut: (action?: Exclude<ShortcutAction, "voiceInput">) => void;
  setOverrides: (value: unknown) => void;
  setPersistedOverrides: (value: unknown) => void;
  setRecordingAction: (action: ShortcutAction | null) => Promise<void>;
}

export type ThemeMode = "light-glass" | "light-warm" | "dark-starry" | "dark-mocha";

export type ThemeCategory = "light" | "dark" | "system";

export type Language = "zh_CN" | "en" | "ja";

export type SidebarSection = "project" | "sessions" | "git";

export type NotificationSoundType =
  | "resolve"
  | "query"
  | "fault"
  | "default"
  | "waiting"
  | "alert"
  | "chime"
  | "bell"
  | "glass"
  | "bloom"
  | "pebble"
  | "pulse"
  | "signal"
  | "slate"
  | "aurora"
  | "hush";

export type NotificationEvent = "taskComplete" | "error" | "waiting";

export type RemoteNotificationEvent = "completed" | "error" | "waiting" | "permission";

export type RemoteNotificationEventMap = Record<RemoteNotificationEvent, boolean>;

export interface RemoteNotificationChannel {
  enabled: boolean;
  thresholdMs: number;
  events: RemoteNotificationEventMap;
}

export type RemoteNotificationChannels = Record<RemoteNotificationProvider, RemoteNotificationChannel>;

export type SessionRuntimeStatus = "starting" | "running" | "waiting" | "completed" | "error" | "stopped";

export type VoiceInputTarget = "terminal" | "system";

export type DashScopeRegion = "beijing" | "singapore" | "us";

export type TerminalShell = "powershell" | "cmd";

export type TerminalRenderer = "webgl" | "standard";

export type SessionEventType =
  | "session_started"
  | "session_resumed"
  | "assistant_complete"
  | "waiting_input"
  | "permission_request"
  | "tool_blocked"
  | "process_exit"
  | "process_error"
  | "hook_error"
  | "heartbeat_timeout"
  | "terminal_command_complete";

export type TabKind =
  | "session"
  | "settings"
  | "scheduled-tasks"
  | "skill-market"
  | "diff"
  | "git-log"
  | "file-history"
  | "file-version"
  | "preview"
  | "file";

export type TabDropPosition = "before" | "after";

export type SplitDirection = "left" | "right" | "up" | "down";

export type SplitMode = "copy" | "move";

export type FileDocumentKind = "text" | "image" | "pdf" | "binary";

export interface SessionStreamEvent {
  id: string;
  revision?: number | null;
  sessionId: string;
  projectPath: string;
  sessionName: string;
  eventType: SessionEventType;
  title: string;
  body: string;
  severity: "info" | "success" | "warning" | "error";
  source: string;
  requiresAttention: boolean;
  actionable: boolean;
  dedupeKey?: string | null;
  createdAt: number;
  metadata?: Record<string, unknown>;
  read?: boolean;
  observedAtDelivery?: boolean;
}

export interface NotificationSoundMap {
  taskComplete: NotificationSoundType;
  error: NotificationSoundType;
  waiting: NotificationSoundType;
}

export interface TabEntity {
  id: string;
  kind: TabKind;
  resourceId: string;
  gitLogTarget?: { hash: string; root: string; request: number };
  title: string;
  closable: boolean;
  pinned: boolean;
  dirty: boolean;
  preview: boolean;
  markdownViewMode?: "source" | "split" | "preview" | "edit";
  createdAt: number;
  lastActivatedAt: number;
}

export interface FileDocumentState {
  path: string;
  name: string;
  kind: FileDocumentKind;
  readOnly: boolean;
  sizeBytes?: number | null;
  largeFile?: boolean;
  modifiedAtMs?: number | null;
}

export interface GitDiffDocumentState {
  tabId: string;
  path: string;
  oldPath?: string | null;
  name: string;
  staged: boolean;
  revision?: string | null;
  changeKind?: string | null;
  hunkActionsAvailable?: boolean;
  originalContent: string;
  modifiedContent: string;
  originalLabel: string;
  modifiedLabel: string;
  isBinary: boolean;
  contentKind?: "text" | "binary" | "gitlink" | "image";
  originalImage?: string | null;
  modifiedImage?: string | null;
}

export interface PaneState {
  id: string;
  tabIds: string[];
  activeTabId: string | null;
  history: string[];
}

export type LayoutNode =
  | { type: "pane"; paneId: string }
  | {
      type: "split";
      direction: "horizontal" | "vertical";
      ratio: number;
      first: LayoutNode;
      second: LayoutNode;
    };

export interface WorkspaceLayout {
  root: LayoutNode;
}

export interface DragState {
  type: "tab-reorder" | "tab-move" | "pane-split";
  sourceTabId: string;
  sourcePaneId: string;
  targetPaneId: string | null;
  targetTabId: string | null;
  position: TabDropPosition | "into-empty-pane" | null;
  phase: "pressing" | "dragging" | "dropping";
  startedAt: number;
}

export interface ResourceDragEntry {
  path: string;
  kind: "file" | "directory";
  name: string;
}

export interface ResourceDragState {
  type: "agent-resource";
  projectPath: string;
  entries: ResourceDragEntry[];
  x: number;
  y: number;
  phase: "dragging" | "dropping";
  startedAt: number;
}

export interface ProjectWorkspace {
  tabsById: Record<string, TabEntity>;
  panesById: Record<string, PaneState>;
  layout: WorkspaceLayout;
  activePaneId: string | null;
  focusedTabId: string | null;
}

export interface ArchivedSessionTarget {
  projectPath: string;
  sessionId: string;
}

export interface ArchiveSessionActions {
  restoreArchivedSessions: (targets: readonly ArchivedSessionTarget[]) => Promise<number>;
  removeArchivedSessions: (targets: readonly ArchivedSessionTarget[]) => Promise<number>;
}

export interface AppState
  extends NetworkProxySlice,
    TerminalCompletionNotificationSlice,
    TerminalCompletionRuntimeSlice,
    VoicePolishSlice,
    AsrLanguageSlice,
    ArchiveSessionActions {
  windowContextReady: boolean;
  windowMode: WindowMode;
  windowLabel: string;
  windowProject: ProjectInfo | null;
  lastProject: ProjectInfo | null;
  startupRestoreLastProject: boolean;
  projectOpenBehavior: ProjectOpenBehavior;
  explorerContextMenuEnabled: boolean;
  claudeCliInfo: ClaudeCliInfo | null;
  recentProjects: RecentProjectEntry[];
  // Project
  currentProject: ProjectInfo | null;
  projectSessions: Record<string, Session[]>;
  projectArchivedSessions: Record<string, Session[]>;
  projectWorkspaces: Record<string, ProjectWorkspace>;
  sessions: Session[];
  // Workspace snapshots for current project
  tabsById: Record<string, TabEntity>;
  panesById: Record<string, PaneState>;
  layout: WorkspaceLayout;
  activePaneId: string | null;
  focusedTabId: string | null;
  dragState: DragState | null;
  resourceDragState: ResourceDragState | null;
  fileDocuments: Record<string, FileDocumentState>;
  gitDiffDocuments: Record<string, GitDiffDocumentState>;
  // Compatibility snapshots for existing UI
  activeSessionId: string | null;
  openTabs: string[];
  sidebarCollapsed: boolean;
  sidebarWidth: number;
  activeSidebarSection: SidebarSection;
  sidebarPinnedCollapsed: boolean;
  sidebarSessionsCollapsed: boolean;
  sidebarStaleSessionsCollapsed: boolean;
  staleSessionDays: number;
  sidebarGitChangesCollapsed: boolean;
  sidebarGitGraphCollapsed: boolean;
  pixelPetVisible: boolean;
  pixelPetConfig: PixelPetConfig;
  pixelPetFilePath: string | null;
  pixelPetFileRevision: number;
  pixelPetFileSnapshot: import("@/lib/pixelPetFile").PixelPetFileSnapshot | null;
  pixelPetFileError: string | null;
  gitChangeCount: number;
  gitAheadCount: number;
  gitBehindCount: number;
  // Theme
  lightTheme: ThemeMode;
  darkTheme: ThemeMode;
  themeCategory: ThemeCategory;
  systemPrefersDark: boolean;
  language: Language;
  // Terminal
  editorFontSize: number;
  nativeEditorRecovery: boolean;
  nativeEditorLigatures: boolean;
  terminalFontSize: number;
  terminalCursorBlink: boolean;
  terminalScrollback: number;
  terminalRenderer: TerminalRenderer;
  defaultTerminalShell: TerminalShell;
  // Quick Commands
  terminalQuickCommands: TerminalQuickCommand[];
  // Agents
  defaultAgentId: AiAgentId | null;
  gitAutoFetch: boolean;
  gitAutoFetchIntervalMinutes: number;
  gitCommitMessageProfiles: GitCommitMessageProfile[];
  defaultGitCommitMessageProfileId: string;
  // Security
  agentPermissionDefaults: AgentPermissionDefaults;
  // Notification
  notificationEnabled: boolean;
  notificationSoundEnabled: boolean;
  notificationSoundMap: NotificationSoundMap;
  notificationThresholdMs: number;
  remoteNotificationChannels: RemoteNotificationChannels;
  sessionEvents: SessionStreamEvent[];
  projectAttentionItems: Record<string, AttentionItem[]>;
  attentionDiagnostics: AttentionDiagnostics;
  unreadTotal: number;
  gitCloneTasks: GitCloneTask[];
  // Voice Recognition (ASR)
  asrApiKey: string;
  asrAuthMode: MimoAuthMode;
  asrModel: string;
  asrRegion: DashScopeRegion;
  asrBaseUrl: string;
  voiceShortcut: string;
  voiceInputTarget: VoiceInputTarget;
  voiceTriggerVisible: boolean;
  setClaudeCliInfo: (info: ClaudeCliInfo | null) => void;
  initializeWindowContext: (context: WindowProjectContext) => void;
  // Project actions
  setRecentProjects: (projects: RecentProjectEntry[]) => void;
  setLastProject: (project: ProjectInfo | null) => void;
  setCurrentProject: (project: ProjectInfo) => void;
  addSession: (session: Session, options?: { openInWorkspace?: boolean }) => void;
  setActiveSession: (id: string | null, paneId?: string) => void;
  openTab: (tabId: string) => void;
  openFileTab: (path: string, options?: { preview?: boolean }) => string | null;
  openGitDiffTab: (
    document: Omit<GitDiffDocumentState, "tabId">,
    options?: { preview?: boolean },
  ) => string | null;
  openGitLogTab: (path: string, hash: string, root: string) => string | null;
  openGitFileHistoryTab: (filePath: string) => string | null;
  openGitFileVersionTab: (params: {
    oid: string;
    shortOid?: string;
    filePath: string;
  }) => string | null;
  promoteTab: (tabId: string) => void;
  closeTab: (tabId: string, paneId?: string) => void;
  registerFileDocument: (document: FileDocumentState) => void;
  setTabDirty: (tabId: string, dirty: boolean) => void;
  setTabMarkdownViewMode: (tabId: string, mode: "source" | "split" | "preview" | "edit") => void;
  reorderTabs: (
    sourceTabId: string,
    targetTabId: string,
    position: TabDropPosition,
    paneId?: string
  ) => void;
  moveTab: (
    tabId: string,
    sourcePaneId: string,
    targetPaneId: string,
    targetTabId?: string | null,
    position?: TabDropPosition
  ) => void;
  setWorkspaceSplitRatio: (splitPath: number[], ratio: number) => void;
  splitTab: (tabId: string, direction: SplitDirection, paneId?: string, mode?: SplitMode) => void;
  setDragState: (dragState: DragState | null) => void;
  setResourceDragState: (dragState: ResourceDragState | null) => void;
  updateSession: (sessionId: string, updates: Partial<Session>) => void;
  removeSession: (sessionId: string) => void;
  removeAllSessions: () => void;
  togglePinSession: (sessionId: string) => void;
  archiveSession: (sessionId: string) => void;
  archiveAllSessionsInSection: (section: "pinned" | "normal") => void;
  setSidebarCollapsed: (collapsed: boolean) => void;
  setSidebarWidth: (width: number) => void;
  toggleSidebar: () => void;
  setActiveSidebarSection: (section: SidebarSection) => void;
  togglePinnedCollapsed: () => void;
  toggleSessionsCollapsed: () => void;
  toggleStaleSessionsCollapsed: () => void;
  setStaleSessionDays: (days: number) => void;
  setPinnedCollapsed: (collapsed: boolean) => void;
  toggleGitChangesCollapsed: () => void;
  togglePixelPetVisible: () => void;
  setPixelPetVisible: (visible: boolean) => void;
  setPixelPetConfig: (config: PixelPetConfig) => void;
  setPixelPetFilePath: (path: string | null) => void;
  resetPixelPetConfig: () => void;
  toggleGitGraphCollapsed: () => void;
  setGitChangeCount: (count: number) => void;
  setGitSyncCounts: (ahead: number, behind: number) => void;
  // Theme actions
  setLightTheme: (theme: ThemeMode) => void;
  setDarkTheme: (theme: ThemeMode) => void;
  setThemeCategory: (category: ThemeCategory) => void;
  setSystemPrefersDark: (value: boolean) => void;
  setLanguage: (lang: Language) => void;
  setStartupRestoreLastProject: (enabled: boolean) => void;
  setProjectOpenBehavior: (behavior: ProjectOpenBehavior) => void;
  setExplorerContextMenuEnabled: (enabled: boolean) => void;
  // Terminal actions
  setEditorFontSize: (size: number) => void;
  setNativeEditorRecovery: (enabled: boolean) => void;
  setNativeEditorLigatures: (enabled: boolean) => void;
  setTerminalFontSize: (size: number) => void;
  setTerminalCursorBlink: (blink: boolean) => void;
  setTerminalScrollback: (rows: number) => void;
  setTerminalRenderer: (renderer: TerminalRenderer) => void;
  setDefaultTerminalShell: (shell: TerminalShell) => void;
  // Quick Commands actions
  setTerminalQuickCommands: (commands: TerminalQuickCommand[]) => void;
  removeTerminalQuickCommand: (id: string) => void;
  // Agent actions
  setDefaultAgentId: (agentId: AiAgentId | null) => void;
  setGitAutoFetch: (enabled: boolean, intervalMinutes?: number) => void;
  setGitCommitMessageProfiles: (
    profiles: GitCommitMessageProfile[],
    defaultProfileId: string,
  ) => void;
  // Security actions
  setAllAgentPermissionDefaults: (defaults: AgentPermissionDefaults) => void;
  setAgentPermissionDefaults: (agentId: AiAgentId, launchOptions?: SessionLaunchOptions) => void;
  // Notification actions
  setNotificationEnabled: (enabled: boolean) => void;
  setNotificationSoundEnabled: (enabled: boolean) => void;
  setNotificationSoundMap: (event: NotificationEvent, sound: NotificationSoundType) => void;
  setNotificationThreshold: (thresholdMs: number) => void;
  setRemoteNotificationEnabled: (provider: RemoteNotificationProvider, enabled: boolean) => void;
  setRemoteNotificationThreshold: (provider: RemoteNotificationProvider, thresholdMs: number) => void;
  setRemoteNotificationEvent: (
    provider: RemoteNotificationProvider,
    event: RemoteNotificationEvent,
    enabled: boolean,
  ) => void;
  pushSessionEvent: (event: SessionStreamEvent) => "accepted" | "duplicate" | "stale";
  markSessionRead: (sessionId: string) => void;
  focusSessionFromEvent: (event: SessionStreamEvent) => void;
  markAttentionSeen: (id: string) => void;
  resolveAttention: (id: string, reason: string) => void;
  dismissAttention: (id: string) => void;
  resolveAttentionForSession: (sessionId: string, reason: string) => void;
  setAgentHookDiagnostic: (diagnostic: AgentHookDiagnostic) => void;
  recordAttentionEventDiagnostic: (diagnostic: AttentionEventDiagnostic) => void;
  recordNotificationDelivery: (diagnostic: NotificationDeliveryDiagnostic) => void;
  upsertGitCloneTask: (task: GitCloneTask) => void;
  removeGitCloneTask: (taskId: string) => void;
  activeTheme: () => ThemeMode;
  // Voice Recognition (ASR) actions
  setAsrApiKey: (apiKey: string) => void;
  setAsrAuthMode: (authMode: MimoAuthMode) => void;
  setAsrModel: (model: string) => void;
  setAsrRegion: (region: DashScopeRegion) => void;
  setAsrBaseUrl: (baseUrl: string) => void;
  setVoiceShortcut: (keys: string) => void;
  setVoiceInputTarget: (target: VoiceInputTarget) => void;
  setVoiceTriggerVisible: (visible: boolean) => void;
}

// 底部脚本运行器使用独立 store，不扩充主 AppState。
export type BottomRunnerTabStatus = "starting" | "running" | "success" | "error" | "stopped" | "completed";
export interface BottomRunnerTab {
  id: string;
  sessionId: string;
  commandId: string;
  commandLabel: string;
  commandText: string;
  projectPath: string;
  shell: TerminalShell;
  status: BottomRunnerTabStatus;
  exitCode: number | null;
  startTime: number;
  endTime: number | null;
}
export interface RunnerLogSearchState {
  open: boolean;
  query: string;
  resultIndex: number;
  resultCount: number;
  request: number;
  focusRequest: number;
  direction: "next" | "previous";
}
export interface BottomRunnerState {
  open: boolean;
  height: number;
  maximized: boolean;
  autoScroll: boolean;
  wordWrap: boolean;
  colorizeLogs: boolean;
  searchBySession: Record<string, RunnerLogSearchState>;
  tabsByProject: Record<string, BottomRunnerTab[]>;
  activeTabIdByProject: Record<string, string | null>;
  setOpen: (open: boolean) => void;
  toggleOpen: () => void;
  setHeight: (height: number, viewportHeight?: number) => void;
  setMaximized: (maximized: boolean) => void;
  toggleMaximized: () => void;
  setAutoScroll: (autoScroll: boolean) => void;
  toggleAutoScroll: () => void;
  setWordWrap: (wordWrap: boolean) => void;
  toggleWordWrap: () => void;
  setColorizeLogs: (enabled: boolean) => void;
  toggleColorizeLogs: () => void;
  setLogSearchOpen: (sessionId: string, open: boolean) => void;
  setLogSearchQuery: (sessionId: string, query: string) => void;
  navigateLogSearch: (sessionId: string, direction: "next" | "previous") => void;
  setLogSearchResults: (sessionId: string, resultIndex: number, resultCount: number) => void;
  activateTab: (projectPath: string, tabId: string) => void;
  addRunTab: (projectPath: string, tab: BottomRunnerTab) => BottomRunnerTab | null;
  updateTabStatus: (projectPath: string, tabId: string, status: BottomRunnerTabStatus, exitCode?: number | null) => void;
  closeTab: (projectPath: string, tabId: string) => void;
  clearFinishedTabs: (projectPath: string) => void;
  handleProjectChange: (projectPath: string) => void;
  reset: () => void;
}

/** 远端目录与会话独立于本地项目工作区，避免传入本地文件/Git 命令。 */
export interface RemoteWorkspaceState {
  visible: boolean;
  initialized: boolean;
  loading: boolean;
  hosts: RemoteHost[];
  selectedHostId: string | null;
  connections: Record<string, RemoteConnection>;
  inspections: Record<string, RemoteInspection>;
  sessionsByHost: Record<string, RemoteSession[]>;
  selectedSessionByHost: Record<string, string>;
  openTabs: RemoteSessionTab[];
  activeTab: RemoteSessionTab | null;
  hostsCollapsed: boolean;
  sessionsCollapsed: boolean;
  newSessionModalOpen: boolean;
  errors: Record<string, string | null>;
  pendingActions: Record<string, boolean>;
  reconnectAttempts: Record<string, number>;
  editorOpen: boolean;
  hostDraft: RemoteHostDraft;
  cwd: string;
  agentId: RemoteAgentId;
  pendingStop: { hostId: string; session: RemoteSession; action?: "stop" | "forget" } | null;
  pendingServerAction: { hostId: string; action: "stop" | "uninstall" } | null;
  setVisible: (visible: boolean) => void;
  setSelectedHost: (hostId: string) => void;
  setSelectedSession: (hostId: string, sessionId: string) => void;
  openRemoteTab: (hostId: string, sessionId: string) => void;
  closeRemoteTab: (hostId: string, sessionId: string) => void;
  openHostOverview: (hostId?: string) => void;
  toggleHostsCollapsed: () => void;
  toggleSessionsCollapsed: () => void;
  setNewSessionModalOpen: (open: boolean) => void;
  setHostEditor: (host: RemoteHost | null | false) => void;
  setHostDraft: (patch: Partial<RemoteHostDraft>) => void;
  setLaunchDirectory: (cwd: string) => void;
  setLaunchAgent: (agentId: RemoteAgentId) => void;
  setPendingStop: (pendingStop: RemoteWorkspaceState["pendingStop"]) => void;
  setPendingServerAction: (pendingServerAction: RemoteWorkspaceState["pendingServerAction"]) => void;
  setError: (hostId: string, error: string | null) => void;
  setSessionSnapshot: (hostId: string, session: RemoteSession) => void;
}

export type RunnerOutputPhase = "live" | "saving" | "archived" | "loading" | "restore-error";

export interface RunnerOutputEntry {
  phase: RunnerOutputPhase;
  visible: boolean;
  exited: boolean;
  estimatedBytes: number;
  snapshot?: import("@/lib/runnerOutputSnapshot").RunnerOutputSnapshot;
  error: string | null;
}

export interface RunnerOutputState {
  entries: Record<string, RunnerOutputEntry>;
}

export interface TerminalRecoveryEntry {
  phase: "idle" | "loading" | "ready" | "error";
  snapshot: import("@/lib/runnerOutputSnapshot").RunnerOutputSnapshot | null;
  error: string | null;
}

export interface TerminalRecoveryState {
  entries: Record<string, TerminalRecoveryEntry>;
  historySession: Session | null;
  setHistorySession: (session: Session | null) => void;
}

export interface WorkspaceRecoveryState {
  enabled: boolean;
  settingsReady: boolean;
  savingSetting: boolean;
  projectPath: string | null;
  phase: "idle" | "loading" | "ready" | "error";
  error: string | null;
  restoreQueue: string[];
  editorViews: Record<string, import("@/lib/workspaceRecovery").RecoveredEditorView>;
  setEnabled: (enabled: boolean) => Promise<void>;
  setEditorView: (path: string, view: import("@/lib/workspaceRecovery").RecoveredEditorView) => void;
}
