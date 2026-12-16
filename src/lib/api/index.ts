import type { VoicePolishStyle } from "@/lib/voicePolish";
import type { NativeVoiceSettings, VoiceWorkerAction } from "@/lib/voiceWorker";
import { invoke } from "@tauri-apps/api/core";
import type { RunnerOutputSnapshot } from "@/lib/runnerOutputSnapshot";

export function getWorkspaceRestoreEnabled(): Promise<boolean> {
  return invoke("get_workspace_restore_enabled");
}

export function setWorkspaceRestoreEnabled(enabled: boolean): Promise<void> {
  return invoke("set_workspace_restore_enabled", { enabled });
}

export function onWorkspaceRestoreSettingsChanged(handler: (enabled: boolean) => void): Promise<UnlistenFn> {
  return listen<boolean>("workspace-restore-settings-changed", (event) => handler(event.payload));
}

export function readWorkspaceRecovery(projectPath: string): Promise<unknown> {
  return invoke("read_workspace_recovery", { projectPath });
}

export function saveWorkspaceRecovery(projectPath: string, payload: import("@/lib/workspaceRecovery").WorkspaceRecoveryPayload): Promise<void> {
  return invoke("save_workspace_recovery", { projectPath, payload });
}

export function readTerminalRecovery(projectPath: string, sessionId: string): Promise<RunnerOutputSnapshot | null> {
  return invoke("read_terminal_recovery", { projectPath, sessionId });
}

export function saveTerminalRecovery(projectPath: string, sessionId: string, snapshot: RunnerOutputSnapshot): Promise<void> {
  return invoke("save_terminal_recovery", { projectPath, sessionId, snapshot });
}

export { listenPtyEvent } from "./ptyEvents";
import type { PtyGridSize } from "../terminalSizeReconcile";
export { resolveTerminalLink } from "./terminalLinks";
export type { TerminalLinkResolution, TerminalLinkTarget } from "./terminalLinks";
import { getAsrLanguageContext, type AsrLanguage } from "@/lib/asrLanguage";
import type { MimoAuthMode } from "@/lib/mimoAsr";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { getCurrentWindow, type CloseRequestedEvent } from "@tauri-apps/api/window";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { listen } from "@tauri-apps/api/event";
import { openUrl } from "@tauri-apps/plugin-opener";
export {
  checkApplicationUpdate, closeApplicationUpdate, downloadApplicationUpdate, installApplicationUpdate,
  type ApplicationUpdate,
} from "./applicationUpdate";
import { AI_AGENT_ORDER, isAiAgentId } from "@/lib/agents";
import type {
  AiAgentId,
  AgentUsageHistoryScope,
  AgentUsageOverview,
  AgentUsageStorageStatus,
  CodexRateLimits,
  OpenCodeUsage,
  QoderUsage,
  ClaudeRateLimits,
  ClaudeCliInfo,
  AgentCliInfo,
  AntigravityUsage,
  GrokUsage,
  ClaudeEffortInfo,
  ClaudeMdDetail,
  ClaudeMdScope,
  ClaudeThemeInfo,
  ProjectEntrySearchResults,
  FileTreeListing,
  PersistentSettings,
  TerminalQuickCommand,
  QuickCommandScope,
  NetworkProxySettings,
  NetworkProxyTestResult,
  NetworkProxyTestTarget,
  ResolvedNetworkProxy,
  ProjectOpenDisposition,
  ProjectFileContent,
  ProjectImagePayload,
  ProjectLinkTarget,
  ProjectFileStatus,
  TableDocumentPayload,
  DocxPreviewPayload,
  HexChunkPayload,
  ContentSearchRequest,
  ContentSearchSummary,
  ProjectSearchIndexStatus,
  SearchIndexStorageStatus,
  ImagePreviewPayload,
  WindowProjectContext,
  SkillCatalog,
  SkillDetail,
  SkillAgent,
  SkillInfo,
  SkillValidation,
  SkillSaveRequest,
  SkillScope,
  MarketplaceSkill,
  MarketplaceSkillSummary,
  MarketplaceSkillDetail,
  SkillMarketSearch,
  CommandCatalog,
  CommandDetail,
  CommandDraft,
  CommandInfo,
  CommandTestResult,
  HookCatalog,
  HookDetail,
  HookAgent,
  HookScope,
  WorkspaceHookMigrationResult,
  McpServerCatalog,
  McpServerConfig,
  McpServerInfo,
  McpServerTestResult,
  GitBranchInfo,
  GitBranchListItem,
  GitCommitResult,
  GitConflictDetail,
  GitDiffContentResult,
  GitDiffHunkResult,
  GitDiffResult,
  GitFileAtCommitResult,
  GitFileHistoryCommit,
  GitFileStatus,
  GitPullWithStashResult,
  GitRemoteResult,
  GitCloneStartResult,
  GitGraphCommit,
  GitGraphCommitDetail,
  GitRepoInfo,
  ScheduledTask,
  ScheduledTaskInput,
  ScheduledTaskRun,
  ScheduledTaskSchedule,
} from "@/types";

export async function saveRunnerOutput(sessionId: string, snapshot: RunnerOutputSnapshot): Promise<void> {
  await invoke("save_runner_output", { sessionId, snapshot });
}

export async function readRunnerOutput(sessionId: string): Promise<RunnerOutputSnapshot> {
  return await invoke("read_runner_output", { sessionId });
}

export async function removeRunnerOutput(sessionId: string): Promise<void> {
  await invoke("remove_runner_output", { sessionId });
}

export async function loadQuickCommands(projectPath: string | null): Promise<TerminalQuickCommand[]> {
  return await invoke("load_quick_commands", { projectPath });
}

export interface QuickCommandCatalog {
  commands: TerminalQuickCommand[];
  errors: Array<{ projectPath: string; error: string }>;
}

export async function loadQuickCommandCatalog(projectPaths: string[]): Promise<QuickCommandCatalog> {
  return await invoke("load_quick_command_catalog", { projectPaths });
}

export async function saveQuickCommand(command: TerminalQuickCommand, previousScope?: QuickCommandScope): Promise<void> {
  await invoke("save_quick_command", { command, previousScope: previousScope ?? null });
}

export async function removeQuickCommand(id: string, scope: QuickCommandScope): Promise<void> {
  await invoke("remove_quick_command", { id, scope });
}

export async function onQuickCommandsUpdated(handler: () => void): Promise<UnlistenFn> {
  return await listen("quick-commands-updated", handler);
}

export async function loadQuickCommandUsage(projectPath: string): Promise<Record<string, number>> {
  return await invoke("load_quick_command_usage", { projectPath });
}

export async function recordQuickCommandUse(projectPath: string, commandId: string, usedAt: number): Promise<number> {
  return await invoke("record_quick_command_use", { projectPath, commandId, usedAt });
}

export async function loadProjectLaunchers(projectPath: string): Promise<import("@/lib/projectLaunchers").ProjectLauncherFile> {
  return await invoke("load_project_launchers", { projectPath });
}

// JSON 草稿作为 unknown 传入，由后端严格校验字段和版本。
export async function saveProjectLaunchers(projectPath: string, document: unknown): Promise<void> {
  await invoke("save_project_launchers", { projectPath, document });
}

export async function prepareProjectLauncher(
  projectPath: string,
  launcher: import("@/lib/projectLaunchers").ProjectLauncher,
): Promise<import("@/lib/projectLaunchers").LauncherTerminal[]> {
  return await invoke("prepare_project_launcher", { projectPath, launcher });
}

export interface TerminalRuntimeMetadata {
  label: string;
  kind: "agent" | "terminal" | "runner";
}

export async function setRuntimeRunnerContext(projectPath: string, sessionId: string | null): Promise<void> {
  await invoke("set_runtime_runner_context", { projectPath, sessionId });
}

export async function spawnPty(
  sessionId: string,
  path: string,
  resume?: boolean,
  skipPermissions?: boolean,
  startupCommand?: string,
  initialPrompt?: string,
  shellType?: string,
  claudeEffort?: string,
  agentId?: string,
  workingDirectory?: string,
  runtimeMetadata?: TerminalRuntimeMetadata,
): Promise<void> {
  await invoke("spawn_pty", {
    sessionId,
    path,
    resume: resume ?? false,
    skipPermissions: skipPermissions ?? false,
    startupCommand: startupCommand ?? null,
    initialPrompt: initialPrompt ?? null,
    shellType: shellType ?? null,
    claudeEffort: claudeEffort ?? null,
    agentId: agentId ?? null,
    workingDirectory: workingDirectory ?? null,
    runtimeMetadata: runtimeMetadata ?? null,
  });
}

export interface AgentHookStatus {
  agent: string;
  configured: boolean;
  configPath: string;
  detail?: string | null;
  codexActivation?: { disabled: boolean; configurationId: string } | null;
}

