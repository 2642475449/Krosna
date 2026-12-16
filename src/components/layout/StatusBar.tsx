import { formatQuotaResetTime } from "@/lib/quotaDateTime";
import { BranchesOutlined, CloseOutlined, DatabaseOutlined, DownOutlined, LoadingOutlined, ReloadOutlined, WarningOutlined } from "@ant-design/icons";
import { listen } from "@tauri-apps/api/event";
import { message, Popover, Tooltip } from "antd";
import type { TFunction } from "i18next";
import { useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import { AgentIcon } from "@/components/AgentIcon";
import { useWorkspaceChromeStore } from "@/store/slices/workspaceChrome";
import { getPetSpriteFrame } from "@/lib/pixelPetSprites";
import { FileStatusDetails, FileStatusPath } from "./FileStatusBar";
import { QuotaUsageRing } from "./QuotaUsageRing";
import { QuotaUsageStatus } from "./QuotaUsageStatus";
import { WorkbenchFeedback } from "./WorkbenchFeedback";
import { GitBranchPanel } from "./sidebar/GitBranchPanel";
import { EMPTY_GIT_STATUS, useGitStatusStore } from "@/store/slices/gitStatus";
import { getSearchIndexStatus, gitCancelCloneTask, inspectAgentClis, rebuildProjectIndex } from "@/lib/api";
import { openSettingsPage } from "@/lib/settingsNavigation";
import { summarizeBackgroundTasks } from "@/lib/backgroundTasks";
import {
  shouldLoadClaudeRateLimits,
  shouldLoadCodexRateLimits,
  shouldLoadQoderUsage,
} from "@/lib/codexUsage";
import { formatAgentVersion, getAgentDisplayName, isAiAgentId } from "@/lib/agents";
import { useProjectLauncher } from "@/hooks/useProjectLauncher";
import { useAppStore } from "@/store";
import { refreshAgentUsage, useAgentUsage } from "@/hooks/useAgentUsage";
import { hasUsageData } from "@/lib/agentUsage";
import type { AiAgentId, AntigravityQuotaWindow, AntigravityUsage, GitCloneEventPayload, GitCloneTask, ProjectSearchIndexStatus, QoderQuotaBucket, QoderUsage } from "@/types";
import { antigravityQuotaLabel, antigravityQuotaPeriodLabel } from "@/lib/antigravityQuota";
const GIT_CLONE_EVENT = "git-clone-task-event";
const SEARCH_INDEX_EVENT = "search-index-status";

function normalizeProjectPath(value: string): string {
  return value.replaceAll("\\", "/").toLocaleLowerCase();
}

function StatusBar() {
  const { t } = useTranslation();
  const { openProject } = useProjectLauncher();
  const sessions = useAppStore((state) => state.sessions);
  const activeSessionId = useAppStore((state) => state.activeSessionId);
  const defaultAgentId = useAppStore((state) => state.defaultAgentId);
  const claudeCliInfo = useAppStore((state) => state.claudeCliInfo);
  const currentProject = useAppStore((state) => state.currentProject);
  const focusedTab = useAppStore((state) => state.focusedTabId ? state.tabsById[state.focusedTabId] : undefined);
  const fileTab = focusedTab?.kind === "file" ? focusedTab : null;
  const gitCloneTasks = useAppStore((state) => state.gitCloneTasks);
  const nativePet = useWorkspaceChromeStore((state) => state.pet);
  const nativeTooltip = useWorkspaceChromeStore((state) => state.tooltip === "pet");
  const pixelPetVisible = useAppStore((state) => state.pixelPetVisible);
  const pixelPetConfig = useAppStore((state) => state.pixelPetConfig);
  const pixelPetFrame = useMemo(() => getPetSpriteFrame("idle", 0, pixelPetConfig), [pixelPetConfig]);
  const togglePixelPetVisible = useAppStore((state) => state.togglePixelPetVisible);
  const upsertGitCloneTask = useAppStore((state) => state.upsertGitCloneTask);
  const removeGitCloneTask = useAppStore((state) => state.removeGitCloneTask);
  const [agentVersion, setAgentVersion] = useState<string | null>(null);
  const [cancellingTaskIds, setCancellingTaskIds] = useState<string[]>([]);
  const [rebuildingIndex, setRebuildingIndex] = useState(false);
  const [branchPopoverOpen, setBranchPopoverOpen] = useState(false);
  const gitStatusEntry = useGitStatusStore(
    (state) => state.entries[currentProject?.path ?? ""] ?? EMPTY_GIT_STATUS,
  );
  const refreshGitStatus = useGitStatusStore((state) => state.refresh);
  const [searchIndexStatus, setSearchIndexStatus] = useState<ProjectSearchIndexStatus | null>(null);
  const [searchIndexStatusProjectPath, setSearchIndexStatusProjectPath] = useState<string | null>(null);
  const [searchIndexStatusError, setSearchIndexStatusError] = useState<string | null>(null);
  const [searchIndexListenerError, setSearchIndexListenerError] = useState<string | null>(null);
  const visibleSearchIndexStatus = currentProject?.path
    && searchIndexStatusProjectPath
    && normalizeProjectPath(currentProject.path) === normalizeProjectPath(searchIndexStatusProjectPath)
    ? searchIndexStatus
    : null;
  const visibleSearchIndexStatusError = currentProject?.path
    && searchIndexStatusProjectPath
    && normalizeProjectPath(currentProject.path) === normalizeProjectPath(searchIndexStatusProjectPath)
    ? searchIndexListenerError ?? searchIndexStatusError
    : null;

  const activeSession = !fileTab ? sessions.find((session) => session.id === activeSessionId) ?? null : null;
  const showCodexUsage = shouldLoadCodexRateLimits(activeSession);
  const showClaudeUsage = shouldLoadClaudeRateLimits(activeSession);
  const claudeUsageSession = showClaudeUsage ? activeSession : null;
  const showQoderUsage = shouldLoadQoderUsage(activeSession);
  const showOpenCodeUsage = activeSession?.active === true && activeSession.agentId === "opencode";
  const showAntigravityUsage = activeSession?.active === true && activeSession.agentId === "antigravity";
  const showGrokUsage = activeSession?.active === true && activeSession.agentId === "grok";
  const { value: openCodeUsage, loading: openCodeUsageLoading, error: openCodeUsageError, refresh: refreshOpenCodeUsage } = useAgentUsage("opencode", showOpenCodeUsage);
  const { value: codexRateLimits, loading: codexUsageLoading, error: codexUsageError, refresh: handleRefreshCodexUsage } = useAgentUsage("codex", showCodexUsage);
  const { value: claudeRateLimits, loading: claudeUsageLoading, error: claudeUsageError, refresh: handleRefreshClaudeUsage } = useAgentUsage("claude", showClaudeUsage && Boolean(claudeUsageSession), claudeUsageSession?.id);
  const { value: qoderUsage, loading: qoderUsageLoading, error: qoderUsageError, refresh: handleRefreshQoderUsage } = useAgentUsage("qoder", showQoderUsage);
  const { value: antigravityUsage, loading: antigravityUsageLoading, error: antigravityUsageError, refresh: handleRefreshAntigravityUsage } = useAgentUsage("antigravity", showAntigravityUsage);
  const { value: grokUsage, loading: grokUsageLoading, error: grokUsageError, refresh: handleRefreshGrokUsage } = useAgentUsage("grok", showGrokUsage);
  const grokSessionActivityKey = showGrokUsage
    ? `${activeSession?.id ?? ""}:${activeSession?.status ?? ""}:${activeSession?.statusRevision ?? 0}:${activeSession?.lastActivityAt ?? 0}`
    : null;

  useEffect(() => {
    if (!grokSessionActivityKey) return;
    // Grok 在会话启动或对话结束后数秒内将最新 credits 配置写入 unified.jsonl；
    // 通过非强制检查配合后端文件元数据变更校验，可及时更新状态栏而不重复扫描未变化日志。
    const timers = [2_000, 6_000].map((delay) =>
      setTimeout(() => {
        if (document.visibilityState !== "hidden") {
          void refreshAgentUsage("grok", undefined, false);
        }
      }, delay),
    );
    return () => {
      for (const timer of timers) clearTimeout(timer);
    };
  }, [grokSessionActivityKey]);
  const effectiveAgentId = useMemo<AiAgentId | null>(() => {
    if (isAiAgentId(activeSession?.agentId)) {
      return activeSession.agentId;
    }
    return fileTab ? null : defaultAgentId;
  }, [activeSession?.agentId, defaultAgentId, fileTab]);

  useEffect(() => {
    if (!effectiveAgentId) {
      setAgentVersion(null);
      return;
    }

    let disposed = false;
    const cachedClaudeVersion = effectiveAgentId === "claude" ? claudeCliInfo?.version ?? null : null;
    setAgentVersion(cachedClaudeVersion);

    void inspectAgentClis()
      .then((agents) => {
        if (disposed) return;
        const currentAgent = agents.find((agent) => agent.id === effectiveAgentId && agent.installed) ?? null;
        const currentVersion = currentAgent?.version ?? cachedClaudeVersion;
        setAgentVersion(currentVersion);

        if (!currentVersion) {
          void inspectAgentClis({ forceRefresh: true })
            .then((freshAgents) => {
              if (disposed) return;
              const freshAgent = freshAgents.find((agent) => agent.id === effectiveAgentId && agent.installed) ?? null;
              setAgentVersion(freshAgent?.version ?? cachedClaudeVersion);
            })
            .catch((error) => {
              console.error("Failed to refresh agent version for status bar:", error);
            });
        }
      })
      .catch((error) => {
        console.error("Failed to inspect agents for status bar:", error);
        if (!disposed) {
          setAgentVersion(cachedClaudeVersion);
        }
      });

    return () => {
      disposed = true;
    };
  }, [claudeCliInfo?.version, effectiveAgentId]);

  useEffect(() => {
    const projectPath = currentProject?.path ?? null;
    if (!projectPath || gitStatusEntry.isRepo !== null || gitStatusEntry.loading) return;
    void refreshGitStatus(projectPath);
  }, [currentProject?.path, gitStatusEntry.isRepo, gitStatusEntry.loading, refreshGitStatus]);

  useEffect(() => {
    const projectPath = currentProject?.path ?? null;
    setSearchIndexStatus(null);
    setSearchIndexStatusProjectPath(null);
    setSearchIndexStatusError(null);
    setSearchIndexListenerError(null);
    if (!projectPath) return;

    let disposed = false;
    let cleanup: (() => void) | undefined;

    void listen<ProjectSearchIndexStatus>(SEARCH_INDEX_EVENT, (event) => {
      if (disposed) return;
      if (normalizeProjectPath(event.payload.projectPath) !== normalizeProjectPath(projectPath)) return;
      setSearchIndexStatus(event.payload);
      setSearchIndexStatusProjectPath(projectPath);
      setSearchIndexStatusError(null);
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else {
          cleanup = unlisten;
          setSearchIndexListenerError(null);
        }
      })
      .catch((error) => {
        if (disposed) return;
        const detail = error instanceof Error ? error.message : String(error);
        console.error("Failed to listen for search index progress:", error);
        setSearchIndexStatusProjectPath(projectPath);
        setSearchIndexListenerError(detail);
      });

    void getSearchIndexStatus(projectPath)
      .then((status) => {
        if (disposed) return;
        setSearchIndexStatus(status);
        setSearchIndexStatusProjectPath(projectPath);
        setSearchIndexStatusError(null);
      })
      .catch((error) => {
        if (disposed) return;
        const detail = error instanceof Error ? error.message : String(error);
        console.error("Failed to load search index progress:", error);
        setSearchIndexStatusProjectPath(projectPath);
        setSearchIndexStatusError(detail);
      });

    return () => {
      disposed = true;
      cleanup?.();
    };
  }, [currentProject?.path]);

  const indexNeedsPolling = visibleSearchIndexStatus?.enabled === true
    && ["preflight", "building", "stale"].includes(visibleSearchIndexStatus.state);

  useEffect(() => {
    const projectPath = currentProject?.path ?? null;
    if (!projectPath || !indexNeedsPolling) return;
    let disposed = false;
    const timer = window.setInterval(() => {
      void getSearchIndexStatus(projectPath)
        .then((status) => {
          if (disposed) return;
          setSearchIndexStatus(status);
          setSearchIndexStatusProjectPath(projectPath);
          setSearchIndexStatusError(null);
        })
        .catch((error) => {
          if (disposed) return;
          setSearchIndexStatusProjectPath(projectPath);
          setSearchIndexStatusError(error instanceof Error ? error.message : String(error));
        });
    }, 1000);
    return () => {
      disposed = true;
      window.clearInterval(timer);
    };
  }, [currentProject?.path, indexNeedsPolling]);

  const agentDisplayName = effectiveAgentId ? getAgentDisplayName(effectiveAgentId) : "";
  const versionLabel = effectiveAgentId && agentVersion
    ? `${agentDisplayName} ${formatAgentVersion(agentVersion, agentDisplayName)}`
    : effectiveAgentId
      ? agentDisplayName
      : "";
  const cloneTasks = [...gitCloneTasks].reverse();
  const activeCloneTask = cloneTasks[0] ?? null;
  const backgroundTaskSummary = summarizeBackgroundTasks(
    cloneTasks,
    visibleSearchIndexStatus,
    visibleSearchIndexStatusError,
  );

  useEffect(() => {
    let disposed = false;
    let cleanup: (() => void) | undefined;

    void listen<GitCloneEventPayload>(GIT_CLONE_EVENT, async (event) => {
      const payload = event.payload;
      const nextTask: GitCloneTask = {
        taskId: payload.taskId,
        status: payload.status,
        projectPath: payload.projectPath,
        directoryName: payload.directoryName,
        remoteUrl: payload.remoteUrl,
        stage: payload.stage ?? null,
        progressPercent: payload.progressPercent ?? null,
        current: payload.current ?? null,
        total: payload.total ?? null,
        transferred: payload.transferred ?? null,
        speed: payload.speed ?? null,
        detail: payload.detail ?? null,
        error: payload.error ?? null,
      };

      upsertGitCloneTask(nextTask);

      if (disposed) {
        return;
      }

      if (payload.status === "completed") {
        try {
          await openProject(payload.projectPath);
        } catch (error) {
          console.error("Failed to open cloned project window:", error);
          message.error(t("sidebar.projectWindowOpenFailed"));
        } finally {
          removeGitCloneTask(payload.taskId);
        }
        return;
      }

      if (payload.status === "failed") {
        message.error(payload.error || t("projectLauncher.cloneFailed"));
        removeGitCloneTask(payload.taskId);
        setCancellingTaskIds((current) => current.filter((item) => item !== payload.taskId));
      }

      if (payload.status === "cancelled") {
        removeGitCloneTask(payload.taskId);
        setCancellingTaskIds((current) => current.filter((item) => item !== payload.taskId));
      }
    })
      .then((unlisten) => {
        if (disposed) {
          unlisten();
          return;
        }
        cleanup = unlisten;
      })
      .catch((error) => {
        console.error("Failed to listen for clone progress:", error);
      });

    return () => {
      disposed = true;
      cleanup?.();
    };
  }, [openProject, removeGitCloneTask, upsertGitCloneTask]);

  const indexHasError = Boolean(visibleSearchIndexStatusError)
    || visibleSearchIndexStatus?.state === "failed"
    || visibleSearchIndexStatus?.state === "unsupported";
  const indexErrorDetail = visibleSearchIndexStatusError
    || visibleSearchIndexStatus?.error
    || (indexHasError ? t("statusBar.backgroundTasks.unknownError") : null);
  const indexStateLabel = visibleSearchIndexStatusError
    ? t("statusBar.backgroundTasks.unavailable")
    : t(`statusBar.backgroundTasks.${visibleSearchIndexStatus?.state ?? "unavailable"}`, {
        defaultValue: visibleSearchIndexStatus?.state ?? "unavailable",
      });
  const indexMetaLabel = visibleSearchIndexStatus?.totalFiles != null
    ? t("statusBar.backgroundTasks.files", {
        processed: visibleSearchIndexStatus.processedFiles,
        total: visibleSearchIndexStatus.totalFiles,
      })
    : visibleSearchIndexStatus
      ? t("statusBar.backgroundTasks.discoveredFiles", {
          count: visibleSearchIndexStatus.processedFiles,
        })
      : t("statusBar.backgroundTasks.unavailable");
  const cloneCompactProgress = activeCloneTask?.progressPercent != null
    ? `${activeCloneTask.progressPercent}%`
    : t("statusBar.backgroundTasks.pending");
  const indexCompactProgress = !indexHasError && backgroundTaskSummary.indexProgressPercent != null
    ? `${backgroundTaskSummary.indexProgressPercent}%`
    : indexStateLabel;
  const compactTaskMeta = backgroundTaskSummary.totalCount > 1
    ? null : activeCloneTask ? cloneCompactProgress : indexCompactProgress;
  const indexTargetName = currentProject?.name ?? t("statusBar.backgroundTasks.searchIndex");
  const indexTaskTitle = indexHasError
    ? t("statusBar.backgroundTasks.indexFailed", { name: indexTargetName })
    : t("statusBar.backgroundTasks.indexing", { name: indexTargetName });
  const compactTaskTitle = backgroundTaskSummary.totalCount > 1
    ? t("statusBar.backgroundTasks.multiple", { count: backgroundTaskSummary.totalCount })
    : activeCloneTask
      ? t("projectLauncher.backgroundCloning", { name: activeCloneTask.directoryName })
      : indexTaskTitle;
  const handleRetrySearchIndex = () => {
    const projectPath = currentProject?.path;
    if (!projectPath || rebuildingIndex) return;
    setRebuildingIndex(true);
    setSearchIndexStatusError(null);
    setSearchIndexListenerError(null);
    void rebuildProjectIndex(projectPath)
      .then((status) => {
        setSearchIndexStatus(status);
        setSearchIndexStatusProjectPath(projectPath);
      })
      .catch((error) => {
        const detail = error instanceof Error ? error.message : String(error);
        setSearchIndexStatusProjectPath(projectPath);
        setSearchIndexStatusError(detail);
        message.error(detail);
      })
      .finally(() => {
        setRebuildingIndex(false);
      });
  };
  const backgroundTaskPopoverContent = backgroundTaskSummary.totalCount > 0 ? (
    <div className="app-bg-tasks-popover overflow-hidden">
      <div className="app-bg-tasks-header flex items-center justify-between px-3 py-2">
        <span className="app-bg-tasks-title text-[12px] font-medium">
          {t("statusBar.backgroundTasks.title")}
        </span>
        <span className="app-bg-tasks-meta text-[12px]">
          {t("statusBar.backgroundTasks.count", { count: backgroundTaskSummary.totalCount })}
        </span>
      </div>
      <div className="app-thin-scrollbar max-h-[420px] overflow-y-auto px-3 py-2">
        {backgroundTaskSummary.indexVisible ? (
          <div className="px-1 py-2.5">
            <div className="flex items-center gap-2">
              {indexHasError ? (
                <WarningOutlined className="app-bg-tasks-icon text-[12px]" data-error="true" />
              ) : (
                <DatabaseOutlined className="app-bg-tasks-icon text-[12px]" />
              )}
              <span
                className="app-bg-tasks-title min-w-0 flex-1 truncate text-[13px] font-medium"
                title={currentProject?.path}
              >
                {indexTaskTitle}
              </span>
              <span
                className="app-bg-tasks-status shrink-0 text-[12px]"
                data-error={indexHasError ? "true" : undefined}
              >
                {indexStateLabel}
              </span>
            </div>
            {!indexHasError ? (
              <div className="app-bg-tasks-progress-track mt-2 h-[3px] overflow-hidden rounded-full">
                <div
                  className="app-bg-tasks-progress-fill h-full rounded-full transition-[width] duration-150"
                  style={{ width: `${Math.max(backgroundTaskSummary.indexProgressPercent ?? 8, 8)}%` }}
                />
              </div>
            ) : null}
            {indexHasError && indexErrorDetail ? (
              <div
                className="app-bg-tasks-error-box mt-2 rounded-[6px] px-2.5 py-2 text-[12px] leading-snug break-words"
                title={indexErrorDetail}
              >
                {indexErrorDetail}
              </div>
            ) : null}
            {!visibleSearchIndexStatusError ? (
              <div
                className="app-bg-tasks-meta mt-2 truncate text-[12px]"
                title={indexMetaLabel}
              >
                {indexMetaLabel}
              </div>
            ) : null}
            {currentProject?.path ? (
              <div
                className="app-bg-tasks-meta mt-1 truncate font-mono text-[12px]"
                title={currentProject.path}
              >
                {currentProject.path}
              </div>
            ) : null}
            {indexHasError ? (
              <div className="mt-2.5 flex flex-wrap items-center gap-2">
                {currentProject?.path && visibleSearchIndexStatus?.state !== "unsupported" ? (
                  <button
                    type="button"
                    className="app-bg-tasks-btn-primary inline-flex min-h-[24px] items-center gap-1.5 px-2.5 text-[12px] font-medium disabled:opacity-50"
                    disabled={rebuildingIndex}
                    onClick={handleRetrySearchIndex}
                  >
                    <ReloadOutlined spin={rebuildingIndex} className="text-[12px]" />
                    <span>{t("statusBar.backgroundTasks.retryIndex")}</span>
                  </button>
                ) : null}
                <button
                  type="button"
                  className="app-bg-tasks-btn-default inline-flex min-h-[24px] items-center px-2.5 text-[12px]"
                  onClick={() => openSettingsPage("searchIndex")}
                >
                  {t("statusBar.backgroundTasks.openIndexSettings")}
                </button>
              </div>
            ) : null}
          </div>
        ) : null}
        {cloneTasks.map((task, index) => {
          const taskStageLabel = task.stage
            ? t(`projectLauncher.cloneStages.${task.stage}`, { defaultValue: task.stage })
            : t("projectLauncher.cloning");
          const taskMetaLabel = [
            task.progressPercent != null ? `${task.progressPercent}%` : null,
            task.current != null && task.total != null ? `${task.current}/${task.total}` : null,
            task.transferred,
            task.speed,
          ].filter(Boolean).join(" · ");
          const taskSource = simplifyRemoteUrl(task.remoteUrl) || task.projectPath;
          const showTopDivider = !(index === 0 && !backgroundTaskSummary.indexVisible);

          return (
            <div
              key={task.taskId}
              className={`px-1 py-2.5${showTopDivider ? " app-bg-tasks-item-divider" : ""}`}
            >
              <div className="flex items-center gap-2">
                <LoadingOutlined className="app-bg-tasks-icon text-[12px]" />
                <span
                  className="app-bg-tasks-title min-w-0 flex-1 truncate text-[13px] font-medium"
                  title={task.directoryName}
                >
                  {task.directoryName}
                </span>
                <span className="app-bg-tasks-status shrink-0 text-[12px]">
                  {taskStageLabel}
                </span>
                <button
                  type="button"
                  className="app-bg-tasks-cancel-btn flex h-6 w-6 shrink-0 items-center justify-center"
                  disabled={cancellingTaskIds.includes(task.taskId)}
                  aria-label={t("projectLauncher.cancelTask")}
                  title={t("projectLauncher.cancelTask")}
                  onClick={(event) => {
                    event.preventDefault();
                    event.stopPropagation();
                    setCancellingTaskIds((current) =>
                      current.includes(task.taskId) ? current : [...current, task.taskId]
                    );
                    void gitCancelCloneTask(task.taskId).catch((error) => {
                      setCancellingTaskIds((current) => current.filter((item) => item !== task.taskId));
                      message.error(error instanceof Error ? error.message : String(error));
                    });
                  }}
                >
                  <CloseOutlined className="text-[12px]" />
                </button>
              </div>
              <div className="app-bg-tasks-progress-track mt-2 h-[3px] overflow-hidden rounded-full">
                <div
                  className="app-bg-tasks-progress-fill h-full rounded-full transition-[width] duration-150"
                  style={{ width: `${Math.max(task.progressPercent ?? 8, 8)}%` }}
                />
              </div>
              <div className="app-bg-tasks-meta mt-2 flex items-center gap-2 text-[12px]">
                <span className="truncate">{taskMetaLabel || t("projectLauncher.cloning")}</span>
              </div>
              <div
                className="app-bg-tasks-meta mt-1 truncate font-mono text-[12px]"
                title={taskSource}
              >
                {t("projectLauncher.cloneSource")}: {taskSource}
              </div>
            </div>
          );
        })}
      </div>
      {backgroundTaskSummary.concurrent ? (
        <div className="app-bg-tasks-hint px-3 py-2 text-[12px]">
          {t("statusBar.backgroundTasks.concurrentHint")}
        </div>
      ) : null}
    </div>
  ) : null;

  return (
    <div
      data-pet-surface="statusbar"
      className={`app-shell-chrome app-statusbar h-[28px] pr-3 flex shrink-0 items-center justify-between gap-3 text-[12px]${fileTab ? " pl-3 app-statusbar-file" : " pl-[6px]"}`}
      style={{
        background: "transparent",
        color: "var(--cs-text-tertiary)",
      }}
    >
      <div className="flex h-full min-w-0 flex-1 items-center justify-start">
        <WorkbenchFeedback>
        {fileTab && <FileStatusPath path={fileTab.resourceId} projectPath={currentProject?.path} />}
        <div className="app-statusbar-quotas flex min-w-0 items-center gap-1 overflow-x-auto">
          {showCodexUsage && <QuotaUsageStatus agentId="codex" limits={codexRateLimits} isLoading={codexUsageLoading} error={codexUsageError} onRefresh={handleRefreshCodexUsage} />}
          {showClaudeUsage && <QuotaUsageStatus agentId="claude" limits={claudeRateLimits} isLoading={claudeUsageLoading} error={claudeUsageError} onRefresh={() => { if (claudeUsageSession) handleRefreshClaudeUsage(); }} />}
          {showAntigravityUsage && <AntigravityUsageStatus usage={antigravityUsage} isLoading={antigravityUsageLoading} error={antigravityUsageError} onRefresh={handleRefreshAntigravityUsage} />}
          {showQoderUsage && <QoderUsageStatus usage={qoderUsage} isLoading={qoderUsageLoading} error={qoderUsageError} onRefresh={handleRefreshQoderUsage} />}
          {showOpenCodeUsage && <QuotaUsageStatus agentId="opencode" limits={openCodeUsage} isLoading={openCodeUsageLoading} error={openCodeUsageError} onRefresh={refreshOpenCodeUsage} />}
          {showGrokUsage && <QuotaUsageStatus agentId="grok" limits={grokUsage} isLoading={grokUsageLoading} error={grokUsageError} onRefresh={handleRefreshGrokUsage} />}
        </div>
        </WorkbenchFeedback>
      </div>
      <div className="app-statusbar-right flex min-w-0 items-center justify-end gap-3">
        {backgroundTaskSummary.totalCount > 0 ? (
          <Popover
            trigger={["click"]}
            placement="topRight"
            content={backgroundTaskPopoverContent}
            arrow={false}
            styles={{ container: { padding: 0 } }}
            getPopupContainer={() => document.body}
          >
            <button
              type="button"
              className="app-statusbar-task flex min-h-[24px] min-w-0 items-center gap-2 px-1 text-left transition-colors"
              aria-label={compactTaskMeta ? `${compactTaskTitle} (${compactTaskMeta})` : compactTaskTitle}
              title={backgroundTaskSummary.concurrent
                ? t("statusBar.backgroundTasks.concurrentHint")
                : activeCloneTask?.remoteUrl || activeCloneTask?.projectPath || currentProject?.path}
            >
              {indexHasError && !activeCloneTask ? (
                <WarningOutlined className="app-bg-tasks-icon text-[12px]" data-error="true" />
              ) : backgroundTaskSummary.indexVisible && !activeCloneTask ? (
                <DatabaseOutlined className="app-bg-tasks-icon text-[12px]" />
              ) : (
                <LoadingOutlined className="app-bg-tasks-icon text-[12px]" />
              )}
              <div className="flex min-w-0 flex-1 flex-col justify-center">
                <div className="flex min-w-0 items-center gap-2 leading-none">
                  <span className="app-statusbar-task-label truncate">
                    {compactTaskTitle}
                  </span>
                </div>
                <div className="mt-1 flex h-[2px] gap-[2px] overflow-hidden rounded-full">
                  {activeCloneTask ? (
                    <div className="app-statusbar-task-track h-full flex-1 overflow-hidden rounded-full">
                      <div
                        className="app-statusbar-task-fill h-full rounded-full transition-[width] duration-150"
                        style={{ width: `${Math.max(activeCloneTask.progressPercent ?? 8, 8)}%` }}
                      />
                    </div>
                  ) : null}
                  {backgroundTaskSummary.indexVisible ? (
                    <div className="app-statusbar-task-track h-full flex-1 overflow-hidden rounded-full">
                      <div
                        className="app-statusbar-task-fill h-full rounded-full transition-[width] duration-150"
                        data-error={indexHasError ? "true" : undefined}
                        style={{ width: `${indexHasError ? 100 : Math.max(backgroundTaskSummary.indexProgressPercent ?? 8, 8)}%` }}
                      />
                    </div>
                  ) : null}
                </div>
              </div>
              {compactTaskMeta ? (
                <span className="app-statusbar-task-meta max-w-[96px] truncate text-[12px] leading-none">
                  {compactTaskMeta}
                </span>
              ) : null}
            </button>
          </Popover>
        ) : null}
        {backgroundTaskSummary.totalCount > 0 && (fileTab || versionLabel) ? <span className="app-statusbar-divider" aria-hidden="true" /> : null}
        {currentProject?.path && gitStatusEntry.isRepo ? (
          <>
            <GitBranchPanel
              projectPath={currentProject.path}
              currentBranch={gitStatusEntry.branchInfo?.branchName || t("sidebar.gitDetached")}
              visible={branchPopoverOpen}
              onVisibleChange={setBranchPopoverOpen}
              placement="topRight"
              onBranchChanged={async () => {
                if (currentProject?.path) {
                  await refreshGitStatus(currentProject.path);
                }
              }}
            >
              <button
                type="button"
                className="app-statusbar-git-trigger"
                data-open={branchPopoverOpen ? "true" : "false"}
                aria-expanded={branchPopoverOpen}
                aria-haspopup="listbox"
                aria-controls="git-branch-listbox"
                aria-label={t("sidebar.gitBranchSwitchHint")}
                title={gitStatusEntry.branchInfo?.branchName || t("sidebar.gitDetached")}
              >
                <BranchesOutlined className="shrink-0 text-[12px]" />
                <span className="max-w-[150px] truncate font-mono text-[12px] leading-none">
                  {gitStatusEntry.branchInfo?.branchName || t("sidebar.gitDetached")}
                </span>
                {(gitStatusEntry.branchInfo?.ahead ?? 0) > 0 && (
                  <span className="font-mono text-[10px] tabular-nums text-[var(--cs-success)]">
                    ↑{gitStatusEntry.branchInfo?.ahead}
                  </span>
                )}
                {(gitStatusEntry.branchInfo?.behind ?? 0) > 0 && (
                  <span className="font-mono text-[10px] tabular-nums text-[var(--cs-error)]">
                    ↓{gitStatusEntry.branchInfo?.behind}
                  </span>
                )}
                <DownOutlined className="app-statusbar-git-chevron" />
              </button>
            </GitBranchPanel>
            <span className="app-statusbar-divider" aria-hidden="true" />
          </>
        ) : null}
        {fileTab ? <FileStatusDetails tabId={fileTab.id} path={fileTab.resourceId} /> : <span
          className="min-w-0 max-w-[360px] truncate text-[12px]"
          title={versionLabel}
          data-gpui-label
        >
          {versionLabel}
        </span>}
        <span className="app-statusbar-divider" aria-hidden="true" />
        <Tooltip
          title={pixelPetVisible ? t("statusBar.pixelPet.hide") : t("statusBar.pixelPet.show")}
          open={nativePet ? nativeTooltip : undefined}
        >
          <button
            type="button"
            data-gpui-control
            onClick={togglePixelPetVisible}
            aria-label={pixelPetVisible ? t("statusBar.pixelPet.hide") : t("statusBar.pixelPet.show")}
            aria-pressed={pixelPetVisible}
            className="app-statusbar-pet flex h-5 w-5 shrink-0 items-center justify-center rounded border-0 bg-transparent transition-opacity"
          >
            {!nativePet && <svg
              width="18"
              height="18"
              viewBox={`0 0 ${pixelPetFrame[0]?.length ?? 16} ${pixelPetFrame.length}`}
              fill="none"
              shapeRendering="crispEdges"
              aria-hidden="true"
            >
              {pixelPetFrame.flatMap((row, y) => Array.from(row, (pixel, x) => (
                pixel !== "." && pixelPetConfig.palette[pixel]
                  ? <rect key={`${x}-${y}`} x={x} y={y} width="1" height="1" fill={pixelPetConfig.palette[pixel]} />
                  : null
              )))}
            </svg>}
          </button>
        </Tooltip>
      </div>
    </div>
  );
}

function QoderUsageStatus({
  usage,
  isLoading,
  error,
  onRefresh,
}: {
  usage: QoderUsage | null;
  isLoading: boolean;
  error: string | null;
  onRefresh: () => void;
}) {
  const { t, i18n } = useTranslation();
  const hasData = hasUsageData(usage);
  const statusError = error ?? usage?.error
    ?? (usage?.status === "unavailable" ? t("statusBar.qoderUsage.unavailable") : null);
  const usedPercent = qoderUsedPercentage(usage);
  const remaining = usedPercent == null ? null : Math.max(0, Math.min(100, Math.round(100 - usedPercent)));
  const summary = hasData && remaining != null
    ? t("statusBar.qoderUsage.summary", { value: remaining })
    : t("statusBar.qoderUsage.title");

  const popoverContent = (
    <div
      className="app-overlay-surface w-[300px] overflow-hidden"
    >
      <div
        className="flex items-center justify-between gap-3 px-3 py-2"
        style={{ borderBottom: "1px solid color-mix(in srgb, var(--cs-border-sidebar) 82%, transparent)" }}
      >
        <div className="flex min-w-0 items-center gap-2">
          <AgentIcon agentId="qoder" size={20} />
          <div className="min-w-0">
            <div className="truncate text-[12px] font-medium" style={{ color: "var(--cs-text-primary)" }}>
              {t("statusBar.qoderUsage.title")}
            </div>
            <div className="text-[10px]" style={{ color: "var(--cs-text-tertiary)" }}>
              {statusError && hasData ? `${t("statusBar.usage.stale")} · ` : ""}
              {usage?.updatedAt ? formatUpdatedAt(usage.updatedAt, t) : t("statusBar.qoderUsage.pending")}
            </div>
          </div>
        </div>
        <button
          type="button"
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[5px] transition-colors"
          style={{ color: "var(--cs-text-tertiary)", background: "transparent", border: 0 }}
          disabled={isLoading}
          title={t("common.refresh")}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            onRefresh();
          }}
        >
          {isLoading ? <LoadingOutlined style={{ fontSize: 12 }} /> : <ReloadOutlined style={{ fontSize: 12 }} />}
        </button>
      </div>

      <div className="space-y-3 px-3 py-3">
        {hasData ? (
          <>
            {usage?.userQuota ? (
              <QoderQuotaRow label={t("statusBar.qoderUsage.planCredits")} quota={usage.userQuota} />
            ) : null}
            {usage?.addOnQuota ? (
              <QoderQuotaRow label={t("statusBar.qoderUsage.addOnCredits")} quota={usage.addOnQuota} />
            ) : null}
            {usage?.orgResourcePackage ? (
              <QoderQuotaRow label={t("statusBar.qoderUsage.orgCredits")} quota={usage.orgResourcePackage} />
            ) : null}
          </>
        ) : (
          <div className="flex items-start gap-2 text-[12px]" style={{ color: "var(--cs-text-tertiary)" }}>
            {isLoading ? <LoadingOutlined style={{ fontSize: 12, marginTop: 2 }} /> : <WarningOutlined style={{ fontSize: 12, marginTop: 2 }} />}
            <span>{statusError || t("statusBar.qoderUsage.unavailable")}</span>
          </div>
        )}

        <div
          className="space-y-1 border-t pt-2 text-[11px]"
          style={{ borderColor: "color-mix(in srgb, var(--cs-border-sidebar) 76%, transparent)" }}
        >
          <QoderMetaRow label={t("statusBar.qoderUsage.plan")} value={usage?.userType ?? "—"} />
          <QoderMetaRow label={t("statusBar.qoderUsage.account")} value={usage?.accountLabel ?? "—"} />
          {usage?.expiresAt ? (
            <QoderMetaRow
              label={t("statusBar.qoderUsage.expiresAt")}
              value={new Intl.DateTimeFormat(i18n.language, { dateStyle: "medium" }).format(usage.expiresAt)}
            />
          ) : null}
          {statusError && hasData ? (
            <div className="flex items-start gap-1.5" style={{ color: "var(--cs-text-tertiary)" }}>
              <WarningOutlined style={{ fontSize: 11, marginTop: 2 }} />
              <span className="min-w-0 break-words">{statusError}</span>
            </div>
          ) : null}
        </div>
      </div>
    </div>
  );

  return (
    <Popover
      trigger={["click"]}
      placement="topLeft"
      content={popoverContent}
      arrow={false}

      styles={{ container: { padding: 0, background: "transparent", boxShadow: "none", border: 0 } }}
      getPopupContainer={() => document.body}
    >
      <button
        type="button"
        className="flex h-7 shrink-0 items-center justify-start gap-2 rounded-[5px] px-2 text-left text-[13px] font-medium leading-none transition-colors"
        style={{ background: "transparent", border: 0, color: hasData ? "var(--cs-text-secondary)" : "var(--cs-text-tertiary)" }}
        title={summary}
      >
        <AgentIcon agentId="qoder" size={20} />
        {hasData && remaining != null ? <QuotaUsageRing label={t("statusBar.qoderUsage.title")} remaining={remaining} /> : <span className="truncate tabular-nums">{summary}</span>}
      </button>
    </Popover>
  );
}

