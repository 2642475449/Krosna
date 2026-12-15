import { BottomRunnerPanel } from "@/components/bottomRunner/BottomRunnerPanel";
import { useBottomRunnerStore } from "@/store/slices/bottomRunner";
import { closeRunnerTab, findRunnerTab } from "@/store/slices/bottomRunnerRuntime";
import { useShortcutStore } from "@/store/slices/shortcutSlice";
import { lazy, Suspense, useCallback, useEffect, useRef, useState } from "react";
import { ErrorBoundary } from "@/components/ErrorBoundary";
import { Layout, message, Spin } from "antd";
import dayjs from "dayjs";
import TitleBar from "./TitleBar";
import StatusBar from "./StatusBar";
import PixelPetTrack from "./PixelPetTrack";
import PrimarySidebarRail from "./PrimarySidebarRail";
import Sidebar from "./Sidebar";
import AuxiliaryDock from "./AuxiliaryDock";
import TabBar from "@/components/TabBar";
import HomePage from "@/pages/home";
import { WorkflowIllustration } from "@/components/ui/WorkflowIllustration";
import { WorkspaceSettingsView } from "./WorkspaceSettingsView";
import { isWorkspaceSettingsVisible } from "@/lib/workspaceSettings";
import { TerminalHistoryView } from "@/components/TerminalHistoryView";
import { initializeRecoverableWindowContext } from "@/store/slices/workspaceRecovery";
import { useWorkspaceSessionRestore } from "@/hooks/useWorkspaceSessionRestore";
import { NewSessionDialog } from "@/components/NewSessionDialog";
import CodeNavigation from "@/components/editors/CodeNavigation";
import GlobalTextSearchDialog from "@/components/GlobalTextSearchDialog";
import { VoiceTrigger } from "@/components/VoiceButton";
import { useAppStore, type LayoutNode } from "@/store";
import { useAgentHookHealthStore } from "@/store/slices/agentHookHealth";
import { REMOTE_NOTIFICATION_PROVIDERS } from "@/lib/remoteNotifications";
import { useKeyboardShortcuts } from "@/hooks/useKeyboardShortcuts";
import { useResumeSession } from "@/hooks/useResumeSession";
import { createRecentFileEditorCache, RecentFileEditorContext } from "@/lib/recentFileEditor";
import { hasOtherCodexSessionBinding } from "@/lib/sessionRestore";
import { addTerminalSession } from "@/lib/sessions";
import { getDefaultSessionTitle } from "@/lib/sessionTitles";
import type { TerminalSplitTarget } from "@/types";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { emit, emitTo, listen } from "@tauri-apps/api/event";
import {
  getClaudeCliInfo,
  listenPtyEvent,
  ensureAgentStatusHook,
  sendSessionNotification,
  sendRemoteNotification,
  getWindowProjectContext,
  configureVoiceGlobalShortcut,
  isVoiceGlobalShortcutRegistered,
  openProjectWindow,
  spawnPty,
} from "@/lib/api";
import {
  getAgentCommandShell,
  getAgentDisplayName,
  getAgentIdsWithCapability,
  isAiAgentId,
  getAgentStartupCommand,
  getDefaultAgentLaunchOptions,
  prepareAgentInitialPrompt,
} from "@/lib/agents";
import { detectClaudeRuntimeState } from "@/lib/runtimeDetection";
import { selectAllExplorerEntries } from "@/lib/explorer";
import i18n from "@/i18n";
import type {
  AgentId,
  AntigravitySessionLaunchOptions,
  ClaudeSessionLaunchOptions,
  GrokSessionLaunchOptions,
  NewSessionLaunchRequest,
  QoderSessionLaunchOptions,
  Session,
  SessionLaunchOptions,
  SessionUsageUpdatePayload,
  AiAgentId,
  WindowProjectContext,
} from "@/types";
import {
  isPermissionGranted,
  requestPermission,
} from "@tauri-apps/plugin-notification";
import { playNotificationSound } from "@/lib/sounds";
import { closeTabRuntime, confirmCloseTab } from "@/lib/tabClose";
import type { NativeDocumentEvent } from "@/lib/nativeDocument";
import { fileDocumentKey } from "@/lib/fileDocument";
import { toTauriShortcut } from "@/lib/shortcut";
import type { AsrPhase } from "@/hooks/useVoiceRecognition";
import { useProjectLauncher } from "@/hooks/useProjectLauncher";
import type { AgentCliInfo } from "@/types";
import {
  OPEN_GLOBAL_TEXT_SEARCH_EVENT,
  type OpenGlobalTextSearchDetail,
} from "@/lib/globalSearch";
import { getNotificationSuppressionReason } from "@/lib/attentionDiagnostics";
import { getAgentCompletionUpdates } from "@/lib/agentCompletion";
import {
  getTerminalCompletionDeliverySuppressionReason,
  getTerminalCompletionIngestSuppressionReason,
} from "@/lib/terminalCompletionNotificationPolicy";
import { isSessionVisibleInWorkspace } from "@/lib/sessionVisibility";
import {
  OPEN_AUXILIARY_QUESTION_EVENT,
  openAuxiliarySession,
  type OpenAuxiliaryQuestionDetail,
} from "@/lib/auxiliaryDock";
import { isSessionVisibleInAuxiliaryDock } from "@/store/auxiliaryDock";
import { ApplicationUpdateController } from "@/components/updater/ApplicationUpdateController";
import { SCHEDULED_TASKS_TAB_ID } from "@/lib/scheduledTasks";
import { startScheduledTaskSync } from "@/store/slices/scheduledTasks";
import { useRemoteWorkspaceStore } from "@/store/slices/remoteWorkspace";

const { Content } = Layout;
const SETTINGS_ID = "__settings__";
const TERMINAL_LAYOUT_SYNC_EVENT = "terminal:layout-sync";
const STATUS_AGENT_IDS = getAgentIdsWithCapability("statusEvents");
const MIN_SPLIT_PANE_SIZE = 320;

const ScheduledTasksPanel = lazy(() => import("@/components/ScheduledTasksPanel"));
const SkillMarketplacePage = lazy(() => import("@/components/settings/SkillMarketplacePage"));
const FileTabView = lazy(() => import("@/components/FileTabView"));
const GitDiffTabView = lazy(() => import("@/components/GitDiffTabView"));
const GitLogTabView = lazy(() => import("@/components/GitLogTabView"));
const GitFileHistoryTabView = lazy(() => import("@/components/GitFileHistoryTabView"));
const GitFileVersionTabView = lazy(() => import("@/components/GitFileVersionTabView"));
const Terminal = lazy(() => import("@/components/Terminal"));
const RemoteWorkbenchMain = lazy(() => import("@/components/remote/RemoteWorkbenchMain").then((module) => ({ default: module.RemoteWorkbenchMain })));
const RemoteWorkspaceModals = lazy(() => import("@/components/remote/RemoteWorkspaceModals").then((module) => ({ default: module.RemoteWorkspaceModals })));

function WorkspaceContentFallback() {
  return (
    <div className="flex h-full items-center justify-center bg-[var(--cs-bg-card-solid)]">
      <Spin size="small" />
    </div>
  );
}

function sideQuestionLaunchOptions(agentId: AiAgentId): SessionLaunchOptions | undefined {
  if (agentId === "claude") {
    return { skipPermissions: false, effort: "inherit" };
  }
  if (agentId === "codex") {
    return {
      yolo: false,
      approvalMode: "never",
      sandboxMode: "read-only",
      effort: "inherit",
    };
  }
  if (agentId === "antigravity") {
    return {
      dangerouslySkipPermissions: false,
      sandbox: true,
      mode: "plan",
    };
  }
  if (agentId === "qoder") {
    return { permissionMode: "dont_ask" };
  }
  if (agentId === "grok") {
    return { alwaysApprove: false, sandbox: "read-only", permissionMode: "dontAsk" };
  }
  return undefined;
}

interface VoiceGlobalShortcutStatusPayload {
  registered: boolean;
  shortcut: string | null;
  errorMessage: string | null;
}

interface AgentStatusUpdatePayload {
  eventId: string;
  revision: number;
  sessionId: string;
  agent: AiAgentId;
  state: "running" | "waiting" | "completed" | "error";
  eventType?: string | null;
  agentSessionId?: string | null;
  createdAt: number;
}

interface AgentHookConfigurationFailedPayload {
  sessionId: string;
  agentId: string;
  error: string;
}