export async function ensureAgentStatusHook(agentId: string): Promise<AgentHookStatus> {
  return await invoke("ensure_agent_status_hook", { agentId });
}

export async function checkClaudeReady(): Promise<void> {
  await invoke("check_claude_ready");
}

export async function getClaudeCliInfo(): Promise<ClaudeCliInfo> {
  return await invoke("get_claude_cli_info");
}

const AGENT_CLI_CACHE_KEY = "krosna.agent-cli-inspection.v2";
const AGENT_CLI_INSPECTION_MAX_AGE_MS = 5 * 60 * 60 * 1000;

export async function checkAgentLatestVersion(agentId: AiAgentId): Promise<string> {
  return invoke<string>("check_agent_latest_version", { agentId });
}

let agentCliInspectionCache: AgentCliInfo[] | null = null;
let agentCliInspectionRequest: Promise<AgentCliInfo[]> | null = null;

function isAgentCliInfo(value: unknown): value is AgentCliInfo {
  if (!value || typeof value !== "object") return false;
  const candidate = value as Partial<AgentCliInfo>;
  return (
    isAiAgentId(candidate.id) &&
    typeof candidate.name === "string" &&
    typeof candidate.command === "string" &&
    typeof candidate.installed === "boolean" &&
    typeof candidate.checkedAt === "number"
  );
}

function isCompleteAgentCliInspection(value: unknown): value is AgentCliInfo[] {
  if (!Array.isArray(value) || value.length !== AI_AGENT_ORDER.length) return false;
  if (!value.every(isAgentCliInfo)) return false;

  const detectedIds = new Set(value.map((agent) => agent.id));
  return detectedIds.size === AI_AGENT_ORDER.length &&
    AI_AGENT_ORDER.every((agentId) => detectedIds.has(agentId));
}

function readPersistedAgentCliInspection(): AgentCliInfo[] | null {
  if (typeof localStorage === "undefined") return null;
  try {
    const parsed: unknown = JSON.parse(localStorage.getItem(AGENT_CLI_CACHE_KEY) ?? "null");
    return isCompleteAgentCliInspection(parsed) ? parsed : null;
  } catch {
    return null;
  }
}

/**
 * 立即返回最后一次检测结果，即使缓存已经过期；需要保持可交互的界面可在
 * 后台刷新期间先使用该结果。
 */
export function getCachedAgentClis(): AgentCliInfo[] | null {
  agentCliInspectionCache ??= readPersistedAgentCliInspection();
  return agentCliInspectionCache;
}

function persistAgentCliInspection(agents: AgentCliInfo[]) {
  if (!isCompleteAgentCliInspection(agents)) return;
  agentCliInspectionCache = agents;
  if (typeof localStorage === "undefined") return;
  try {
    localStorage.setItem(AGENT_CLI_CACHE_KEY, JSON.stringify(agents));
  } catch (error) {
    console.warn("Failed to persist agent CLI inspection:", error);
  }
}

function isFreshAgentCliInspection(agents: AgentCliInfo[]): boolean {
  const checkedAt = Math.min(...agents.map((agent) => agent.checkedAt));
  const ageMs = Date.now() - checkedAt;
  return Number.isFinite(checkedAt) && ageMs >= 0 && ageMs < AGENT_CLI_INSPECTION_MAX_AGE_MS;
}

/**
 * Return the last successful inspection across pages and app restarts for up
 * to five hours. An explicit force refresh always starts the CLI processes.
 */
export async function inspectAgentClis(options?: {
  forceRefresh?: boolean;
}): Promise<AgentCliInfo[]> {
  if (!options?.forceRefresh) {
    const cachedAgents = getCachedAgentClis();
    if (cachedAgents && isFreshAgentCliInspection(cachedAgents)) {
      return cachedAgents;
    }
  }

  // Page transitions can mount multiple consumers at once. Share one native
  // inspection so each CLI is never probed more than once per refresh.
  if (agentCliInspectionRequest) {
    if (!options?.forceRefresh) return agentCliInspectionRequest;
    // An upgrade may have completed after the in-flight inspection began.
    // Wait for that result, then inspect again rather than verifying stale output.
    await agentCliInspectionRequest.catch(() => undefined);
    if (agentCliInspectionRequest) return agentCliInspectionRequest;
    return inspectAgentClis(options);
  }

  agentCliInspectionRequest = invoke<AgentCliInfo[]>("inspect_agent_clis")
    .then((agents) => {
      if (!isCompleteAgentCliInspection(agents)) {
        throw new Error("Native and frontend agent registries are out of sync");
      }
      const agentsById = new Map(agents.map((agent) => [agent.id, agent]));
      const orderedAgents = AI_AGENT_ORDER.map((agentId) => agentsById.get(agentId)!);
      persistAgentCliInspection(orderedAgents);
      return orderedAgents;
    })
    .finally(() => {
      agentCliInspectionRequest = null;
    });

  return agentCliInspectionRequest;
}

export async function listScheduledTasks(projectPath?: string | null): Promise<ScheduledTask[]> {
  return await invoke("list_scheduled_tasks", { projectPath: projectPath ?? null });
}

export async function createScheduledTask(task: ScheduledTaskInput): Promise<ScheduledTask> {
  return await invoke("create_scheduled_task", { task });
}

export async function updateScheduledTask(
  taskId: string,
  task: ScheduledTaskInput,
): Promise<ScheduledTask> {
  return await invoke("update_scheduled_task", { taskId, task });
}

export async function setScheduledTaskEnabled(
  taskId: string,
  enabled: boolean,
): Promise<ScheduledTask> {
  return await invoke("set_scheduled_task_enabled", { taskId, enabled });
}

export async function deleteScheduledTask(taskId: string): Promise<void> {
  await invoke("delete_scheduled_task", { taskId });
}

export async function runScheduledTaskNow(taskId: string): Promise<ScheduledTaskRun> {
  return await invoke("run_scheduled_task_now", { taskId });
}

export async function listScheduledTaskRuns(options?: {
  projectPath?: string | null;
  limit?: number;
}): Promise<ScheduledTaskRun[]> {
  return await invoke("list_scheduled_task_runs", {
    projectPath: options?.projectPath ?? null,
    limit: options?.limit ?? null,
  });
}

export async function getScheduledTaskRun(runId: string): Promise<ScheduledTaskRun> {
  return await invoke("get_scheduled_task_run", { runId });
}

export async function getScheduledTaskRunLog(runId: string): Promise<string> {
  return await invoke("get_scheduled_task_run_log", { runId });
}

export async function cancelScheduledTaskRun(runId: string): Promise<void> {
  await invoke("cancel_scheduled_task_run", { runId });
}

export async function previewScheduledTaskRuns(
  schedule: ScheduledTaskSchedule,
  timezone: string,
  count = 3,
): Promise<number[]> {
  return await invoke("preview_scheduled_task_runs", { schedule, timezone, count });
}

export async function getClaudeEffortInfo(
  projectPath?: string | null
): Promise<ClaudeEffortInfo> {
  return await invoke("get_claude_effort_info", { projectPath: projectPath ?? null });
}

const AGENT_USAGE_OVERVIEW_CACHE_TTL_MS = 5 * 60 * 1000;
export const AGENT_USAGE_HISTORY_CHANGED_EVENT = "krosna:agent-usage-history-changed";

let agentUsageOverviewCache:
  | { value: AgentUsageOverview; updatedAt: number }
  | null = null;
let agentUsageOverviewRequest: Promise<AgentUsageOverview> | null = null;

export function getCachedAgentUsageOverview(
  maxAgeMs = AGENT_USAGE_OVERVIEW_CACHE_TTL_MS
): AgentUsageOverview | null {
  if (!agentUsageOverviewCache) {
    return null;
  }

  if (Date.now() - agentUsageOverviewCache.updatedAt > maxAgeMs) {
    return null;
  }

  return agentUsageOverviewCache.value;
}

export function getCachedAgentUsageOverviewUpdatedAt(): number | null {
  return agentUsageOverviewCache?.updatedAt ?? null;
}

export function clearAgentUsageOverviewCache(): void {
  agentUsageOverviewCache = null;
  agentUsageOverviewRequest = null;
}

function notifyAgentUsageHistoryChanged(): void {
  if (typeof window !== "undefined") {
    window.dispatchEvent(new Event(AGENT_USAGE_HISTORY_CHANGED_EVENT));
  }
}