function QoderQuotaRow({ label, quota }: { label: string; quota: QoderQuotaBucket }) {
  const { t } = useTranslation();
  const total = quota.total ?? quota.cap;
  const percentage = quota.percentage ?? (total && quota.used != null ? quota.used / total * 100 : null);
  const remaining = percentage == null ? null : Math.max(0, Math.min(100, Math.round(100 - percentage)));
  const barColor = remaining == null ? "var(--cs-text-tertiary)" : codexUsageBarColor(remaining);
  const detail = quota.used != null && total != null
    ? t("statusBar.qoderUsage.usedTotal", { used: formatCreditValue(quota.used), total: formatCreditValue(total) })
    : quota.remaining != null
      ? t("statusBar.qoderUsage.remainingCredits", { value: formatCreditValue(quota.remaining) })
      : "—";

  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between gap-3 text-[12px]">
        <span className="font-medium" style={{ color: "var(--cs-text-primary)" }}>{label}</span>
        <span className="tabular-nums" style={{ color: "var(--cs-text-secondary)" }}>{detail}</span>
      </div>
      <div className="h-[6px] overflow-hidden rounded-full" style={{ background: "color-mix(in srgb, var(--cs-text-tertiary) 24%, transparent)" }}>
        <div className="h-full rounded-full" style={{ width: `${remaining ?? 0}%`, background: barColor }} />
      </div>
    </div>
  );
}