function WorkspacePane({ paneId }: { paneId: string }) {
  const settingsVisible = useAppStore(isWorkspaceSettingsVisible);
  const pane = useAppStore((state) => state.panesById[paneId]);
  const tabsById = useAppStore((state) => state.tabsById);
  const sessions = useAppStore((state) => state.sessions);
  const terminalExitCodes = useAppStore((state) => state.terminalExitCodeBySession);
  const currentProject = useAppStore((state) => state.currentProject);
  const activePaneId = useAppStore((state) => state.activePaneId);
  const setActiveSession = useAppStore((state) => state.setActiveSession);
  const updateSession = useAppStore((state) => state.updateSession);
  const closeTab = useAppStore((state) => state.closeTab);
  const resumeSession = useResumeSession();
  const [retainRecentEditor] = useState(createRecentFileEditorCache);

  if (!pane) return null;

  return (
    <div
      className="flex h-full min-h-0 min-w-0 flex-col"
      style={{ background: "var(--cs-bg-content)" }}
      onPointerDownCapture={() => {
        if (activePaneId !== pane.id) {
          setActiveSession(pane.activeTabId, pane.id);
        }
      }}
    >
      <TabBar paneId={pane.id} tabIds={pane.tabIds} activeTabId={pane.activeTabId} />
      <div className="relative min-h-0 flex-1">
        {pane.tabIds.length === 0 ? (
          <div
            className="flex h-full flex-col items-center justify-center gap-3 text-xs"
            style={{ color: "var(--cs-text-tertiary)" }}
          >
            <WorkflowIllustration className="h-32 w-48" />
            <span>{i18n.t("tabBar.emptyPane")}</span>
          </div>
        ) : (
          <>
            {!pane.activeTabId ? (
              <div className="app-thin-scrollbar absolute inset-0 overflow-auto">
                <HomePage />
              </div>
            ) : null}
            {pane.tabIds.map((tabId) => {
              const tab = tabsById[tabId];
              const isSettings = tabId === SETTINGS_ID || tab?.kind === "settings";
              if (isSettings) return null;
              const isScheduledTasks = tabId === SCHEDULED_TASKS_TAB_ID || tab?.kind === "scheduled-tasks";
              const isSkillMarket = tab?.kind === "skill-market";
              const isFile = tab?.kind === "file";
              const isDiff = tab?.kind === "diff";
              const isGitLog = tab?.kind === "git-log";
              const isFileHistory = tab?.kind === "file-history";
              const isFileVersion = tab?.kind === "file-version";
              const session = isSettings || isScheduledTasks || isSkillMarket || isFile || isDiff || isGitLog || isFileHistory || isFileVersion
                ? null
                : sessions.find((item) => item.id === tabId);
              if (!isSettings && !isScheduledTasks && !isSkillMarket && !isFile && !isDiff && !isGitLog && !isFileHistory && !isFileVersion && !session) return null;

              return (
                <div
                  key={tabId}
                  className="app-workspace-tab-content"
                  data-tab-kind={tab?.kind}
                  data-active={tabId === pane.activeTabId ? "true" : "false"}
                >
                  <ErrorBoundary key={`${tab?.kind}:${tab?.resourceId}`} scope={`tab:${tabId}`} onClose={() => closeTab(tabId)}>
                  <Suspense fallback={<WorkspaceContentFallback />}>
                    {isScheduledTasks ? (
                      <ScheduledTasksPanel />
                    ) : isSkillMarket ? (
                      <SkillMarketplacePage isActive={!settingsVisible && tabId === pane.activeTabId} />
                    ) : isFile && currentProject ? (
                      <RecentFileEditorContext.Provider value={retainRecentEditor}>
                        <FileTabView
                          tabId={tabId}
                          projectPath={currentProject.path}
                          path={tab.resourceId}
                          isActive={!settingsVisible && tabId === pane.activeTabId}
                        />
                      </RecentFileEditorContext.Provider>
                    ) : isDiff ? (
                      <GitDiffTabView tabId={tabId} isActive={!settingsVisible && tabId === pane.activeTabId} />
                    ) : isGitLog && tab.gitLogTarget ? (
                      <GitLogTabView
                        key={tab.gitLogTarget.request}
                        projectPath={tab.gitLogTarget.root}
                        commitHash={tab.gitLogTarget.hash}
                        path={tab.resourceId}
                      />
                    ) : isFileHistory && currentProject ? (
                      <GitFileHistoryTabView
                        tabId={tabId}
                        projectPath={currentProject.path}
                        filePath={tab.resourceId}
                        isActive={!settingsVisible && tabId === pane.activeTabId}
                      />
                    ) : isFileVersion && currentProject ? (
                      <GitFileVersionTabView
                        tabId={tabId}
                        projectPath={currentProject.path}
                        filePath={tab.resourceId}
                        isActive={!settingsVisible && tabId === pane.activeTabId}
                      />
                    // 重启期间保留终端与输出监听，避免新进程启动时丢失输出。
                    ) : session && (session.active || session.status === "starting" || terminalExitCodes[tabId] !== undefined) ? (
                      <Terminal
                        sessionId={tabId}
                        onExit={() => updateSession(tabId, { active: false })}
                        onClose={() => closeTab(tabId)}
                      />
                    ) : session ? (
                      <TerminalHistoryView session={session} onResume={async () => { await resumeSession(tabId); }} />
                    ) : null}
                  </Suspense>
                  </ErrorBoundary>
                </div>
              );
            })}
          </>
        )}
      </div>
    </div>
  );
}

function clampSplitRatioForRect(ratio: number, size: number) {
  if (!Number.isFinite(ratio)) return 0.5;
  if (size <= MIN_SPLIT_PANE_SIZE * 2) {
    return Math.min(0.8, Math.max(0.2, ratio));
  }
  const minRatio = MIN_SPLIT_PANE_SIZE / size;
  return Math.min(1 - minRatio, Math.max(minRatio, ratio));
}

function WorkspaceSplitDivider({
  direction,
  ratio,
  splitPath,
}: {
  direction: "horizontal" | "vertical";
  ratio: number;
  splitPath: number[];
}) {
  const dividerRef = useRef<HTMLDivElement>(null);
  const dragFrameRef = useRef<number | null>(null);
  const pendingDragPointRef = useRef<{ x: number; y: number } | null>(null);
  const [dragging, setDragging] = useState(false);
  const setWorkspaceSplitRatio = useAppStore((state) => state.setWorkspaceSplitRatio);
  const isHorizontal = direction === "horizontal";

  const updateRatioFromPointer = useCallback(
    (clientX: number, clientY: number) => {
      const container = dividerRef.current?.parentElement;
      if (!container) return;
      const rect = container.getBoundingClientRect();
      const size = isHorizontal ? rect.width : rect.height;
      if (size <= 0) return;
      const offset = isHorizontal ? clientX - rect.left : clientY - rect.top;
      setWorkspaceSplitRatio(splitPath, clampSplitRatioForRect(offset / size, size));
    },
    [isHorizontal, setWorkspaceSplitRatio, splitPath],
  );

  const scheduleRatioUpdate = useCallback(
    (clientX: number, clientY: number) => {
      pendingDragPointRef.current = { x: clientX, y: clientY };
      if (dragFrameRef.current !== null) return;
      dragFrameRef.current = window.requestAnimationFrame(() => {
        dragFrameRef.current = null;
        const point = pendingDragPointRef.current;
        if (!point) return;
        updateRatioFromPointer(point.x, point.y);
      });
    },
    [updateRatioFromPointer],
  );

  useEffect(() => {
    return () => {
      if (dragFrameRef.current !== null) {
        window.cancelAnimationFrame(dragFrameRef.current);
      }
    };
  }, []);

  const handlePointerDown = useCallback(
    (event: React.PointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) return;
      event.preventDefault();
      event.stopPropagation();
      setDragging(true);
      updateRatioFromPointer(event.clientX, event.clientY);

      const handlePointerMove = (moveEvent: PointerEvent) => {
        moveEvent.preventDefault();
        scheduleRatioUpdate(moveEvent.clientX, moveEvent.clientY);
      };
      const handlePointerUp = (upEvent: PointerEvent) => {
        upEvent.preventDefault();
        pendingDragPointRef.current = null;
        if (dragFrameRef.current !== null) {
          window.cancelAnimationFrame(dragFrameRef.current);
          dragFrameRef.current = null;
        }
        updateRatioFromPointer(upEvent.clientX, upEvent.clientY);
        document.removeEventListener("pointermove", handlePointerMove);
        document.removeEventListener("pointerup", handlePointerUp);
        document.body.style.cursor = "";
        setDragging(false);
      };

      document.body.style.cursor = isHorizontal ? "col-resize" : "row-resize";
      document.addEventListener("pointermove", handlePointerMove);
      document.addEventListener("pointerup", handlePointerUp, { once: true });
    },
    [isHorizontal, scheduleRatioUpdate, updateRatioFromPointer],
  );

  const handleKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLDivElement>) => {
      const delta = event.shiftKey ? 0.08 : 0.02;
      const decreaseKey = isHorizontal ? "ArrowLeft" : "ArrowUp";
      const increaseKey = isHorizontal ? "ArrowRight" : "ArrowDown";
      if (event.key === decreaseKey) {
        event.preventDefault();
        setWorkspaceSplitRatio(splitPath, ratio - delta);
      } else if (event.key === increaseKey) {
        event.preventDefault();
        setWorkspaceSplitRatio(splitPath, ratio + delta);
      } else if (event.key === "Home") {
        event.preventDefault();
        setWorkspaceSplitRatio(splitPath, 0.2);
      } else if (event.key === "End") {
        event.preventDefault();
        setWorkspaceSplitRatio(splitPath, 0.8);
      } else if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        setWorkspaceSplitRatio(splitPath, 0.5);
      }
    },
    [isHorizontal, ratio, setWorkspaceSplitRatio, splitPath],
  );

  return (
    <>
      <div
        ref={dividerRef}
        role="separator"
        aria-orientation={isHorizontal ? "vertical" : "horizontal"}
        aria-valuemin={20}
        aria-valuemax={80}
        aria-valuenow={Math.round(ratio * 100)}
        tabIndex={0}
        className="app-workspace-split-divider"
        data-direction={direction}
        data-dragging={dragging ? "true" : "false"}
        onDoubleClick={() => setWorkspaceSplitRatio(splitPath, 0.5)}
        onKeyDown={handleKeyDown}
        onPointerDown={handlePointerDown}
      />
      {dragging ? (
        <div
          className="fixed inset-0 z-[9999]"
          style={{ cursor: isHorizontal ? "col-resize" : "row-resize" }}
        />
      ) : null}
    </>
  );
}