export async function getAgentUsageOverview(options?: {
  forceRefresh?: boolean;
  maxAgeMs?: number;
}): Promise<AgentUsageOverview> {
  const maxAgeMs = options?.maxAgeMs ?? AGENT_USAGE_OVERVIEW_CACHE_TTL_MS;
  const cached = options?.forceRefresh ? null : getCachedAgentUsageOverview(maxAgeMs);
  if (cached) {
    return cached;
  }

  if (!options?.forceRefresh && agentUsageOverviewRequest) {
    return agentUsageOverviewRequest;
  }

  agentUsageOverviewRequest = invoke<AgentUsageOverview>("get_agent_usage_overview")
    .then((value) => {
      agentUsageOverviewCache = {
        value,
        updatedAt: Date.now(),
      };
      return value;
    })
    .finally(() => {
      agentUsageOverviewRequest = null;
    });

  return await agentUsageOverviewRequest;
}

export async function getAgentUsageStorageStatus(): Promise<AgentUsageStorageStatus> {
  return await invoke<AgentUsageStorageStatus>("get_agent_usage_storage_status");
}

export async function clearAgentUsageHistory(
  scope: AgentUsageHistoryScope
): Promise<AgentUsageStorageStatus> {
  const status = await invoke<AgentUsageStorageStatus>("clear_agent_usage_history", { scope });
  clearAgentUsageOverviewCache();
  notifyAgentUsageHistoryChanged();
  return status;
}

export async function rebuildAgentUsageHistory(
  scope: AgentUsageHistoryScope
): Promise<AgentUsageStorageStatus> {
  const status = await invoke<AgentUsageStorageStatus>("rebuild_agent_usage_history", { scope });
  clearAgentUsageOverviewCache();
  notifyAgentUsageHistoryChanged();
  return status;
}

let codexRateLimitsRequest: Promise<CodexRateLimits> | null = null;

export async function isUsageWindowVisible(): Promise<boolean> {
  try {
    const window = getCurrentWindow();
    return await window.isVisible() && !await window.isMinimized();
  } catch (error) {
    console.error("Failed to inspect usage window visibility:", error);
    return false;
  }
}

export async function getCodexRateLimits(options?: {
  forceRefresh?: boolean;
}): Promise<CodexRateLimits> {
  // 后端统一检查账号、缓存与退避；强制刷新也复用在途请求。
  if (codexRateLimitsRequest) return codexRateLimitsRequest;

  codexRateLimitsRequest = invoke<CodexRateLimits>("get_codex_rate_limits", { forceRefresh: options?.forceRefresh ?? false })
    .finally(() => {
      codexRateLimitsRequest = null;
    });

  return await codexRateLimitsRequest;
}

let opencodeUsageRequest: Promise<OpenCodeUsage> | null = null;
export async function getOpenCodeUsage(options?: { forceRefresh?: boolean }): Promise<OpenCodeUsage> {
  if (opencodeUsageRequest) return opencodeUsageRequest;
  opencodeUsageRequest = invoke<OpenCodeUsage>("get_opencode_usage", { forceRefresh: options?.forceRefresh ?? false })
    .finally(() => { opencodeUsageRequest = null; });
  return opencodeUsageRequest;
}

let qoderUsageRequest: Promise<QoderUsage> | null = null;
export async function getQoderUsage(options?: { forceRefresh?: boolean }): Promise<QoderUsage> {
  if (qoderUsageRequest) return qoderUsageRequest;
  qoderUsageRequest = invoke<QoderUsage>("get_qoder_usage", { forceRefresh: options?.forceRefresh ?? false })
    .finally(() => { qoderUsageRequest = null; });
  return qoderUsageRequest;
}

let antigravityUsageRequest: Promise<AntigravityUsage> | null = null;
export async function getAntigravityUsage(options?: { forceRefresh?: boolean }): Promise<AntigravityUsage> {
  if (antigravityUsageRequest) return antigravityUsageRequest;
  antigravityUsageRequest = invoke<AntigravityUsage>("get_antigravity_usage", { forceRefresh: options?.forceRefresh ?? false })
    .finally(() => { antigravityUsageRequest = null; });
  return antigravityUsageRequest;
}

let grokUsageRequest: Promise<GrokUsage> | null = null;
export async function getGrokUsage(options?: { forceRefresh?: boolean }): Promise<GrokUsage> {
  if (grokUsageRequest) return grokUsageRequest;
  grokUsageRequest = invoke<GrokUsage>("get_grok_usage", { forceRefresh: options?.forceRefresh ?? false })
    .finally(() => { grokUsageRequest = null; });
  return grokUsageRequest;
}

const claudeUsageRequests = new Map<string, Promise<ClaudeRateLimits>>();
export async function getClaudeRateLimits(sessionId: string, options?: { forceRefresh?: boolean }): Promise<ClaudeRateLimits> {
  const pending = claudeUsageRequests.get(sessionId);
  if (pending) return pending;
  const request = invoke<ClaudeRateLimits>("get_claude_rate_limits", { sessionId, forceRefresh: options?.forceRefresh ?? false })
    .finally(() => { claudeUsageRequests.delete(sessionId); });
  claudeUsageRequests.set(sessionId, request);
  return request;
}

export async function setClaudeEffortSetting(
  level: ClaudeEffortInfo["effectiveLevel"],
  projectPath?: string | null
): Promise<ClaudeEffortInfo> {
  return await invoke("set_claude_effort_setting", {
    level,
    projectPath: projectPath ?? null,
  });
}

export async function getClaudeTheme(
  projectPath?: string | null
): Promise<ClaudeThemeInfo> {
  return await invoke("get_claude_theme", { projectPath: projectPath ?? null });
}

export async function setClaudeTheme(
  theme: string,
  projectPath?: string | null
): Promise<ClaudeThemeInfo> {
  return await invoke("set_claude_theme", {
    theme,
    projectPath: projectPath ?? null,
  });
}

export async function initializePersistentSettings(
  legacySettings?: PersistentSettings
): Promise<PersistentSettings> {
  return await invoke("initialize_persistent_settings", {
    legacySettings: legacySettings ?? null,
  });
}

export async function getPersistentSettings(): Promise<PersistentSettings> {
  return await invoke("get_persistent_settings");
}

export async function savePersistentSettings(
  settings: PersistentSettings,
  changedFields?: (keyof PersistentSettings)[],
): Promise<number> {
  return await invoke("save_persistent_settings", { settings, changedFields: changedFields ?? null });
}

export async function setExplorerContextMenuEnabled(enabled: boolean): Promise<void> {
  await invoke("set_explorer_context_menu_enabled", { enabled });
}

export async function getSearchIndexStatus(
  projectPath: string
): Promise<ProjectSearchIndexStatus> {
  return await invoke("get_search_index_status", { projectPath });
}

export async function setProjectIndexEnabled(
  projectPath: string,
  enabled: boolean
): Promise<ProjectSearchIndexStatus> {
  return await invoke("set_project_index_enabled", { projectPath, enabled });
}

export async function rebuildProjectIndex(
  projectPath: string
): Promise<ProjectSearchIndexStatus> {
  return await invoke("rebuild_project_index", { projectPath });
}

export async function pauseProjectIndex(projectPath: string): Promise<ProjectSearchIndexStatus> {
  return await invoke("pause_project_index", { projectPath });
}

export async function resumeProjectIndex(projectPath: string): Promise<ProjectSearchIndexStatus> {
  return await invoke("resume_project_index", { projectPath });
}

export async function deleteProjectIndex(
  projectPath: string
): Promise<ProjectSearchIndexStatus> {
  return await invoke("delete_project_index", { projectPath });
}

export async function getSearchIndexStorageStatus(): Promise<SearchIndexStorageStatus> {
  return await invoke("get_search_index_storage_status");
}

export async function setSearchIndexStorage(
  cacheRoot: string | null,
  quotaBytes: number
): Promise<SearchIndexStorageStatus> {
  return await invoke("set_search_index_storage", { cacheRoot, quotaBytes });
}

export async function clearSearchIndexCache(): Promise<SearchIndexStorageStatus> {
  return await invoke("clear_search_index_cache");
}

export async function getClaudeMdDetail(
  scope: ClaudeMdScope,
  projectPath?: string | null
): Promise<ClaudeMdDetail> {
  return await invoke("get_claude_md_detail", {
    scope,
    projectPath: projectPath ?? null,
  });
}

export async function saveClaudeMd(
  scope: ClaudeMdScope,
  content: string,
  projectPath?: string | null
): Promise<ClaudeMdDetail> {
  return await invoke("save_claude_md", {
    scope,
    content,
    projectPath: projectPath ?? null,
  });
}

export async function ptyInput(sessionId: string, data: string, interactive = false): Promise<void> {
  await invoke("pty_input", { sessionId, data, interactive });
}

export async function inferAgentUserResponse(
  sessionId: string,
  baselineRevision: number,
  expectedEventType: "permission_request" | "waiting_input",
): Promise<number | null> {
  return await invoke("infer_agent_user_response", {
    sessionId,
    baselineRevision,
    expectedEventType,
  });
}