function QoderMetaRow({ label, value }: { label: string; value: string }) {
  return (
    <div className="flex items-center justify-between gap-3">
      <span style={{ color: "var(--cs-text-tertiary)" }}>{label}</span>
      <span className="min-w-0 truncate text-right" style={{ color: "var(--cs-text-secondary)" }} title={value}>{value}</span>
    </div>
  );
}

function qoderUsedPercentage(usage: QoderUsage | null): number | null {
  return usage?.totalUsagePercentage
    ?? usage?.userQuota?.percentage
    ?? null;
}

function formatCreditValue(value: number): string {
  return new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 }).format(value);
}

export function AntigravityUsageStatus({
  usage,
  isLoading,
  error,
  onRefresh,
}: {
  usage: AntigravityUsage | null;
  isLoading: boolean;
  error: string | null;
  onRefresh: () => void;
}) {
  const { t } = useTranslation();
  const [, setClock] = useState(0);
  useEffect(() => {
    const timer = setInterval(() => setClock((n) => n + 1), 30_000);
    return () => clearInterval(timer);
  }, []);
  const hasData = Boolean(usage && hasUsageData(usage));
  const compactWindows = hasData ? usage?.windows ?? [] : [];
  const summary = t("statusBar.antigravityUsage.title");
  const accessibleSummary = compactWindows.map((window) => {
    const remaining = Number.isFinite(window.remainingPercent)
      ? Math.max(0, Math.min(100, Math.round(window.remainingPercent)))
      : 0;
    return `${antigravityQuotaLabel(window, t)} · ${t("statusBar.codexUsage.remaining", { value: remaining })}`;
  }).join("; ");
  const statusError = error ?? usage?.error;
  const updatedAt = usage?.updatedAt != null && Number.isFinite(usage.updatedAt) && usage.updatedAt > 0
    ? usage.updatedAt
    : null;

  const content = (
    <div
      className="app-overlay-surface w-[300px] max-w-[calc(100vw-24px)] overflow-hidden"
    >
      <div
        className="flex items-center justify-between gap-3 px-3 py-2"
        style={{ borderBottom: "1px solid color-mix(in srgb, var(--cs-border-sidebar) 82%, transparent)" }}
      >
        <div className="flex min-w-0 items-center gap-2">
          <AgentIcon agentId="antigravity" size={20} />
          <div className="min-w-0">
            <div className="truncate text-[12px] font-medium" style={{ color: "var(--cs-text-primary)" }}>
              {t("statusBar.antigravityUsage.title")}
            </div>
            <div className="text-[10px]" style={{ color: "var(--cs-text-tertiary)" }}>
              {statusError && hasData ? `${t("statusBar.usage.stale")} · ` : ""}
              {updatedAt ? formatUpdatedAt(updatedAt, t) : t("statusBar.antigravityUsage.pending")}
            </div>
          </div>
        </div>
        <button
          type="button"
          className="flex h-6 w-6 shrink-0 items-center justify-center rounded-[5px] transition-colors"
          style={{
            color: "var(--cs-text-tertiary)",
            background: "transparent",
            border: 0,
            cursor: isLoading ? "wait" : "pointer",
          }}
          disabled={isLoading}
          title={t("common.refresh")}
          aria-label={t("common.refresh")}
          onClick={(event) => {
            event.preventDefault();
            event.stopPropagation();
            onRefresh();
          }}
        >
          {isLoading ? <LoadingOutlined style={{ fontSize: 12 }} /> : <ReloadOutlined style={{ fontSize: 12 }} />}
        </button>
      </div>
      <div className="app-thin-scrollbar max-h-[65vh] space-y-3 overflow-y-auto px-3 py-3">
        {hasData && usage ? usage.windows.map((window) => (
          <AntigravityUsageWindowRow key={window.id} window={window} />
        )) : (
          <div className="flex items-start gap-2 text-[12px]" style={{ color: "var(--cs-text-tertiary)" }}>
            <span className="mt-0.5 shrink-0">{isLoading ? <LoadingOutlined /> : <WarningOutlined />}</span>
            <span className="min-w-0 flex-1 break-words">{statusError || t("statusBar.antigravityUsage.unavailable")}</span>
          </div>
        )}
        {statusError && hasData ? (
          <div className="flex items-start gap-1.5 border-t pt-2 text-[11px]" style={{ borderColor: "color-mix(in srgb, var(--cs-border-sidebar) 76%, transparent)", color: "var(--cs-text-tertiary)" }}>
            <WarningOutlined style={{ fontSize: 11, marginTop: 2 }} />
            <span className="app-thin-scrollbar min-w-0 max-h-[96px] flex-1 overflow-y-auto whitespace-pre-wrap break-words">
              {statusError}
            </span>
          </div>
        ) : null}
      </div>
    </div>
  );

  return (
    <Popover
      trigger={["click"]}
      placement="topLeft"
      content={content}
      arrow={false}

      styles={{ container: { padding: 0, background: "transparent", boxShadow: "none", border: 0 } }}
      getPopupContainer={() => document.body}
    >
      <button
        type="button"
        className="flex h-7 shrink-0 items-center justify-start gap-2 rounded-[5px] px-2 text-left text-[13px] font-medium leading-none"
        aria-label={`${t("statusBar.antigravityUsage.title")} · ${accessibleSummary || summary}`}
        style={{
          background: "transparent",
          border: 0,
          color: hasData ? "var(--cs-text-secondary)" : "var(--cs-text-tertiary)",
          cursor: "pointer",
        }}
      >
        <AgentIcon agentId="antigravity" size={20} />
        {compactWindows.length > 0 ? compactWindows.map((window) => (
          <QuotaUsageRing key={window.id} label={antigravityQuotaPeriodLabel(window.window, t)}
            descriptionLabel={antigravityQuotaLabel(window, t)} remaining={window.remainingPercent} />
        )) : <span className="truncate">{summary}</span>}
      </button>
    </Popover>
  );
}