function WorkspaceLayoutNode({ node, splitPath = [] }: { node: LayoutNode; splitPath?: number[] }) {
  if (node.type === "pane") {
    return <WorkspacePane paneId={node.paneId} />;
  }

  const isHorizontal = node.direction === "horizontal";
  return (
    <div
      className={`flex h-full min-h-0 min-w-0 ${isHorizontal ? "flex-row" : "flex-col"}`}
      style={{ background: "var(--cs-border-sidebar)" }}
    >
      <div
        className="min-h-0 min-w-0 overflow-hidden"
        style={{ flex: `${node.ratio} 1 0%` }}
      >
        <WorkspaceLayoutNode node={node.first} splitPath={[...splitPath, 0]} />
      </div>
      <WorkspaceSplitDivider
        direction={node.direction}
        ratio={node.ratio}
        splitPath={splitPath}
      />
      <div
        className="min-h-0 min-w-0 overflow-hidden"
        style={{ flex: `${1 - node.ratio} 1 0%` }}
      >
        <WorkspaceLayoutNode node={node.second} splitPath={[...splitPath, 1]} />
      </div>
    </div>
  );
}

function getEventDurationMs(metadata: Record<string, unknown> | undefined): number | null {
  const value = metadata?.durationMs;
  return typeof value === "number" && Number.isFinite(value) ? value : null;
}

function getTerminalCommandExitCode(metadata: Record<string, unknown> | undefined): number | null {
  const value = metadata?.exitCode;
  return typeof value === "number" && Number.isSafeInteger(value) ? value : null;
}
function getRemoteNotificationEventType(eventType: string): "completed" | "error" | "waiting" | "permission" | null {
  if (eventType === "assistant_complete") return "completed";
  if (eventType === "permission_request") return "permission";
  if (eventType === "waiting_input" || eventType === "tool_blocked") return "waiting";
  if (eventType === "process_error" || eventType === "hook_error" || eventType === "heartbeat_timeout") {
    return "error";
  }
  return null;
}

function formatNotificationDuration(durationMs: number, locale: string): string {
  const normalizedLocale = locale.replace("_", "-");
  const minutes = Math.max(1, Math.round(durationMs / 60000));
  if (minutes >= 60) {
    return new Intl.NumberFormat(normalizedLocale, {
      style: "unit",
      unit: "hour",
      unitDisplay: "short",
      maximumFractionDigits: 1,
    }).format(minutes / 60);
  }
  return new Intl.NumberFormat(normalizedLocale, {
    style: "unit",
    unit: "minute",
    unitDisplay: "short",
  }).format(minutes);
}

function formatTerminalCompletionDuration(durationMs: number, locale: string): string {
  const normalizedLocale = locale.replace("_", "-");
  if (durationMs < 60_000) {
    return new Intl.NumberFormat(normalizedLocale, {
      style: "unit",
      unit: "second",
      unitDisplay: "short",
    }).format(Math.max(1, Math.round(durationMs / 1000)));
  }
  return formatNotificationDuration(durationMs, locale);
}