export async function inferAgentInterrupt(
  sessionId: string,
  baselineRevision: number | null,
): Promise<{ revision: number; createdAt: number } | null> {
  return await invoke("infer_agent_interrupt", { sessionId, baselineRevision });
}

export async function generateSessionTitle(
  prompt: string,
  path: string,
  sessionKind: "agent" | "terminal" = "agent"
): Promise<string> {
  return await invoke("generate_session_title", { prompt, path, sessionKind });
}

export async function readCodexSessionTitles(sessionIds: string[]): Promise<Record<string, string>> {
  return await invoke("read_codex_session_titles", { sessionIds });
}

export async function ptyResize(
  sessionId: string,
  rows: number,
  cols: number,
  expectedInstanceId?: number,
): Promise<void> {
  await invoke("pty_resize", { sessionId, rows, cols, expectedInstanceId: expectedInstanceId ?? null });
}

export async function ptyGetSize(sessionId: string): Promise<PtyGridSize | null> {
  return invoke("pty_get_size", { sessionId });
}

export async function closePty(sessionId: string): Promise<void> {
  await invoke("close_pty", { sessionId });
}

export async function cleanupStaleSessions(): Promise<void> {
  await invoke("cleanup_stale_sessions");
}

export async function cleanupSessionProcess(sessionId: string): Promise<void> {
  await invoke("cleanup_session_process", { sessionId });
}

export async function isSessionActive(sessionId: string): Promise<boolean> {
  return await invoke("is_session_active", { sessionId });
}

export async function openInFileManager(path: string): Promise<void> {
  await invoke("open_in_explorer", { path });
}

function isWindowsNativePath(value: string): boolean {
  return /^[a-zA-Z]:[\\/]/.test(value) || value.startsWith("\\\\");
}

function isProbablyUrl(value: string): boolean {
  if (isWindowsNativePath(value)) {
    return false;
  }

  try {
    const url = new URL(value);
    return url.protocol.length > 1;
  } catch {
    return false;
  }
}

export async function openInAssociatedApplication(path: string): Promise<void> {
  const target = path.trim();
  if (!target) {
    throw new Error("目标路径不能为空");
  }

  if (isProbablyUrl(target)) {
    await openUrl(target);
    return;
  }

  await invoke("open_in_associated_application", { path: target });
}

export async function readProjectImage(
  projectPath: string,
  path: string
): Promise<ProjectImagePayload> {
  return await invoke("read_project_image", { projectPath, path });
}

export async function readProjectPdf(projectPath: string, path: string): Promise<Uint8Array> {
  const response = await invoke<ArrayBuffer>("read_project_pdf", { projectPath, path });
  return new Uint8Array(response);
}

export async function resolveNetworkProxySettings(
  settings: NetworkProxySettings,
): Promise<ResolvedNetworkProxy> {
  return await invoke("resolve_network_proxy_settings", { settings });
}

export async function testNetworkProxy(
  target: NetworkProxyTestTarget,
  settings: NetworkProxySettings,
): Promise<NetworkProxyTestResult> {
  return await invoke("test_network_proxy", {
    target,
    settings,
  });
}

export async function readProjectOfficePreview(
  projectPath: string,
  path: string
): Promise<Uint8Array> {
  const response = await invoke<ArrayBuffer>("read_project_office_preview", { projectPath, path });
  return new Uint8Array(response);
}

export async function parseProjectTable(
  projectPath: string,
  path: string
): Promise<TableDocumentPayload> {
  return await invoke("parse_project_table", { projectPath, path });
}

export async function parseProjectDocx(
  projectPath: string,
  path: string
): Promise<DocxPreviewPayload> {
  return await invoke("parse_project_docx", { projectPath, path });
}

export async function readProjectHexChunk(
  projectPath: string,
  path: string,
  offset: number,
  length?: number
): Promise<HexChunkPayload> {
  return await invoke("read_project_hex_chunk", {
    projectPath,
    path,
    offset,
    length: length ?? null,
  });
}

export async function listProjectDirectory(
  projectPath: string,
  directoryPath?: string | null
): Promise<FileTreeListing> {
  return await invoke("list_project_directory", {
    projectPath,
    directoryPath: directoryPath ?? null,
  });
}

export async function resolveProjectLink(
  projectPath: string,
  path: string
): Promise<ProjectLinkTarget> {
  return await invoke("resolve_project_link", { projectPath, path });
}

export function validateProjectRecentFiles(projectPath: string, paths: string[]): Promise<string[]> {
  return invoke("validate_project_recent_files", { projectPath, paths });
}

export async function searchProjectEntries(
  projectPath: string,
  query: string,
  filesOnly: boolean
): Promise<ProjectEntrySearchResults> {
  return await invoke("search_project_entries", { projectPath, query, filesOnly });
}

export async function renameProjectEntry(
  projectPath: string,
  path: string,
  newName: string
): Promise<string> {
  return await invoke("rename_project_entry", {
    projectPath,
    path,
    newName,
  });
}

export async function deleteProjectEntry(projectPath: string, path: string): Promise<void> {
  await invoke("delete_project_entry", {
    projectPath,
    path,
  });
}

export async function createProjectFile(
  projectPath: string,
  parentPath: string,
  name: string
): Promise<string> {
  return await invoke("create_project_file", {
    projectPath,
    parentPath,
    name,
  });
}

export async function createProjectDirectory(
  projectPath: string,
  parentPath: string,
  name: string
): Promise<string> {
  return await invoke("create_project_directory", {
    projectPath,
    parentPath,
    name,
  });
}

export async function readProjectFile(
  projectPath: string,
  path: string
): Promise<ProjectFileContent> {
  return await invoke("read_project_file", {
    projectPath,
    path,
  });
}

export async function selectPixelPetJsonFile(): Promise<string | null> {
  const path = await openDialog({ multiple: false, filters: [{ name: "JSON", extensions: ["json"] }] });
  return typeof path === "string" ? path : null;
}

export function selectPixelPetExportPath(defaultPath: string): Promise<string | null> {
  return saveDialog({ defaultPath, filters: [{ name: "JSON", extensions: ["json"] }] });
}

export async function writeProjectFile(
  projectPath: string,
  path: string,
  content: string,
  encoding?: string,
  expected?: Pick<ProjectFileContent, "content" | "encoding">
): Promise<void> {
  await invoke("write_project_file", {
    projectPath,
    path,
    content,
    encoding,
    expected,
  });
}

export async function inspectProjectFile(
  projectPath: string,
  path: string
): Promise<ProjectFileStatus> {
  return await invoke("inspect_project_file", {
    projectPath,
    path,
  });
}

export async function copyExternalEntry(
  projectPath: string,
  sourcePaths: string[],
  destinationDirectory: string,
  newName?: string | null
): Promise<string[]> {
  return await invoke("copy_external_entry", {
    projectPath,
    sourcePaths,
    destinationDirectory,
    newName: newName ?? null,
  });
}

export async function readClipboardFilePaths(): Promise<string[]> {
  return await invoke("read_clipboard_file_paths");
}

export async function searchProjectText(
  request: ContentSearchRequest
): Promise<ContentSearchSummary> {
  return await invoke("search_project_text", { request });
}

export async function cancelContentSearch(searchId: string): Promise<void> {
  await invoke("cancel_content_search", { searchId });
}

export async function copyProjectEntries(
  projectPath: string,
  sourcePaths: string[],
  destinationDirectory: string
): Promise<string[]> {
  return await invoke("copy_project_entries", {
    projectPath,
    sourcePaths,
    destinationDirectory,
  });
}

export async function moveProjectEntries(
  projectPath: string,
  sourcePaths: string[],
  destinationDirectory: string
): Promise<string[]> {
  return await invoke("move_project_entries", {
    projectPath,
    sourcePaths,
    destinationDirectory,
  });
}

export async function startExternalFileDrag(paths: string[]): Promise<boolean> {
  return await invoke("start_external_file_drag", { paths });
}

// Skills API
export async function searchSkillMarketplace(query: string, page = 0): Promise<SkillMarketSearch> {
  return await invoke("search_skill_marketplace", { query, page });
}

export async function getMarketplaceSkillSummaries(skills: MarketplaceSkill[]): Promise<MarketplaceSkillSummary[]> {
  return await invoke("get_marketplace_skill_summaries", { skills });
}

export async function getMarketplaceSkillDetail(skill: MarketplaceSkill, refresh = false): Promise<MarketplaceSkillDetail> {
  return await invoke("get_marketplace_skill_detail", { skill, refresh });
}

export async function listSkills(projectPath?: string | null): Promise<SkillCatalog> {
  return await invoke("list_skills", { projectPath: projectPath ?? null });
}