function AntigravityUsageWindowRow({ window }: { window: AntigravityQuotaWindow }) {
  const { t } = useTranslation();
  const remaining = Number.isFinite(window.remainingPercent)
    ? Math.max(0, Math.min(100, Math.round(window.remainingPercent)))
    : 0;
  const color = codexUsageBarColor(remaining);
  const label = antigravityQuotaLabel(window, t);
  const resetLabel = formatQuotaResetTime(null, window.resetDescription, t);
  return (
    <div className="space-y-1.5">
      <div className="flex items-center justify-between gap-3 text-[12px]">
        <span className="min-w-0 truncate font-medium" style={{ color: "var(--cs-text-primary)" }} title={label}>
          {label}
        </span>
        <span className="shrink-0 tabular-nums" style={{ color: "var(--cs-text-secondary)" }}>
          {t("statusBar.codexUsage.remaining", { value: remaining })}
        </span>
      </div>
      <div className="h-[6px] overflow-hidden rounded-full" style={{ background: "color-mix(in srgb, var(--cs-text-tertiary) 24%, transparent)" }}>
        <div className="h-full rounded-full" style={{ width: `${remaining}%`, background: color }} />
      </div>
      <div className="text-[11px] tabular-nums" style={{ color: "var(--cs-text-tertiary)" }}>{resetLabel}</div>
    </div>
  );
}

function formatUpdatedAt(updatedAt: number, t: TFunction): string {
  const diffMs = Math.max(0, Date.now() - updatedAt);
  const minutes = Math.floor(diffMs / 60_000);
  if (minutes < 1) {
    return t("statusBar.codexUsage.updatedNow");
  }
  if (minutes < 60) {
    return t("statusBar.codexUsage.updatedMinutes", { minutes });
  }
  const hours = Math.floor(minutes / 60);
  return t("statusBar.codexUsage.updatedHours", { hours });
}

function codexUsageBarColor(remaining: number): string {
  if (remaining <= 15) return "var(--cs-error)";
  if (remaining <= 35) return "var(--cs-warning)";
  return "var(--cs-success)";
}

function simplifyRemoteUrl(remoteUrl: string | null): string | null {
  if (!remoteUrl) return null;
  try {
    const normalized = remoteUrl.replace(/^git@/i, "ssh://");
    const url = new URL(normalized);
    return `${url.host}${url.pathname.replace(/\.git$/i, "")}`;
  } catch {
    return remoteUrl.replace(/\.git$/i, "");
  }
}

export default StatusBar;