function AppLayout() {
  const activeSessionId = useAppStore((s) => s.activeSessionId);
  const sessions = useAppStore((s) => s.sessions);
  const tabsById = useAppStore((s) => s.tabsById);
  const panesById = useAppStore((s) => s.panesById);
  const workspaceLayout = useAppStore((s) => s.layout);
  const currentProject = useAppStore((s) => s.currentProject);
  const sidebarCollapsed = useAppStore((s) => s.sidebarCollapsed);
  const activeSidebarSection = useAppStore((s) => s.activeSidebarSection);
  const toggleSidebar = useAppStore((s) => s.toggleSidebar);
  const updateSession = useAppStore((s) => s.updateSession);
  const closeTab = useAppStore((s) => s.closeTab);
  const pushSessionEvent = useAppStore((s) => s.pushSessionEvent);
  const focusSessionFromEvent = useAppStore((s) => s.focusSessionFromEvent);
  const notificationEnabled = useAppStore((s) => s.notificationEnabled);
  const soundEnabled = useAppStore((s) => s.notificationSoundEnabled);
  const soundMap = useAppStore((s) => s.notificationSoundMap);
  const notificationThresholdMs = useAppStore((s) => s.notificationThresholdMs);
  const terminalCompletionNotificationsEnabled = useAppStore(
    (s) => s.terminalCompletionNotificationsEnabled,
  );
  const terminalCompletionNotificationThresholdMs = useAppStore(
    (s) => s.terminalCompletionNotificationThresholdMs,
  );
  const remoteNotificationChannels = useAppStore((s) => s.remoteNotificationChannels);
  const windowContextReady = useAppStore((s) => s.windowContextReady);
  const windowMode = useAppStore((s) => s.windowMode);
  const windowLabel = useAppStore((s) => s.windowLabel);
  const lastProjectPath = useAppStore((s) => s.lastProject?.path ?? null);
  const setClaudeCliInfo = useAppStore((s) => s.setClaudeCliInfo);
  useWorkspaceSessionRestore();
  const voiceTriggerVisible = useAppStore((s) => s.voiceTriggerVisible);
  const setVoiceTriggerVisible = useAppStore((s) => s.setVoiceTriggerVisible);
  const addSession = useAppStore((s) => s.addSession);
  const removeSession = useAppStore((s) => s.removeSession);
  const defaultTerminalShell = useAppStore((s) => s.defaultTerminalShell);
  const { handleOpenFolder } = useProjectLauncher();
  const [newSessionOpen, setNewSessionOpen] = useState(false);
  const [newSessionTarget, setNewSessionTarget] = useState<"workspace" | "auxiliary">("workspace");
  const [creatingSession, setCreatingSession] = useState(false);
  const [globalTextSearchState, setGlobalTextSearchState] = useState<{
    open: boolean;
    scopePath: string | null;
  }>({ open: false, scopePath: null });
  const terminalNotificationPermissionDeniedRef = useRef(false);

  useEffect(() => startScheduledTaskSync(), []);

  useEffect(() => {
    const migratePermissions = () => {
      const store = useAppStore.getState();
      const codex = store.agentPermissionDefaults.codex;
      if (codex?.approvalMode === "untrusted") {
        store.setAgentPermissionDefaults("codex", { ...codex, approvalMode: "on-request", effort: codex.effort ?? "inherit" });
      }
    };
    migratePermissions();
    // SQLite 设置可能晚于首屏载入；仅在 Codex 默认权限变化时迁移，避免每次 store 更新全量检查。
    return useAppStore.subscribe((state, previous) => {
      if (state.agentPermissionDefaults.codex !== previous.agentPermissionDefaults.codex) {
        migratePermissions();
      }
    });
  }, []);

  const activeSession = sessions.find((s) => s.id === activeSessionId);
  const visibleTerminalSessionKey = Object.values(panesById)
    .map((pane) => pane.activeTabId)
    .filter((tabId): tabId is string => Boolean(tabId && tabsById[tabId]?.kind === "session"))
    .sort()
    .join("\u0000");
  const workspaceLayoutKey = JSON.stringify(workspaceLayout.root);
  const settingsVisible = useAppStore(isWorkspaceSettingsVisible);
  const remoteWorkspaceVisible = useRemoteWorkspaceStore((state) => state.visible);
  const remoteActive = remoteWorkspaceVisible && !settingsVisible;
  const [remoteMounted, setRemoteMounted] = useState(remoteWorkspaceVisible);
  const showRemoteWorkbench = remoteMounted || remoteWorkspaceVisible;
  useEffect(() => {
    if (remoteWorkspaceVisible) setRemoteMounted(true);
  }, [remoteWorkspaceVisible]);
  const restoreAttemptedLastProjectPathRef = useRef<string | null>(null);

  useEffect(() => {
    const unlistenPromise = listen<AgentHookConfigurationFailedPayload>(
      "agent-hook-configuration-failed",
      (event) => {
        const { agentId, error } = event.payload;
        if (isAiAgentId(agentId)) {
          if (agentId === "codex") useAgentHookHealthStore.getState().setError(error);
          useAppStore.getState().setAgentHookDiagnostic({
            agentId,
            configured: false,
            checkedAt: Date.now(),
            error,
          });
        }
        void message.warning({
          content: i18n.t("settings.hooks.sessionInstallFailed", {
            agent: isAiAgentId(agentId) ? getAgentDisplayName(agentId) : agentId,
            error,
          }),
          key: `agent-hook-install-${agentId}`,
          duration: 10,
        });
      }
    );

    return () => {
      unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);

  const handleExit = useCallback(
    (sessionId: string) => {
      updateSession(sessionId, { active: false });
    },
    [updateSession]
  );

  const handleRequestCloseTab = useCallback(
    async (tabId: string) => {
      const tab = useAppStore.getState().tabsById[tabId];
      const canClose = await confirmCloseTab(tab, i18n.t.bind(i18n));
      if (canClose) {
        await closeTabRuntime(tab);
        closeTab(tabId);
      }
    },
    [closeTab]
  );

  useEffect(() => {
    const onNativeShortcut = (event: Event) => {
      const detail = (event as CustomEvent<NativeDocumentEvent>).detail;
      if (detail.kind !== "shortcut" && detail.kind !== "focused" && detail.kind !== "openCommit") return;
      const state = useAppStore.getState();
      const project = state.currentProject;
      if (!project) return;
      const key = fileDocumentKey(detail.projectPath, detail.path);
      const pane = Object.values(state.panesById).find(candidate => {
        const tab = candidate.activeTabId && state.tabsById[candidate.activeTabId];
        return tab && tab.kind === "file" && fileDocumentKey(project.path, tab.resourceId) === key;
      });
      if (!pane?.activeTabId) return;
      if (pane.id !== state.activePaneId) state.setActiveSession(pane.activeTabId, pane.id);
      if (detail.kind === "openCommit") {
        if (detail.message && detail.repoRoot && detail.repoPath) {
          state.openGitLogTab(detail.repoPath, detail.message, detail.repoRoot);
        }
        return;
      }
      if (detail.message === "close") void handleRequestCloseTab(pane.activeTabId);
      if (detail.message === "nextTab" || detail.message === "previousTab") {
        const i = pane.tabIds.indexOf(pane.activeTabId);
        const step = detail.message === "nextTab" ? 1 : -1;
        state.openTab(pane.tabIds[(i + step + pane.tabIds.length) % pane.tabIds.length]);
      }
    };
    window.addEventListener("krosna:native-document", onNativeShortcut);
    return () => window.removeEventListener("krosna:native-document", onNativeShortcut);
  }, [handleRequestCloseTab]);

  const handleNewSession = useCallback(() => {
    if (currentProject) {
      setNewSessionTarget("workspace");
      setNewSessionOpen(true);
    } else {
      void handleOpenFolder();
    }
  }, [currentProject, handleOpenFolder]);

  const handleCreateSession = useCallback(
    async (
      name: string,
      agent: AgentCliInfo,
      launchOptions?: SessionLaunchOptions,
      titleSource: Session["titleSource"] = "manual",
      closeDialog = true,
      presentation: "workspace" | "auxiliary" = "workspace",
      initialPrompt?: string,
    ): Promise<string | null> => {
      if (!currentProject || creatingSession) return null;
      const effectiveLaunchOptions = launchOptions ?? getDefaultAgentLaunchOptions(agent.id, useAppStore.getState().agentPermissionDefaults);
      setCreatingSession(true);
      const sessionId = crypto.randomUUID();
      const sessionCreatedAt = Date.now();
      const isClaude = agent.id === "claude";
      const claudeOptions = isClaude ? (effectiveLaunchOptions as ClaudeSessionLaunchOptions | undefined) : undefined;
      const claudeSkipPermissions = isClaude
        ? (claudeOptions?.skipPermissions ?? false)
        : false;
      const claudeEffort = isClaude && claudeOptions?.effort !== "inherit"
        ? claudeOptions?.effort ?? null
        : null;
      const antigravityOptions = agent.id === "antigravity"
        ? (effectiveLaunchOptions as AntigravitySessionLaunchOptions | undefined)
        : undefined;
      const qoderOptions = agent.id === "qoder"
        ? (effectiveLaunchOptions as QoderSessionLaunchOptions | undefined)
        : undefined;
      const grokOptions = agent.id === "grok"
        ? (effectiveLaunchOptions as GrokSessionLaunchOptions | undefined)
        : undefined;
      const providerInitialPrompt = prepareAgentInitialPrompt(agent.id, initialPrompt);

      if (STATUS_AGENT_IDS.includes(agent.id)) {
        try {
          const hookStatus = await ensureAgentStatusHook(agent.id);
          useAgentHookHealthStore.getState().setConfiguration(hookStatus);
          useAppStore.getState().setAgentHookDiagnostic({
            agentId: agent.id,
            configured: hookStatus.configured,
            configPath: hookStatus.configPath,
            detail: hookStatus.detail ?? undefined,
            checkedAt: Date.now(),
          });
        } catch (error) {
          console.warn(`Failed to configure ${agent.id} status hook before launch:`, error);
        }
      }

      addSession({
        id: sessionId,
        path: currentProject.path,
        name,
        createdAt: sessionCreatedAt,
        active: false,
        hasPromptHistory: Boolean(providerInitialPrompt),
        status: "starting",
        titleSource,
        agentId: agent.id,
        agentExecutablePath: agent.executablePath,
        launchConfigSnapshot: effectiveLaunchOptions,
        agentSessionId: agent.id === "pi" ? sessionId : null,
        presentation,
        runtimeEffort: claudeEffort,
        claudeSkipPermissions: agent.id === "claude" ? claudeSkipPermissions : null,
        antigravityDangerouslySkipPermissions:
          agent.id === "antigravity" ? antigravityOptions?.dangerouslySkipPermissions ?? false : null,
        antigravitySandbox:
          agent.id === "antigravity" ? antigravityOptions?.sandbox ?? false : null,
        antigravityMode:
          agent.id === "antigravity" ? antigravityOptions?.mode ?? "inherit" : null,
        qoderPermissionMode:
          agent.id === "qoder" ? qoderOptions?.permissionMode ?? "inherit" : null,
        grokAlwaysApprove:
          agent.id === "grok" ? grokOptions?.alwaysApprove ?? false : null,
        grokSandbox:
          agent.id === "grok" ? grokOptions?.sandbox ?? "inherit" : null,
        grokPermissionMode:
          agent.id === "grok" ? grokOptions?.permissionMode ?? "inherit" : null,
      }, { openInWorkspace: presentation === "workspace" });

      try {
        await spawnPty(
          sessionId,
          currentProject.path,
          false,
          claudeSkipPermissions,
          getAgentStartupCommand(
            agent.id,
            agent.executablePath,
            agent.id === "pi" ? sessionId : null,
            providerInitialPrompt,
            effectiveLaunchOptions,
          ),
          providerInitialPrompt,
          getAgentCommandShell(agent.id),
          claudeEffort ?? undefined,
          agent.id,
          undefined,
          { label: name, kind: "agent" },
        );
        if (closeDialog) setNewSessionOpen(false);
        updateSession(sessionId, {
          active: true,
          status: agent.id === "opencode" && providerInitialPrompt ? "running" : "waiting",
          ...(providerInitialPrompt ? { lastActivityAt: Date.now() } : {}),
        });
        if (presentation === "auxiliary") {
          openAuxiliarySession({
            sessionId,
            projectPath: currentProject.path,
            title: name,
            kind: "task",
          });
        }
        return sessionId;
      } catch (error) {
        console.error(`Failed to start ${agent.name} session:`, error);
        removeSession(sessionId);
        void message.error(
          `${i18n.t("newSession.createFailed")}: ${error instanceof Error ? error.message : String(error)}`,
        );
        return null;
      } finally {
        setCreatingSession(false);
      }
    },
    [addSession, creatingSession, currentProject, defaultTerminalShell, removeSession, updateSession],
  );

  const handleOpenSideQuestion = useCallback(
    async ({ agent, prompt, question }: OpenAuxiliaryQuestionDetail) => {
      const compactQuestion = question.replace(/\s+/g, " ").trim();
      const name = i18n.t("auxiliaryDock.questionTaskName", {
        question: compactQuestion.length > 42
          ? `${compactQuestion.slice(0, 42)}…`
          : compactQuestion,
      });
      const sessionId = await handleCreateSession(
        name,
        agent,
        sideQuestionLaunchOptions(agent.id),
        "default",
        false,
        "auxiliary",
        prompt,
      );
      return Boolean(sessionId);
    },
    [handleCreateSession],
  );

  useEffect(() => {
    const handler = (event: Event) => {
      const detail = (event as CustomEvent<OpenAuxiliaryQuestionDetail>).detail;
      if (!detail || detail.projectPath !== currentProject?.path) return;
      void handleOpenSideQuestion(detail);
    };
    window.addEventListener(OPEN_AUXILIARY_QUESTION_EVENT, handler);
    return () => window.removeEventListener(OPEN_AUXILIARY_QUESTION_EVENT, handler);
  }, [currentProject?.path, handleOpenSideQuestion]);

  const handleCreateTerminal = useCallback(
    async (
      shell: "powershell" | "cmd",
      presentation: "workspace" | "auxiliary" = "workspace",
      split?: TerminalSplitTarget,
    ) => {
      if (!currentProject || creatingSession) return;
      setCreatingSession(true);
      const sessionId = crypto.randomUUID();
      const shellName = i18n.t(`newSessionMenu.${shell}`);
      const sessionName = `${shellName} ${dayjs().format("HH:mm:ss")}`;

      const added = addTerminalSession(useAppStore.getState(), {
        id: sessionId,
        path: currentProject.path,
        name: sessionName,
        createdAt: Date.now(),
        active: false,
        ephemeral: true,
        hasPromptHistory: false,
        status: "starting",
        titleSource: "default",
        agentId: shell as AgentId,
        agentExecutablePath: null,
        presentation,
      }, split);
      if (!added) {
        setCreatingSession(false);
        return;
      }

      try {
        await spawnPty(
          sessionId,
          currentProject.path,
          false,
          false,
          "",
          undefined,
          shell,
          undefined,
          shell,
          undefined,
          { label: sessionName, kind: "terminal" },
        );
        updateSession(sessionId, { active: true, status: "waiting" });
        if (presentation === "auxiliary") {
          openAuxiliarySession({
            sessionId,
            projectPath: currentProject.path,
            title: sessionName,
            kind: "terminal",
          });
        }
      } catch (error) {
        console.error(`Failed to start ${shellName}:`, error);
        removeSession(sessionId);
        void message.error(
          `${i18n.t("newSession.createFailed")}: ${error instanceof Error ? error.message : String(error)}`,
        );
      } finally {
        setCreatingSession(false);
      }
    },
    [addSession, creatingSession, currentProject, removeSession, updateSession],
  );

  useEffect(() => {
    const handler = () => handleNewSession();
    window.addEventListener("shortcut:new-session", handler);
    return () => window.removeEventListener("shortcut:new-session", handler);
  }, [handleNewSession]);

  useEffect(() => {
    const handler = (event: Event) => {
      const request = (event as CustomEvent<NewSessionLaunchRequest>).detail;
      if (request.kind === "terminal") {
        void handleCreateTerminal(request.shell, "workspace", request.split);
        return;
      }
      void handleCreateSession(
        getDefaultSessionTitle(request.agent.name),
        request.agent,
        request.launchOptions,
        "default",
        false,
        "workspace",
      );
    };
    window.addEventListener("session:create-request", handler);
    return () => window.removeEventListener("session:create-request", handler);
  }, [handleCreateSession, handleCreateTerminal]);

  const handleToggleSidebar = useCallback(() => {
    toggleSidebar();
  }, [toggleSidebar]);

  const handleOpenGlobalTextSearch = useCallback(() => {
    if (currentProject) {
      setGlobalTextSearchState({ open: true, scopePath: null });
    }
  }, [currentProject]);

  useEffect(() => {
    const handleOpen = (event: Event) => {
      if (!currentProject) return;
      const detail = (event as CustomEvent<OpenGlobalTextSearchDetail>).detail;
      setGlobalTextSearchState({
        open: true,
        scopePath: detail?.scopePath ?? null,
      });
    };
    window.addEventListener(OPEN_GLOBAL_TEXT_SEARCH_EVENT, handleOpen);
    return () => window.removeEventListener(OPEN_GLOBAL_TEXT_SEARCH_EVENT, handleOpen);
  }, [currentProject]);

  const handleSelectAllExplorer = useCallback(() => {
    selectAllExplorerEntries();
  }, []);

  const handleVoiceShortcutPress = useCallback(() => {
    void emit("voice-worker-control", { action: "press" });
  }, []);

  const handleVoiceShortcutRelease = useCallback(() => {
    void emit("voice-worker-control", { action: "release" });
  }, []);
  const asrApiKey = useAppStore((s) => s.asrApiKey);
  const asrAuthMode = useAppStore((s) => s.asrAuthMode);
  const asrModel = useAppStore((s) => s.asrModel);
  const asrRegion = useAppStore((s) => s.asrRegion);
  const asrBaseUrl = useAppStore((s) => s.asrBaseUrl);
  const asrLanguage = useAppStore((s) => s.asrLanguage);
  const voicePolishEnabled = useAppStore((s) => s.voicePolishEnabled);
  const voicePolishModel = useAppStore((s) => s.voicePolishModel);
  const voicePolishApiKey = useAppStore((s) => s.voicePolishApiKey);
  const voicePolishStyle = useAppStore((s) => s.voicePolishStyle);
  const voicePolishInstructions = useAppStore((s) => s.voicePolishInstructions);
  const voiceShortcut = useAppStore((s) => s.voiceShortcut);
  const shortcutRecordingAction = useShortcutStore((s) => s.recordingAction);
  const voiceInputTarget = useAppStore((s) => s.voiceInputTarget);
  const [hasGlobalVoiceShortcut, setHasGlobalVoiceShortcut] = useState(false);
  const [voicePhase, setVoicePhase] = useState<AsrPhase>("idle");

  useEffect(() => {
    if (voicePhase === "idle") return;
    const handleCancelVoice = (event: KeyboardEvent) => {
      if (event.key !== "Escape") return;
      event.preventDefault();
      event.stopImmediatePropagation();
      void emit("voice-worker-control", { action: "cancel" });
    };
    window.addEventListener("keydown", handleCancelVoice, true);
    return () => window.removeEventListener("keydown", handleCancelVoice, true);
  }, [voicePhase]);

  const handleVoiceTrigger = useCallback(() => {
    void emit("voice-worker-control", { action: "toggle" });
  }, []);

  const handleHideVoiceTrigger = useCallback(() => {
    setVoiceTriggerVisible(false);
    void message.info(
      i18n.t("settings.voiceRecognition.triggerHidden", {
        defaultValue: "已隐藏语音输入；可在“设置 > 语音识别 > 麦克风图标”中重新显示。",
      }),
    );
  }, [setVoiceTriggerVisible]);

  useEffect(() => {
    const payload = {
      apiKey: asrApiKey,
      authMode: asrAuthMode,
      model: asrModel,
      region: asrRegion,
      baseUrl: asrBaseUrl,
      language: asrLanguage,
      polishEnabled: voicePolishEnabled,
      polishModel: voicePolishModel,
      polishApiKey: voicePolishApiKey,
      polishStyle: voicePolishStyle,
      polishInstructions: voicePolishInstructions,
      shortcut: voiceShortcut,
      inputTarget: voiceInputTarget,
    };
    void emit("voice-worker-config", payload).catch(() => undefined);
  }, [asrApiKey, asrAuthMode, asrModel, asrRegion, asrBaseUrl, asrLanguage, voiceInputTarget, voicePolishEnabled, voicePolishModel, voicePolishApiKey, voicePolishStyle, voicePolishInstructions, voiceShortcut]);
  useEffect(() => {
    const unlistenPromise = listen<{ text: string }>("voice-worker-result", (event) => {
      const text = event.payload?.text;
      if (!text?.trim()) {
        return;
      }

      const state = useAppStore.getState();
      const activeSessionId = state.activeSessionId;
      const activeSession = activeSessionId
        ? state.sessions.find((session) => session.id === activeSessionId)
        : null;
      const shouldWriteToTerminal = document.hasFocus() && !!activeSession && activeSession.active && activeSession.status !== "starting";

      if (shouldWriteToTerminal && activeSessionId) {
        void emit("voice-terminal-input", { sessionId: activeSessionId, text });
      }
    });

    return () => {
      unlistenPromise.then((unlisten) => unlisten()).catch(() => {});
    };
  }, []);


  useEffect(() => {
    let disposed = false;
    const label = getCurrentWindow().label;
    const unlistenPromise = listen<AsrPhase>("voice-worker-phase", (event) => {
      if (!disposed) setVoicePhase(event.payload);
    }, { target: label });
    void unlistenPromise.then(() => {
      // 项目可能在录音中途打开，订阅完成后补取已发生的阶段切换。
      if (!disposed) return emitTo("voice-worker", "voice-worker-phase-request", label);
    }).catch(() => {});
    return () => {
      disposed = true;
      void unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    const unlistenPromise = listen<{ code: string; message: string }>("voice-worker-error", (event) => {
      const err = event.payload;
      if (err.code === "shortcut_register_failed") {
        void message.warning({
          key: "voice-shortcut-register-failed",
          content: err.message,
        });
      } else {
        void message.error(err.message);
      }
    });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    const unlistenPromise = listen<VoiceGlobalShortcutStatusPayload>(
      "voice-global-shortcut-state",
      (event) => {
        const payload = event.payload;
        setHasGlobalVoiceShortcut(payload.registered);
        if (payload.errorMessage) {
          void message.warning({
            key: "voice-shortcut-register-failed",
            content: payload.errorMessage,
          });
        }
      }
    );

    void isVoiceGlobalShortcutRegistered()
      .then((registered) => {
        setHasGlobalVoiceShortcut(registered);
      })
      .catch(() => {
        setHasGlobalVoiceShortcut(false);
      });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  useEffect(() => {
    let disposed = false;
    if (shortcutRecordingAction) return;
    const accelerator = toTauriShortcut(voiceShortcut);

    void configureVoiceGlobalShortcut(accelerator, Boolean(voiceShortcut.trim()))
      .then((registered) => {
        if (!disposed) {
          setHasGlobalVoiceShortcut(registered);
        }
      })
      .catch((error) => {
        console.warn("voice global shortcut registration failed:", error);
        if (!disposed) {
          setHasGlobalVoiceShortcut(false);
          void message.warning({
            key: "voice-shortcut-register-failed",
            content:
              error instanceof Error && error.message
                ? error.message
                : `语音快捷键 ${voiceShortcut} 注册失败，已回退为窗口内快捷键`,
          });
        }
      });

    return () => {
      disposed = true;
    };
  }, [voiceShortcut, shortcutRecordingAction]);

  useKeyboardShortcuts({
    onNewSession: () => {
      if (remoteActive) {
        const remote = useRemoteWorkspaceStore.getState();
        const hasConnected = remote.hosts.some((item) => remote.connections[item.id]?.state === "connected");
        if (hasConnected) {
          remote.setNewSessionModalOpen(true);
        } else if (remote.selectedHostId) {
          remote.openHostOverview(remote.selectedHostId);
        } else {
          remote.setError("editor", null);
          remote.setHostEditor(null);
        }
        return;
      }
      handleNewSession();
    },
    onToggleSidebar: handleToggleSidebar,
    onRequestCloseRunnerTab: () => {
      if (remoteActive || !currentProject) return;
      const runner = useBottomRunnerStore.getState();
      const tab = runner.tabsByProject[currentProject.path]?.find((item) => item.id === runner.activeTabIdByProject[currentProject.path]);
      if (tab) void closeRunnerTab(tab).catch(console.error);
    },
    onToggleBottomRunner: () => {
      if (!remoteActive && windowMode === "project" && currentProject) useBottomRunnerStore.getState().toggleOpen();
    },
    onGlobalTextSearch: handleOpenGlobalTextSearch,
    onRequestCloseTab: (tabId) => {
      if (remoteActive) {
        const remote = useRemoteWorkspaceStore.getState();
        if (remote.activeTab) {
          remote.closeRemoteTab(remote.activeTab.hostId, remote.activeTab.sessionId);
        }
        return;
      }
      void handleRequestCloseTab(tabId);
    },
    onSelectAllExplorer: handleSelectAllExplorer,
    onVoiceShortcutPress: handleVoiceShortcutPress,
    onVoiceShortcutRelease: handleVoiceShortcutRelease,
    voiceShortcut,
    enableVoiceShortcut: !hasGlobalVoiceShortcut,
  });

  useEffect(() => {
    let disposed = false;
    getClaudeCliInfo()
      .then((info) => {
        if (!disposed) {
          setClaudeCliInfo(info);
        }
      })
      .catch((error) => {
        if (!disposed) {
          setClaudeCliInfo({
            available: false,
            version: null,
            executablePath: null,
            checkedAt: Date.now(),
            error: error instanceof Error ? error.message : String(error),
          });
        }
      });

    return () => {
      disposed = true;
    };
  }, [setClaudeCliInfo]);

  useEffect(() => {
    let disposed = false;
    getWindowProjectContext()
      .then((context) => {
        if (!disposed) return initializeRecoverableWindowContext(context);
      })
      .catch(console.error);

    const unlistenPromise = getCurrentWindow().listen<WindowProjectContext>("window-context-updated", (event) => {
      void initializeRecoverableWindowContext(event.payload).catch(console.error);
    });

    return () => {
      disposed = true;
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, []);

  // Restore after both the window context and persisted settings are ready.
  useEffect(() => {
    if (
      !windowContextReady ||
      windowMode !== "launcher" ||
      windowLabel !== "main" ||
      !lastProjectPath ||
      currentProject
    ) {
      return;
    }

    if (restoreAttemptedLastProjectPathRef.current === lastProjectPath) {
      return;
    }

    restoreAttemptedLastProjectPathRef.current = lastProjectPath;
    const timer = window.setTimeout(() => {
      const state = useAppStore.getState();
      if (
        state.windowMode !== "launcher" ||
        state.windowLabel !== "main" ||
        state.currentProject ||
        state.lastProject?.path !== lastProjectPath
      ) {
        return;
      }

      openProjectWindow(lastProjectPath, "auto").catch((error) => {
        console.error("Failed to restore last project on startup:", error);
      });
    }, 100);

    return () => window.clearTimeout(timer);
  }, [
    currentProject,
    lastProjectPath,
    windowContextReady,
    windowLabel,
    windowMode,
  ]);

  useEffect(() => {
    const unlistenPromise = listen<AgentStatusUpdatePayload>("agent-status", (event) => {
      const payload = event.payload;
      const { sessions } = useAppStore.getState();
      const session = sessions.find((item) => item.id === payload.sessionId);
      if (!session) return;
      if (session.agentId && session.agentId !== payload.agent) return;
      if (
        Number.isFinite(payload.revision) &&
        payload.revision <= (session.statusRevision ?? 0)
      ) {
        useAppStore.getState().recordAttentionEventDiagnostic({
          eventId: `status:${payload.sessionId}:${payload.revision}`,
          sessionId: payload.sessionId,
          eventType: payload.eventType ?? `agent_status:${payload.state}`,
          source: payload.agent,
          revision: payload.revision,
          createdAt: payload.createdAt,
          receivedAt: Date.now(),
          outcome: "stale",
          requiresAttention: false,
          foreground: false,
        });
        return;
      }
      const latestObservedAt = Math.max(
        session.statusUpdatedAt ?? 0,
        session.lastEventAt ?? 0,
      );
      if (payload.createdAt < latestObservedAt) {
        useAppStore.getState().recordAttentionEventDiagnostic({
          eventId: `status:${payload.sessionId}:${payload.revision}`,
          sessionId: payload.sessionId,
          eventType: payload.eventType ?? `agent_status:${payload.state}`,
          source: payload.agent,
          revision: payload.revision,
          createdAt: payload.createdAt,
          receivedAt: Date.now(),
          outcome: "stale",
          requiresAttention: false,
          foreground: false,
        });
        return;
      }
      if (payload.agent === "codex") useAgentHookHealthStore.getState().setObserved(Date.now());
      const agentSessionId = payload.agentSessionId;
      const canBind = agentSessionId && (payload.agent !== "codex" ||
        !hasOtherCodexSessionBinding(sessions, session.id, agentSessionId));
      updateSession(payload.sessionId, {
        status: payload.state,
        active: true,
        statusRevision: payload.revision,
        statusUpdatedAt: payload.createdAt,
        ...(payload.state === "completed" && payload.eventType === "assistant_complete"
          ? { lastActivityAt: payload.createdAt } : {}),
        // 原生新状态取代本地中断标记，避免下一轮权限等待沿用旧的输入就绪状态。
        lastEventType: payload.eventType ?? undefined,
        ...(canBind ? { agentSessionId } : {}),
      });
      useAppStore.getState().recordAttentionEventDiagnostic({
        eventId: `status:${payload.sessionId}:${payload.revision}`,
        sessionId: payload.sessionId,
        eventType: payload.eventType ?? `agent_status:${payload.state}`,
        source: payload.agent,
        revision: payload.revision,
        createdAt: payload.createdAt,
        receivedAt: Date.now(),
        outcome: "accepted",
        requiresAttention: false,
        foreground: false,
      });
    });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [updateSession]);

  useEffect(() => {
    const unlistenPromise = listenPtyEvent("pty-output", (event) => {
      const sessionId = event.payload.session_id;
      const currentSession = useAppStore.getState().sessions.find((session) => session.id === sessionId);
      if (!currentSession) return;

      const detected = detectClaudeRuntimeState(event.payload.data);
      if (!detected) return;

      const updates: Record<string, unknown> = {};
      let changed = false;

      if (detected.model !== undefined && detected.model !== currentSession.runtimeModel) {
        updates.runtimeModel = detected.model;
        changed = true;
      }
      if (detected.mode !== undefined && detected.mode !== currentSession.runtimeMode) {
        updates.runtimeMode = detected.mode;
        changed = true;
      }
      if (detected.silent !== undefined && detected.silent !== currentSession.runtimeSilent) {
        updates.runtimeSilent = detected.silent;
        changed = true;
      }

      if (!changed) return;

      updates.runtimeDetectionSource = "pty";
      updates.runtimeUpdatedAt = Date.now();
      updateSession(sessionId, updates);
    });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [updateSession]);

  useEffect(() => {
    const unlistenPromise = listen<SessionUsageUpdatePayload>("session-usage-update", (event) => {
      const payload = event.payload;
      const sessionId = payload.sessionId;
      const currentSession = useAppStore
        .getState()
        .sessions.find((session) => session.id === sessionId);
      if (!currentSession) return;

      updateSession(sessionId, {
        contextUsage: {
          usedTokens: payload.usedTokens,
          totalTokens: payload.contextWindow,
          ratio: payload.usageRatio,
          model: payload.model ?? currentSession.contextUsage?.model ?? currentSession.runtimeModel ?? null,
          usageSource: payload.usageSource,
          contextWindowSource: payload.contextWindowSource,
          updatedAt: payload.updatedAt,
        },
        runtimeModel:
          payload.model && payload.model !== currentSession.runtimeModel
            ? payload.model
            : currentSession.runtimeModel,
        runtimeUpdatedAt: payload.updatedAt,
      });
    });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [updateSession]);

  useEffect(() => {
    const unlistenPromise = getCurrentWindow().listen<any>("focus-session-request", (event) => {
      const payload = event.payload as { sessionId?: string; session_id?: string; projectPath?: string; project_path?: string };
      const sessionId = payload.sessionId ?? payload.session_id;
      const projectPath = payload.projectPath ?? payload.project_path;
      if (!sessionId || !projectPath) return;

      // Side tasks have their own presentation surface. A permission/input
      // notification must reveal that surface, rather than opening a second
      // copy of the terminal in the main workspace (and potentially its
      // active split pane).
      const targetSession = useAppStore
        .getState()
        .projectSessions[projectPath]
        ?.find((session) => session.id === sessionId);
      if (targetSession?.presentation === "bottom-runner") {
        const tab = findRunnerTab(sessionId);
        if (tab) useBottomRunnerStore.getState().activateTab(projectPath, tab.id);
        return;
      }
      if (targetSession?.presentation === "auxiliary") {
        openAuxiliarySession({
          sessionId: targetSession.id,
          projectPath: targetSession.path,
          title: targetSession.name,
          kind: targetSession.ephemeral ? "terminal" : "task",
        });
        getCurrentWindow().setFocus().catch(() => {});
        return;
      }

      // 已打开的标签直接定位到所属分栏，避免跨窗口跳转时在当前分栏重复打开。
      const state = useAppStore.getState();
      const targetPane = Object.values(state.panesById).find((pane) => pane.tabIds.includes(sessionId));
      if (targetPane) {
        state.setActiveSession(sessionId, targetPane.id);
        return;
      }

      focusSessionFromEvent({
        id: `focus-${Date.now()}`,
        sessionId,
        projectPath,
        sessionName: sessionId,
        eventType: "waiting_input",
        title: "",
        body: "",
        severity: "info",
        source: "runtime",
        requiresAttention: false,
        actionable: true,
        createdAt: Date.now(),
      });
      getCurrentWindow().setFocus().catch(() => {});
    });

    return () => {
      unlistenPromise.then((fn) => fn()).catch(() => {});
    };
  }, [focusSessionFromEvent]);

  useEffect(() => {
    const unlistenPromise = listen<any>("session-event", (event) => {
      const payload = event.payload;
      const normalized = {
        id: payload.id,
        revision: payload.revision ?? null,
        sessionId: payload.sessionId ?? payload.session_id,
        projectPath: payload.projectPath ?? payload.project_path,
        sessionName: payload.sessionName ?? payload.session_name,
        eventType: payload.eventType ?? payload.event_type,
        title: payload.title,
        body: payload.body,
        severity: payload.severity,
        source: payload.source,
        requiresAttention: payload.requiresAttention ?? payload.requires_attention,
        actionable: payload.actionable,
        dedupeKey: payload.dedupeKey ?? payload.dedupe_key,
        createdAt: payload.createdAt ?? payload.created_at,
        metadata: payload.metadata ?? {},
        read: false,
        observedAtDelivery: false,
      };
      // Runner 的结果只更新专属标签和状态胶囊，不进入主工作区注意力/通知管道。
      const storeState = useAppStore.getState();
      if (findRunnerTab(normalized.sessionId) || storeState.projectSessions[normalized.projectPath]
        ?.some((item) => item.id === normalized.sessionId && item.presentation === "bottom-runner")) return;
      const belongsToWindow =
        storeState.currentProject?.path === normalized.projectPath ||
        storeState.sessions.some((session) => session.id === normalized.sessionId);
      if (!belongsToWindow) return;
      const isTerminalCommandCompletion = normalized.eventType === "terminal_command_complete";
      const durationMs = getEventDurationMs(normalized.metadata);
      const session = storeState.sessions.find((item) => item.id === normalized.sessionId);
      const sessionLabel =
        session?.name ||
        normalized.sessionName ||
        (isTerminalCommandCompletion
          ? i18n.t("settings.notifications.terminalCompletion.defaultSession")
          : "Krosna");

      if (isTerminalCommandCompletion) {
        const suppressionReason = getTerminalCompletionIngestSuppressionReason({
          enabled: terminalCompletionNotificationsEnabled,
          durationMs,
          thresholdMs: terminalCompletionNotificationThresholdMs,
        });
        if (suppressionReason) {
          useAppStore.getState().recordNotificationDelivery({
            channel: "system",
            eventId: normalized.id,
            eventType: normalized.eventType,
            status: "suppressed",
            reason: suppressionReason,
            updatedAt: Date.now(),
          });
          return;
        }

        if (durationMs === null) return;
        const exitCode = getTerminalCommandExitCode(normalized.metadata);
        const duration = formatTerminalCompletionDuration(durationMs, i18n.language);
        if (exitCode === 0) {
          normalized.title = i18n.t("settings.notifications.terminalCompletion.successTitle", {
            session: sessionLabel,
          });
          normalized.body = i18n.t("settings.notifications.terminalCompletion.successBody", {
            duration,
          });
        } else if (exitCode === null) {
          normalized.title = i18n.t("settings.notifications.terminalCompletion.unknownTitle", {
            session: sessionLabel,
          });
          normalized.body = i18n.t("settings.notifications.terminalCompletion.unknownBody", {
            duration,
          });
        } else {
          normalized.title = i18n.t("settings.notifications.terminalCompletion.failureTitle", {
            session: sessionLabel,
          });
          normalized.body = i18n.t("settings.notifications.terminalCompletion.failureBody", {
            exitCode,
            duration,
          });
        }
      }
      const targetSessionVisible =
        isSessionVisibleInAuxiliaryDock(normalized.sessionId) ||
        isSessionVisibleInWorkspace(normalized.sessionId, {
          activeSessionId: storeState.activeSessionId,
          layout: storeState.layout,
          panesById: storeState.panesById,
          tabsById: storeState.tabsById,
        });
      normalized.read =
        !normalized.requiresAttention ||
        (document.visibilityState === "visible" &&
          document.hasFocus() &&
          targetSessionVisible);
      normalized.observedAtDelivery = normalized.requiresAttention && normalized.read;
      const ingestResult = pushSessionEvent(normalized);
      const foreground = normalized.requiresAttention && normalized.read;
      useAppStore.getState().recordAttentionEventDiagnostic({
        eventId: normalized.id,
        sessionId: normalized.sessionId,
        eventType: normalized.eventType,
        source: normalized.source,
        revision: normalized.revision,
        createdAt: normalized.createdAt,
        receivedAt: Date.now(),
        outcome: ingestResult,
        requiresAttention: normalized.requiresAttention,
        foreground,
      });
      if (ingestResult !== "accepted") return;
      const completionUpdates = getAgentCompletionUpdates(
        useAppStore.getState().sessions.find((item) => item.id === normalized.sessionId),
        normalized,
      );
      if (completionUpdates) {
        useAppStore.getState().updateSession(normalized.sessionId, completionUpdates);
      }
      if (!normalized.requiresAttention) return;
      if (normalized.eventType === "process_exit") return;
      const projectFolder = normalized.projectPath
        .split(/[\\/]/)
        .filter(Boolean)
        .pop();

      if (isTerminalCommandCompletion) {
        const deliverySuppressionReason = getTerminalCompletionDeliverySuppressionReason({
          externalNotificationsEnabled: notificationEnabled,
          targetObserved: foreground,
          windowForeground: document.visibilityState === "visible" && document.hasFocus(),
        });
        if (
          deliverySuppressionReason === "foreground-session" ||
          deliverySuppressionReason === "notifications-disabled"
        ) {
          useAppStore.getState().recordNotificationDelivery({
            channel: "system",
            eventId: normalized.id,
            eventType: normalized.eventType,
            status: "suppressed",
            reason: deliverySuppressionReason,
            updatedAt: Date.now(),
          });
          return;
        }

        const exitCode = getTerminalCommandExitCode(normalized.metadata);
        if (soundEnabled) {
          playNotificationSound(
            exitCode === 0
              ? soundMap.taskComplete
              : exitCode === null
                ? soundMap.waiting
                : soundMap.error,
          );
        }

        if (deliverySuppressionReason === "foreground-window") {
          useAppStore.getState().recordNotificationDelivery({
            channel: "system",
            eventId: normalized.id,
            eventType: normalized.eventType,
            status: "suppressed",
            reason: deliverySuppressionReason,
            updatedAt: Date.now(),
          });
          return;
        }

        void isPermissionGranted()
          .then((granted) => {
            if (granted) {
              terminalNotificationPermissionDeniedRef.current = false;
              return "granted";
            }
            if (terminalNotificationPermissionDeniedRef.current) return "denied";
            return requestPermission();
          })
          .then((permission) => {
            if (permission !== "granted") {
              terminalNotificationPermissionDeniedRef.current = true;
              useAppStore.getState().recordNotificationDelivery({
                channel: "system",
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "suppressed",
                reason: "permission-denied",
                updatedAt: Date.now(),
              });
              return;
            }
            return sendSessionNotification(
              normalized.title,
              normalized.body,
              normalized.sessionId,
              normalized.projectPath,
            ).then(() => {
              useAppStore.getState().recordNotificationDelivery({
                channel: "system",
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "sent",
                updatedAt: Date.now(),
              });
            });
          })
          .catch((error) => {
            const errorText = error instanceof Error ? error.message : String(error);
            console.warn("Failed to send terminal command completion notification:", error);
            useAppStore.getState().recordNotificationDelivery({
              channel: "system",
              eventId: normalized.id,
              eventType: normalized.eventType,
              status: "failed",
              error: errorText,
              updatedAt: Date.now(),
            });
          });
        return;
      }

      const systemSuppressionReason = getNotificationSuppressionReason({
          enabled: notificationEnabled,
          foreground,
          // 完成通知必须有 Hook 生命周期提供的实际耗时，两个渠道遵循同一规则。
          eventType: normalized.eventType,
        durationMs,
        completionThresholdMs: notificationThresholdMs,
      });

      if (systemSuppressionReason) {
        useAppStore.getState().recordNotificationDelivery({
          channel: "system",
          eventId: normalized.id,
          eventType: normalized.eventType,
          status: "suppressed",
          reason: systemSuppressionReason,
          updatedAt: Date.now(),
        });
      } else {
        if (soundEnabled) {
          const soundType =
            normalized.eventType === "assistant_complete"
              ? soundMap.taskComplete
              : normalized.eventType === "process_error" ||
                  normalized.eventType === "process_exit" ||
                  normalized.eventType === "hook_error"
                ? soundMap.error
                : soundMap.waiting;
          playNotificationSound(soundType);
        }
        isPermissionGranted()
          .then((granted) => (granted ? "granted" : requestPermission()))
          .then((permission) => {
            if (permission !== "granted") {
              console.warn("Notification permission is not granted:", permission);
              useAppStore.getState().recordNotificationDelivery({
                channel: "system",
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "suppressed",
                reason: "permission-denied",
                updatedAt: Date.now(),
              });
              message.warning(i18n.t("settings.general.permissionDeniedWarning"));
              return;
            }
            const notificationBody = projectFolder
              ? `${sessionLabel} · ${projectFolder}`
              : sessionLabel;
            return sendSessionNotification(
              normalized.title,
              notificationBody,
              normalized.sessionId,
              normalized.projectPath
            ).then(() => {
              useAppStore.getState().recordNotificationDelivery({
                channel: "system",
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "sent",
                updatedAt: Date.now(),
              });
            });
          })
          .catch((error) => {
            const messageText = error instanceof Error ? error.message : String(error);
            console.warn("Failed to send session notification:", error);
            useAppStore.getState().recordNotificationDelivery({
              channel: "system",
              eventId: normalized.id,
              eventType: normalized.eventType,
              status: "failed",
              error: messageText,
              updatedAt: Date.now(),
            });
            message.warning(
              i18n.t("settings.general.notificationSendFailed", { error: messageText })
            );
          });
      }

      const remoteEventType = getRemoteNotificationEventType(normalized.eventType);
      if (remoteEventType) {
        const agentLabel =
          session?.agentId && isAiAgentId(session.agentId)
            ? getAgentDisplayName(session.agentId)
            : normalized.source || "Krosna";
        const fields = [
          { label: i18n.t("settings.notifications.feishu.card.project"), value: projectFolder ?? normalized.projectPath },
          { label: i18n.t("settings.notifications.feishu.card.task"), value: sessionLabel },
          { label: i18n.t("settings.notifications.feishu.card.agent"), value: agentLabel },
        ];
        if (durationMs !== null) {
          fields.push({
            label: i18n.t("settings.notifications.feishu.card.duration"),
            value: formatNotificationDuration(durationMs, i18n.language),
          });
        }
        fields.push({
          label: i18n.t("settings.notifications.feishu.card.occurredAt"),
          value: new Intl.DateTimeFormat(i18n.language.replace("_", "-"), {
            dateStyle: "short",
            timeStyle: "short",
          }).format(new Date(normalized.createdAt)),
        });

        for (const { id: provider, supported } of REMOTE_NOTIFICATION_PROVIDERS) {
          const channel = remoteNotificationChannels[provider];
          if (!supported || !channel.enabled || !channel.events[remoteEventType]) continue;
          const suppressionReason = getNotificationSuppressionReason({
            enabled: true,
            foreground,
            // Remote notifications should reach the recipient even when the
            // completed session is currently visible in this window.
            suppressWhenForeground: false,
            eventType: normalized.eventType,
            durationMs,
            completionThresholdMs: channel.thresholdMs,
          });
          if (suppressionReason) {
            useAppStore.getState().recordNotificationDelivery({
              channel: provider,
              eventId: normalized.id,
              eventType: normalized.eventType,
              status: "suppressed",
              reason: suppressionReason,
              updatedAt: Date.now(),
            });
            continue;
          }
          void sendRemoteNotification(provider, {
            eventType: remoteEventType,
            title: i18n.t(`settings.notifications.feishu.card.${remoteEventType}`),
            fields,
          })
            .then(() => {
              useAppStore.getState().recordNotificationDelivery({
                channel: provider,
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "sent",
                updatedAt: Date.now(),
              });
            })
            .catch((error: unknown) => {
              const errorText = error instanceof Error ? error.message : String(error);
              console.warn(`Failed to send ${provider} remote notification:`, error);
              useAppStore.getState().recordNotificationDelivery({
                channel: provider,
                eventId: normalized.id,
                eventType: normalized.eventType,
                status: "failed",
                error: errorText,
                updatedAt: Date.now(),
              });
            });
        }
      }    });

    return () => {
      unlistenPromise.then((fn) => fn());
    };
  }, [
    pushSessionEvent,
    notificationEnabled,
    soundEnabled,
    soundMap,
    notificationThresholdMs,
    terminalCompletionNotificationsEnabled,
    terminalCompletionNotificationThresholdMs,
    remoteNotificationChannels,
  ]);

  useEffect(() => {
    const visibleTerminalSessionIds = visibleTerminalSessionKey
      ? visibleTerminalSessionKey.split("\u0000")
      : [];
    for (const tabId of visibleTerminalSessionIds) {
      window.dispatchEvent(
        new CustomEvent(TERMINAL_LAYOUT_SYNC_EVENT, {
          detail: {
            sessionId: tabId,
            reason: sidebarCollapsed ? "sidebar-collapsed" : "layout-updated",
          },
        })
      );
    }
  }, [sidebarCollapsed, visibleTerminalSessionKey, workspaceLayoutKey]);

  const hasTabs = Object.values(panesById).some((pane) => pane.tabIds.length > 0);

  return (
    <Layout className="app-shell h-screen flex flex-col">
      <ApplicationUpdateController />
      <TitleBar />
      {/* Ant Layout 默认按内容计算 flex-basis，工作区只应占用窗口的剩余高度。 */}
      <Layout className="relative min-h-0" style={{ flex: "1 1 0px" }}>
        <PrimarySidebarRail />
        <Sidebar
          collapsed={sidebarCollapsed}
          section={activeSidebarSection}
        />
        <Content className="app-main-content flex flex-col" data-pet-surface="workspace" data-sidebar-attached={!sidebarCollapsed ? "true" : undefined}>
          <WorkspaceSettingsView>
          <div
            className="flex min-h-0 flex-1 flex-col"
            data-local-workbench
            style={{ display: remoteWorkspaceVisible ? "none" : undefined }}
          >
          <div className="app-main-stage flex min-h-0 flex-1 flex-row">
            <div className="app-main-stage-body relative min-h-0 min-w-0 flex-1">
              <div className="h-full min-h-0">
                {windowMode === "project" && hasTabs ? (
                  <WorkspaceLayoutNode node={workspaceLayout.root} />
                ) : windowMode === "project" && activeSession && activeSession.active ? (
                  <Suspense fallback={<WorkspaceContentFallback />}>
                    <Terminal
                      sessionId={activeSession.id}
                      onExit={() => handleExit(activeSession.id)}
                    />
                  </Suspense>
                ) : windowMode === "project" && currentProject ? (
                  <HomePage />
                ) : (
                  <HomePage />
                )}
              </div>
            </div>
            {windowMode === "project" && currentProject ? (
              <AuxiliaryDock
                onRequestTerminal={() => {
                  void handleCreateTerminal(defaultTerminalShell, "auxiliary");
                }}
                onRequestTask={() => {
                  setNewSessionTarget("auxiliary");
                  setNewSessionOpen(true);
                }}
              />
            ) : null}
            <VoiceTrigger
              visible={voiceTriggerVisible && !settingsVisible && !remoteWorkspaceVisible}
              onClick={handleVoiceTrigger}
              onHide={handleHideVoiceTrigger}
              shortcutLabel={voiceShortcut}
              phase={voicePhase}
            />
          </div>
          {windowMode === "project" && currentProject ? <BottomRunnerPanel /> : null}
          </div>
          {showRemoteWorkbench ? (
            <div
              className="flex min-h-0 flex-1 flex-col"
              data-remote-workbench
              style={{ display: remoteWorkspaceVisible ? undefined : "none" }}
            >
              <ErrorBoundary scope="workspace:remote" onClose={() => useRemoteWorkspaceStore.getState().setVisible(false)}>
                <Suspense fallback={<WorkspaceContentFallback />}>
                  <RemoteWorkbenchMain visible={remoteActive} />
                </Suspense>
              </ErrorBoundary>
            </div>
          ) : null}
          </WorkspaceSettingsView>
        </Content>
      </Layout>
      <PixelPetTrack />
      <StatusBar />

      <NewSessionDialog
        open={newSessionOpen}
        creating={creatingSession}
        title={newSessionTarget === "auxiliary" ? i18n.t("auxiliaryDock.newSideTask") : undefined}
        onCancel={() => {
          if (!creatingSession) setNewSessionOpen(false);
        }}
        onCreate={(name, agent, launchOptions, titleSource) =>
          void handleCreateSession(
            name,
            agent,
            launchOptions,
            titleSource,
            true,
            newSessionTarget,
          )
        }
      />
      <Suspense fallback={null}><RemoteWorkspaceModals /></Suspense>
      <CodeNavigation />
      <GlobalTextSearchDialog
        open={globalTextSearchState.open}
        initialScopePath={globalTextSearchState.scopePath}
        onClose={() => setGlobalTextSearchState((state) => ({ ...state, open: false }))}
      />
    </Layout>
  );
}

export default AppLayout;