export async function getSkillDetail(
  agent: SkillAgent,
  scope: SkillScope,
  folderName: string,
  enabled: boolean,
  projectPath?: string | null
): Promise<SkillDetail> {
  return await invoke("get_skill_detail", {
    agent,
    scope,
    folderName,
    enabled,
    projectPath: projectPath ?? null,
  });
}

export async function setSkillEnabled(
  agent: SkillAgent,
  scope: SkillScope,
  folderName: string,
  enabled: boolean,
  nextEnabled: boolean,
  projectPath?: string | null
): Promise<SkillInfo> {
  return await invoke("set_skill_enabled", {
    agent,
    scope,
    folderName,
    enabled,
    nextEnabled,
    projectPath: projectPath ?? null,
  });
}

export async function createSkill(
  agent: SkillAgent,
  scope: SkillScope,
  name: string,
  description?: string,
  projectPath?: string | null
): Promise<SkillInfo> {
  return await invoke("create_skill", {
    agent,
    scope,
    name,
    description: description ?? null,
    projectPath: projectPath ?? null,
  });
}

export async function ensureSkillDirectory(
  agent: SkillAgent,
  scope: SkillScope,
  enabled: boolean,
  projectPath?: string | null
): Promise<string> {
  return await invoke("ensure_skill_directory", {
    agent,
    scope,
    enabled,
    projectPath: projectPath ?? null,
  });
}

export interface SkillInstallRequest {
  agents: SkillAgent[];
  scope: SkillScope;
  name: string;
  description: string;
  sourceDirectory: string | null;
  projectPath: string | null;
}

export async function installSkill(request: SkillInstallRequest): Promise<SkillInfo[]> {
  return await invoke("install_skill", { request });
}

export async function selectSkillImportDirectory(): Promise<string | null> {
  return await openDialog({ directory: true, multiple: false });
}

export async function validateSkillContent(content: string, folderName: string): Promise<SkillValidation> {
  return await invoke("validate_skill_content", { content, folderName });
}

export async function saveSkillContent(request: SkillSaveRequest): Promise<SkillDetail> {
  return await invoke("save_skill_content", { request });
}

// Commands API
export async function listCommands(projectPath?: string | null): Promise<CommandCatalog> {
  return await invoke("list_commands", { projectPath: projectPath ?? null });
}

export async function getCommandDetail(
  id: string,
  projectPath?: string | null
): Promise<CommandDetail> {
  return await invoke("get_command_detail", {
    id,
    projectPath: projectPath ?? null,
  });
}

export async function createCommand(
  draft: CommandDraft,
  projectPath?: string | null
): Promise<CommandInfo> {
  return await invoke("create_command", {
    draft,
    projectPath: projectPath ?? null,
  });
}

export async function updateCommand(
  id: string,
  draft: CommandDraft,
  projectPath?: string | null
): Promise<CommandInfo> {
  return await invoke("update_command", {
    id,
    draft,
    projectPath: projectPath ?? null,
  });
}

export async function deleteCommand(
  id: string,
  projectPath?: string | null
): Promise<void> {
  await invoke("delete_command", {
    id,
    projectPath: projectPath ?? null,
  });
}

export async function ensureCommandStore(
  projectPath?: string | null
): Promise<string> {
  return await invoke("ensure_command_store", {
    projectPath: projectPath ?? null,
  });
}

export async function runCommandTest(
  id: string,
  projectPath?: string | null
): Promise<CommandTestResult> {
  return await invoke("run_command_test", {
    id,
    projectPath: projectPath ?? null,
  });
}

// Claude Config API
export interface HookStatus {
  configured: boolean;
  config_path: string;
  hook_command: string | null;
}

export async function checkClaudeHookStatus(): Promise<HookStatus> {
  return await invoke("check_claude_hook_status");
}

export async function configureClaudeHook(): Promise<HookStatus> {
  return await invoke("configure_claude_hook");
}

export async function listClaudeHooks(projectPath?: string | null): Promise<HookCatalog> {
  return await invoke("list_claude_hooks", { projectPath: projectPath ?? null });
}

export async function listAgentHooks(
  agent: HookAgent,
  projectPath?: string | null
): Promise<HookCatalog> {
  return await invoke("list_agent_hooks", { agent, projectPath: projectPath ?? null });
}

export async function getClaudeHookDetail(
  scope: HookScope,
  id: string,
  projectPath?: string | null
): Promise<HookDetail> {
  return await invoke("get_claude_hook_detail", {
    scope,
    id,
    projectPath: projectPath ?? null,
  });
}

export async function getAgentHookDetail(
  agent: HookAgent,
  scope: HookScope,
  id: string,
  projectPath?: string | null
): Promise<HookDetail> {
  return await invoke("get_agent_hook_detail", {
    agent,
    scope,
    id,
    projectPath: projectPath ?? null,
  });
}

export async function deleteClaudeHook(
  scope: HookScope,
  id: string,
  projectPath?: string | null
): Promise<void> {
  return await invoke("delete_claude_hook", {
    scope,
    id,
    projectPath: projectPath ?? null,
  });
}

export async function repairClaudeHooks(
  scope: HookScope,
  projectPath?: string | null
): Promise<HookCatalog> {
  return await invoke("repair_claude_hooks", {
    scope,
    projectPath: projectPath ?? null,
  });
}

export async function repairAgentHooks(
  agent: HookAgent,
  scope: HookScope,
  projectPath?: string | null
): Promise<HookCatalog> {
  return await invoke("repair_agent_hooks", {
    agent,
    scope,
    projectPath: projectPath ?? null,
  });
}

export async function migrateWorkspaceClaudeHooks(
  projectPath: string
): Promise<WorkspaceHookMigrationResult> {
  return await invoke("migrate_workspace_claude_hooks", { projectPath });
}

export interface HookIngestConfig {
  port: number;
  token: string;
}

export async function getHookIngestConfig(): Promise<HookIngestConfig> {
  return await invoke("get_hook_ingest_config");
}

export async function openProjectWindow(
  path: string,
  disposition: ProjectOpenDisposition = "auto"
): Promise<WindowProjectContext> {
  return await invoke("open_project_window", { path, disposition });
}

export async function focusExistingProjectWindow(path: string): Promise<boolean> {
  return await invoke("focus_existing_project_window", { path });
}

export async function getExistingProjectPaths(paths: string[]): Promise<string[]> {
  return await invoke("get_existing_project_paths", { paths });
}

export async function getWindowProjectContext(): Promise<WindowProjectContext> {
  return await invoke("get_window_project_context");
}

export async function listOpenProjectWindows(): Promise<WindowProjectContext[]> {
  return invoke<WindowProjectContext[]>("list_open_project_windows");
}

export async function releaseWindowProjectContext(): Promise<void> {
  await invoke("release_window_project_context");
}

export async function closeProjectSessions(projectPath: string): Promise<void> {
  await invoke("close_project_sessions", { projectPath });
}

export async function focusProjectWindow(
  projectPath: string,
  sessionId: string
): Promise<boolean> {
  return await invoke("focus_project_window", { projectPath, sessionId });
}

export async function onCurrentWindowCloseRequested(
  handler: (event: CloseRequestedEvent) => void
): Promise<UnlistenFn> {
  return getCurrentWindow().onCloseRequested(handler);
}

export async function openExternalUrl(url: string): Promise<void> {
  await openUrl(url);
}

export function configureNativeVoice(settings: NativeVoiceSettings): Promise<void> {
  return invoke("configure_native_voice", { settings });
}

export function controlNativeVoice(action: VoiceWorkerAction | "sync"): Promise<void> {
  return invoke("control_native_voice", { action });
}

export async function ensureVoiceOverlayWindow(): Promise<void> {
  await invoke("ensure_voice_overlay_window");
}

export async function hideVoiceOverlayWindow(): Promise<void> {
  await invoke("hide_voice_overlay_window");
}

export async function sendSessionNotification(
  title: string,
  body: string,
  sessionId: string,
  projectPath: string
): Promise<void> {
  await invoke("send_session_notification", { title, body, sessionId, projectPath });
}
export interface RemoteNotificationCredentialStatus {
  configured: boolean;
  endpointHint: string | null;
  signingSecretConfigured: boolean;
  secureStorageAvailable: boolean;
}

export interface RemoteNotificationField {
  label: string;
  value: string;
}

export interface RemoteNotificationPayload {
  eventType: "completed" | "error" | "waiting" | "permission" | "test";
  title: string;
  fields: RemoteNotificationField[];
}

export interface RemoteNotificationSendResult {
  deliveredAt: number;
}

export async function getRemoteNotificationConfig(
  provider: string,
): Promise<RemoteNotificationCredentialStatus> {
  return await invoke("get_remote_notification_config", { provider });
}

export async function saveRemoteNotificationCredentials(
  provider: string,
  webhookUrl: string,
  signingSecret?: string | null
): Promise<RemoteNotificationCredentialStatus> {
  return await invoke("save_remote_notification_credentials", {
    provider,
    webhookUrl,
    signingSecret,
  });
}

export async function clearRemoteNotificationCredentials(
  provider: string,
): Promise<RemoteNotificationCredentialStatus> {
  return await invoke("clear_remote_notification_credentials", { provider });
}

export async function sendRemoteNotification(
  provider: string,
  payload: RemoteNotificationPayload,
): Promise<RemoteNotificationSendResult> {
  return await invoke("send_remote_notification", { provider, payload });
}

export async function sendTextToFocusedWindow(text: string): Promise<void> {
  await invoke("send_text_to_focused_window", { text });
}

export async function configureVoiceGlobalShortcut(
  accelerator: string | null,
  enabled: boolean
): Promise<boolean> {
  return await invoke("configure_voice_global_shortcut", { accelerator, enabled });
}

export async function isVoiceGlobalShortcutRegistered(): Promise<boolean> {
  return await invoke("is_voice_global_shortcut_registered");
}

export async function transcribeAudio(options: {
  audioBase64: string;
  mimeType: string;
  model: string;
  apiKey: string;
  authMode: MimoAuthMode;
}): Promise<string> {
  return invoke<string>("transcribe_audio", options);
}

export async function transcribeOpenAiAudio(options: {
  audioBase64: string;
  mimeType: string;
  model: string;
  apiKey: string;
  baseUrl?: string;
  prompt?: string | null;
}): Promise<string> {
  return invoke<string>("transcribe_openai_audio", {
    audioBase64: options.audioBase64,
    mimeType: options.mimeType,
    model: options.model,
    apiKey: options.apiKey,
    baseUrl: options.baseUrl?.trim() ? options.baseUrl.trim() : null,
    prompt: options.prompt?.trim() ? options.prompt.trim() : null,
  });
}

export async function startLiveAsr(
  sessionId: string,
  apiKey: string,
  model: string,
  region: string,
  language: AsrLanguage = "auto",
): Promise<void> {
  await invoke("start_live_asr", {
    sessionId, apiKey, model, region,
    languageContext: getAsrLanguageContext(language) ?? null,
  });
}

export async function sendLiveAsrAudio(sessionId: string, audio: Uint8Array): Promise<void> {
  await invoke("send_live_asr_audio", { sessionId, audio: Array.from(audio) });
}

export async function finishLiveAsr(sessionId: string): Promise<void> {
  await invoke("finish_live_asr", { sessionId });
}

export async function cancelLiveAsr(sessionId: string): Promise<void> {
  await invoke("cancel_live_asr", { sessionId });
}

export async function polishVoiceText(
  text: string,
  polishModel: string,
  apiKey: string,
  style: VoicePolishStyle,
  instructions = "",
): Promise<string> {
  return invoke<string>("polish_deepseek_voice_text", { text, polishModel, apiKey, style, instructions });
}

// Git API

export async function gitRepoInfo(projectPath: string): Promise<GitRepoInfo> {
  return await invoke("git_repo_info", { projectPath });
}

export async function gitStatus(projectPath: string): Promise<GitFileStatus[]> {
  return await invoke("git_status", { projectPath });
}

/** Returns true when the file is already indexed and no ignore rule was written. */
export async function gitAddToGitignore(projectPath: string, filePath: string): Promise<boolean> {
  return await invoke("git_add_to_gitignore", { projectPath, filePath });
}

export async function gitInitRepository(projectPath: string): Promise<void> {
  await invoke("git_init_repository", { projectPath });
}

export async function gitBranchInfo(projectPath: string): Promise<GitBranchInfo> {
  return await invoke("git_branch_info", { projectPath });
}

export async function gitDiff(projectPath: string, filePath: string): Promise<GitDiffResult> {
  return await invoke("git_diff", { projectPath, filePath });
}

async function rethrowPreviewError(error: unknown): Promise<never> {
  // 仅错误路径需要翻译，避免所有 IPC 使用方都提前加载国际化资源。
  const { getFilePreviewErrorMessage } = await import("../filePreviewError");
  throw getFilePreviewErrorMessage(error);
}

export async function gitDiffContent(
  projectPath: string,
  filePath: string,
  staged: boolean,
  oldFilePath?: string | null
): Promise<GitDiffContentResult> {
  return await invoke<GitDiffContentResult>("git_diff_content", { projectPath, filePath, oldFilePath, staged })
    .catch(rethrowPreviewError);
}

export async function gitCommit(
  projectPath: string,
  message: string,
  files: string[]
): Promise<GitCommitResult> {
  return await invoke("git_commit", { projectPath, message, files });
}

export async function gitGenerateCommitMessage(
  projectPath: string,
  agentId: AiAgentId,
  profileInstructions: string,
  options?: {
    model?: string | null;
    reasoningEffort?: string | null;
  },
): Promise<string> {
  return await invoke("git_generate_commit_message", {
    projectPath,
    agentId,
    profileInstructions,
    model: options?.model ?? null,
    reasoningEffort: options?.reasoningEffort ?? null,
  });
}

export async function gitInspectCommitGeneratorOptions(
  agentId: AiAgentId,
  projectPath?: string | null,
): Promise<import("@/types").GitCommitGeneratorCapabilities> {
  return await invoke("git_inspect_commit_generator_options", {
    agentId,
    projectPath: projectPath ?? null,
  });
}

export async function detectProjectIcon(projectPath: string): Promise<string | null> {
  return await invoke("detect_project_icon", { projectPath });
}

export async function loadProjectIconPreferences(legacyProjects: { path: string; color: number }[]): Promise<Record<string, import("@/store/types").ProjectIconPreference>> {
  return await invoke("load_project_icon_preferences", { legacyProjects });
}

export async function ensureProjectIconPreference(projectPath: string): Promise<import("@/store/types").ProjectIconPreference> {
  return await invoke("ensure_project_icon_preference", { projectPath });
}

export async function saveProjectIconPreference(projectPath: string, preference: import("@/store/types").ProjectIconPreference): Promise<import("@/store/types").ProjectIconPreference> {
  return await invoke("save_project_icon_preference", { projectPath, preference });
}

export async function chooseProjectIconImage(): Promise<string | null> {
  const path = await openDialog({ multiple: false, filters: [{ name: "PNG / WebP / JPEG / ICO", extensions: ["png", "webp", "jpg", "jpeg", "ico"] }] });
  if (typeof path !== "string") return null;
  const src = await invoke<string>("import_project_icon", { path });
  const preview = new Image();
  preview.src = src;
  await preview.decode();
  return src;
}

export async function onProjectIconPreferenceUpdated(handler: (path: string, preference: import("@/store/types").ProjectIconPreference) => void): Promise<UnlistenFn> {
  return await listen<{ path: string; preference: import("@/store/types").ProjectIconPreference }>("project-icon-preference-updated", ({ payload }) => handler(payload.path, payload.preference));
}

export async function readImagePreview(path: string): Promise<ImagePreviewPayload> {
  return await invoke("read_image_preview", { path });
}

export interface BackgroundSettings {
  runInBackground: boolean;
  askBeforeClose: boolean;
}

export async function getBackgroundSettings(): Promise<BackgroundSettings> {
  return invoke("get_background_settings");
}

export async function setBackgroundSettings(settings: BackgroundSettings): Promise<void> {
  await invoke("set_background_settings", { settings });
}

export async function completeWorkspaceClose(background: boolean): Promise<void> {
  await invoke("complete_workspace_close", { background });
}

export async function exitBackgroundApplication(): Promise<void> {
  await invoke("exit_background_application");
}

export async function acknowledgeWorkspaceExit(nonce: string, ready: boolean): Promise<void> {
  await invoke("acknowledge_workspace_exit", { nonce, ready });
}

export async function onWorkspaceExitPreparationRequested(handler: (nonce: string) => void): Promise<UnlistenFn> {
  return getCurrentWindow().listen<string>("krosna:workspace-exit-prepare", (event) => handler(event.payload));
}

export async function onWorkspaceExitPreparationCancelled(handler: (nonce: string) => void): Promise<UnlistenFn> {
  return listen<string>("krosna:workspace-exit-cancelled", (event) => handler(event.payload));
}

export async function onWorkspaceCloseRequested(handler: (exit: boolean) => void): Promise<UnlistenFn> {
  return getCurrentWindow().listen<boolean>("krosna:workspace-close-requested", (event) => handler(event.payload));
}

export async function onBackgroundSettingsChanged(handler: (settings: BackgroundSettings) => void): Promise<UnlistenFn> {
  return listen<BackgroundSettings>("krosna:background-settings-changed", (event) => handler(event.payload));
}

export interface ClipboardCacheStatus {
  cachePath: string;
  totalBytes: number;
  protectedBytes: number;
  reclaimableBytes: number;
  legacyBytes: number;
  imageCount: number;
  limitBytes: number;
  retentionDays: number;
  pendingHours: number;
}

export async function saveTerminalClipboardImage(sessionId: string, dataBase64: string, mimeType: string): Promise<{ path: string; referenceId: string }> {
  return await invoke("save_terminal_clipboard_image", { sessionId, dataBase64, mimeType });
}

export async function retainClipboardImage(sessionId: string, referenceId: string): Promise<void> {
  return await invoke("retain_clipboard_image", { sessionId, referenceId });
}

export async function syncClipboardSessions(present: string[], removed: string[]): Promise<void> {
  return await invoke("sync_clipboard_sessions", { present, removed });
}

export async function getClipboardCacheStatus(): Promise<ClipboardCacheStatus> {
  return await invoke("get_clipboard_cache_status");
}

export async function cleanupClipboardCache(): Promise<ClipboardCacheStatus> {
  return await invoke("cleanup_clipboard_cache");
}

export async function gitCloneRepository(options: {
  remoteUrl: string;
  parentDirectory: string;
  directoryName: string;
  branch?: string;
  shallow?: boolean;
}): Promise<GitCloneStartResult> {
  return await invoke("git_clone_repository", {
    remoteUrl: options.remoteUrl,
    parentDirectory: options.parentDirectory,
    directoryName: options.directoryName,
    branch: options.branch?.trim() || null,
    shallow: options.shallow ?? false,
  });
}

export async function gitCancelCloneTask(taskId: string): Promise<void> {
  await invoke("git_cancel_clone_task", { taskId });
}

export async function gitDiscardChanges(
  projectPath: string,
  files: string[]
): Promise<void> {
  await invoke("git_discard_changes", { projectPath, files });
}

export async function gitStageFiles(
  projectPath: string,
  files: string[]
): Promise<void> {
  await invoke("git_stage_files", { projectPath, files });
}

export async function gitUnstageFiles(
  projectPath: string,
  files: string[]
): Promise<void> {
  await invoke("git_unstage_files", { projectPath, files });
}

export async function gitCommitAmend(
  projectPath: string,
  message: string,
  files: string[]
): Promise<GitCommitResult> {
  return await invoke("git_commit_amend", { projectPath, message, files });
}

export async function gitPush(projectPath: string): Promise<GitRemoteResult> {
  return await invoke("git_push", { projectPath });
}

export async function gitAddRemoteAndPush(options: {
  projectPath: string;
  remoteName: string;
  remoteUrl: string;
  branchName: string;
}): Promise<GitRemoteResult> {
  return await invoke("git_add_remote_and_push", options);
}

export async function gitFetch(projectPath: string): Promise<GitRemoteResult> {
  return await invoke("git_fetch", { projectPath });
}

export async function gitRemoteState(projectPath: string): Promise<import("@/lib/gitRemoteAction").GitRemoteState> {
  return invoke("git_remote_state", { projectPath });
}

export interface GitWorkflowResult {
  commitOid: string | null;
  success: boolean;
  failedStage: string | null;
  message: string;
}

export async function gitRunWorkflow(options: {
  projectPath: string;
  expectedBranch: string;
  action: "push" | "pull" | "sync" | "commit-and-push" | "commit-and-sync";
  message?: string;
  files: string[];
}): Promise<GitWorkflowResult> {
  return invoke("git_run_workflow", options);
}

export async function gitSetUpstream(projectPath: string, branchName: string, upstream: string): Promise<void> {
  return invoke("git_set_upstream", { projectPath, branchName, upstream });
}

export async function gitSaveRemote(projectPath: string, remoteName: string, remoteUrl: string, update: boolean): Promise<void> {
  return invoke("git_save_remote", { projectPath, remoteName, remoteUrl, update });
}

export async function gitPublishBranch(projectPath: string, remoteName: string, branchName: string): Promise<GitRemoteResult> {
  return invoke("git_publish_branch", { projectPath, remoteName, branchName });
}

export async function gitPull(projectPath: string): Promise<GitRemoteResult> {
  return await invoke("git_pull", { projectPath });
}

export async function gitPullWithStash(
  projectPath: string
): Promise<GitPullWithStashResult> {
  return await invoke("git_pull_with_stash", { projectPath });
}

export async function gitPullRebase(
  projectPath: string
): Promise<GitRemoteResult> {
  return await invoke("git_pull_rebase", { projectPath });
}

export async function gitGraphHistory(
  projectPath: string,
  limit?: number,
  cursor?: string,
  filePath?: string | null,
): Promise<GitGraphCommit[]> {
  return await invoke("git_graph_history", {
    projectPath,
    limit: limit ?? null,
    cursor: cursor ?? null,
    filePath: filePath ?? null,
  });
}

export async function gitGraphCommit(projectPath: string, oid: string): Promise<GitGraphCommit> {
  return invoke("git_graph_commit", { projectPath, oid });
}

// Commits are immutable. Share pending requests as well as completed results
// when the inspector remounts. Evict failures so retry works immediately.
function commitCache<T>(
  limit: number,
  load: (project: string, oid: string) => Promise<T>,
  retain: (value: T) => boolean = () => true,
) {
  const entries = new Map<string, Promise<T>>();
  return (project: string, oid: string) => {
    const key = JSON.stringify([project, oid]);
    const hit = entries.get(key);
    if (hit) {
      entries.delete(key);
      entries.set(key, hit);
      return hit;
    }
    const pending = load(project, oid);
    entries.set(key, pending);
    if (entries.size > limit) entries.delete(entries.keys().next().value!);
    const drop = () => { if (entries.get(key) === pending) entries.delete(key); };
    void pending.then(value => { if (!retain(value)) drop(); }, drop);
    return pending;
  };
}

export const gitGraphCommitFiles = commitCache<Pick<GitGraphCommitDetail, "body" | "files">>(
  6,
  (projectPath, oid) => invoke("git_graph_commit_files", { projectPath, oid }),
  result => result.files.length <= 25_000,
);

export const gitGraphCommitStats = commitCache<[number, number]>(
  64,
  (projectPath, oid) => invoke("git_graph_commit_stats", { projectPath, oid }),
);

export async function gitGraphCommitDetail(
  projectPath: string,
  oid: string
): Promise<GitGraphCommitDetail> {
  return await invoke("git_graph_commit_detail", {
    projectPath,
    oid,
  });
}

export async function gitGraphFileDiff(
  projectPath: string,
  oid: string,
  filePath: string,
  oldFilePath?: string | null,
): Promise<GitDiffContentResult> {
  return await invoke<GitDiffContentResult>("git_graph_file_diff", {
    projectPath,
    oid,
    filePath,
    oldFilePath: oldFilePath ?? null,
  }).catch(rethrowPreviewError);
}

export async function gitFileHistory(
  projectPath: string,
  filePath: string,
  options?: {
    branch?: string | null;
    follow?: boolean;
    limit?: number;
    cursor?: string | null;
  },
): Promise<GitFileHistoryCommit[]> {
  return await invoke<GitFileHistoryCommit[]>("git_file_history", {
    projectPath,
    filePath,
    branch: options?.branch ?? null,
    follow: options?.follow ?? true,
    limit: options?.limit ?? null,
    cursor: options?.cursor ?? null,
  });
}

export async function gitCompareFileCommits(
  projectPath: string,
  baseOid: string,
  targetOid: string,
  baseFilePath: string,
  targetFilePath: string,
): Promise<GitDiffContentResult> {
  return await invoke<GitDiffContentResult>("git_compare_file_commits", {
    projectPath,
    baseOid,
    targetOid,
    baseFilePath,
    targetFilePath,
  }).catch(rethrowPreviewError);
}

export async function gitFileAtCommit(
  projectPath: string,
  oid: string,
  filePath: string,
): Promise<GitFileAtCommitResult> {
  return await invoke<GitFileAtCommitResult>("git_file_at_commit", {
    projectPath,
    oid,
    filePath,
  }).catch(rethrowPreviewError);
}

export async function gitWatchStart(projectPath: string): Promise<void> {
  await invoke("git_watch_start", { projectPath });
}

export async function gitWatchStop(projectPath: string): Promise<void> {
  await invoke("git_watch_stop", { projectPath });
}

// Branch Management API

export async function gitListBranches(
  projectPath: string
): Promise<GitBranchListItem[]> {
  return await invoke("git_list_branches", { projectPath });
}

export async function gitCreateBranch(
  projectPath: string,
  name: string
): Promise<void> {
  await invoke("git_create_branch", { projectPath, name });
}

export async function gitCreateWorktree(
  projectPath: string,
  branchName: string,
  worktreePath?: string
): Promise<string> {
  return await invoke("git_create_worktree", {
    projectPath,
    branchName,
    worktreePath: worktreePath ?? null,
  });
}

export async function gitSwitchBranch(
  projectPath: string,
  name: string
): Promise<void> {
  await invoke("git_switch_branch", { projectPath, name });
}

export async function gitDeleteBranch(
  projectPath: string,
  name: string,
  force?: boolean
): Promise<void> {
  await invoke("git_delete_branch", {
    projectPath,
    name,
    force: force ?? false,
  });
}

export async function gitMergeBranch(
  projectPath: string,
  branchName: string
): Promise<GitRemoteResult> {
  return await invoke("git_merge_branch", { projectPath, branchName });
}

// Hunk Staging API

export async function gitDiffHunks(
  projectPath: string,
  filePath: string,
  staged: boolean
): Promise<GitDiffHunkResult> {
  return await invoke("git_diff_hunks", { projectPath, filePath, staged });
}

export async function gitStageHunk(
  projectPath: string,
  filePath: string,
  hunkHeader: string
): Promise<void> {
  await invoke("git_stage_hunk", { projectPath, filePath, hunkHeader });
}

export async function gitUnstageHunk(
  projectPath: string,
  filePath: string,
  hunkHeader: string
): Promise<void> {
  await invoke("git_unstage_hunk", { projectPath, filePath, hunkHeader });
}

export async function gitDiscardHunk(
  projectPath: string,
  filePath: string,
  hunkHeader: string
): Promise<void> {
  await invoke("git_discard_hunk", { projectPath, filePath, hunkHeader });
}

// Conflict Resolution API

export async function gitConflictDetail(
  projectPath: string,
  filePath: string
): Promise<GitConflictDetail> {
  return await invoke("git_conflict_detail", { projectPath, filePath });
}

export async function gitResolveConflict(
  projectPath: string,
  filePath: string,
  resolution: "ours" | "theirs" | "edited",
  content?: string,
  expectedRevision?: string,
): Promise<void> {
  await invoke("git_resolve_conflict", {
    projectPath,
    filePath,
    resolution,
    content: content ?? null,
    expectedRevision: expectedRevision ?? null,
  });
}

export async function gitAbortMerge(projectPath: string): Promise<void> {
  await invoke("git_abort_merge", { projectPath });
}

export async function gitAbortOperation(projectPath: string): Promise<void> {
  await invoke("git_abort_operation", { projectPath });
}

export async function gitContinueOperation(projectPath: string): Promise<void> {
  await invoke("git_continue_operation", { projectPath });
}

// MCP Server API

export async function listMcpServers(
  agent: AiAgentId,
  projectPath?: string | null
): Promise<McpServerCatalog> {
  return await invoke("list_mcp_servers", {
    agent,
    projectPath: projectPath ?? null,
  });
}

export async function addMcpServer(
  agent: AiAgentId,
  scope: string,
  name: string,
  config: McpServerConfig,
  projectPath?: string | null
): Promise<McpServerInfo> {
  return await invoke("add_mcp_server", {
    agent,
    scope,
    name,
    config,
    projectPath: projectPath ?? null,
  });
}

export async function updateMcpServer(
  agent: AiAgentId,
  scope: string,
  name: string,
  config: McpServerConfig,
  projectPath?: string | null
): Promise<McpServerInfo> {
  return await invoke("update_mcp_server", {
    agent,
    scope,
    name,
    config,
    projectPath: projectPath ?? null,
  });
}

export async function deleteMcpServer(
  agent: AiAgentId,
  scope: string,
  name: string,
  projectPath?: string | null
): Promise<void> {
  await invoke("delete_mcp_server", {
    agent,
    scope,
    name,
    projectPath: projectPath ?? null,
  });
}

export async function testMcpServer(
  agent: AiAgentId,
  scope: string,
  name: string,
  projectPath?: string | null
): Promise<McpServerTestResult> {
  return await invoke("test_mcp_server", {
    agent,
    scope,
    name,
    projectPath: projectPath ?? null,
  });
}

export function getAgentUpgradePlan(agentId: AiAgentId, executablePath: string | null): Promise<import("@/types/agentUpgrade").AgentUpgradePlan> {
  return invoke("get_agent_upgrade_plan", { agentId, executablePath });
}
export function startAgentUpgrade(agentId: AiAgentId, strategyId: string): Promise<{ runId: string }> {
  return invoke("start_agent_upgrade", { agentId, strategyId });
}
export function cancelAgentUpgrade(agentId: AiAgentId, runId: string): Promise<void> {
  return invoke("cancel_agent_upgrade", { agentId, runId });
}
export function onAgentUpgradeLog(handler: (event: import("@/types/agentUpgrade").AgentUpgradeLogEvent) => void): Promise<UnlistenFn> {
  return listen<import("@/types/agentUpgrade").AgentUpgradeLogEvent>("agent-upgrade:log", (event) => handler(event.payload));
}
export function onAgentUpgradeFinished(handler: (event: import("@/types/agentUpgrade").AgentUpgradeFinishedEvent) => void): Promise<UnlistenFn> {
  return listen<import("@/types/agentUpgrade").AgentUpgradeFinishedEvent>("agent-upgrade:finished", (event) => handler(event.payload));
}

export type WorkspaceControl = import("@/store/types").SidebarSection | "pet";
export type WorkspaceControlEvent = { phase: "fallback" } | {
  action: WorkspaceControl;
  phase: "click" | "enter" | "leave";
};

export interface WorkspaceControls {
  scaleMilli: number;
  theme: Record<"app" | "header" | "card" | "border" | "sideBorder" | "text" | "secondary" |
    "hover" | "active" | "accent" | "onAccent" | "closeHover" | "closePressed" | "closeText", number>;
  maximized?: boolean;
  rail?: { active: import("@/store/types").SidebarSection; changes: number };
  pet?: { visible: boolean; rows: readonly string[]; palette: Record<string, number> };
}

export type WorkspaceRegionKind = "Title" | "Status" | "Tabs" | "Rail" | "Sidebar" |
  "EditorToolbar" | "DiffToolbar";

export interface WorkspaceRegion {
  kind: WorkspaceRegionKind;
  rect: [number, number, number, number];
  items: import("@/lib/workspaceScene").SceneItem[];
  lists?: import("@/lib/workspaceRows").SidebarList[];
  widgets?: import("@/lib/workspaceRows").GitWidgetFrame[];
}

export function syncWorkspaceChrome(width: number, height: number, controls: WorkspaceControls | null,
  generation: number, regions: WorkspaceRegion[]) {
  return invoke<boolean>("sync_workspace_chrome", { frame: { width, height, controls, generation, regions } });
}

export function syncWorkspaceTerminals(frame: import("@/lib/workspaceTerminal").TerminalFrame) {
  return invoke<boolean>("sync_workspace_terminals", { frame });
}

export async function onWorkspaceTerminalsPresented(handler: (generation: number) => void) {
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  return getCurrentWebviewWindow().listen<number>("gpui-terminals-presented", ({ payload }) => handler(payload));
}

export async function onWorkspacePresented(handler: (generation: number) => void) {
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  return getCurrentWebviewWindow().listen<number>("gpui-presented", ({ payload }) => handler(payload));
}

export async function onWorkspaceClientSize(handler: (size: { width: number; height: number }) => void) {
  const { getCurrentWindow } = await import("@tauri-apps/api/window");
  const current = getCurrentWindow();
  let resized = false;
  const off = await current.onResized(({ payload }) => {
    resized = true;
    handler(payload);
  });
  // 首次查询返回时不要覆盖更晚的原生缩放事件。
  try {
    const initial = await current.innerSize();
    if (!resized) handler(initial);
    return off;
  } catch (error) {
    off();
    throw error;
  }
}

export async function onWorkspaceSidebarInput(handler: (event: import("@/lib/workspaceSidebarInput").SidebarEvent) => void) {
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  return getCurrentWebviewWindow().listen<import("@/lib/workspaceSidebarInput").SidebarEvent>(
    "gpui-sidebar-input", ({ payload }) => handler(payload),
  );
}

export async function onWorkspaceControl(handler: (action: WorkspaceControlEvent) => void) {
  const { getCurrentWebviewWindow } = await import("@tauri-apps/api/webviewWindow");
  return getCurrentWebviewWindow().listen<WorkspaceControlEvent>("gpui-control", ({ payload }) => handler(payload));
}

export async function reportWorkspaceRender(stage: string) {
  const { emit } = await import("@tauri-apps/api/event");
  await emit("gpui-render-diagnostic", stage);
}
