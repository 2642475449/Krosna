import {
  BranchesOutlined,
  CheckOutlined,
  DeleteOutlined,
  DownOutlined,
  FolderOutlined,
  FolderAddOutlined,
  FolderOpenOutlined,
  WarningOutlined,
  RightOutlined,
  EditOutlined,
} from "@ant-design/icons";
import { Button, Checkbox, Input, Modal, Popover, message } from "antd";
import { useEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useProjectLauncher } from "@/hooks/useProjectLauncher";
import CloneRepositoryModal from "@/components/layout/CloneRepositoryModal";
import { useAppStore } from "@/store";
import { isSessionTurnRunning } from "@/lib/sessions";
import { createProjectDirectory } from "@/lib/api";
import { open as openDialog } from "@tauri-apps/plugin-dialog";
import { collectOpenProjects, projectPathKey } from "@/lib/openProjects";
import { useOpenProjectsStore } from "@/store/slices/openProjects";
import { ProjectIcon } from "./ProjectIcon";
import { ProjectIconEditor } from "./ProjectIconEditor";
import { useProjectIconsStore } from "@/store/slices/projectIcons";
import { onProjectIconPreferenceUpdated } from "@/lib/api";
import "./TitleBarProjectSwitcher.css";

function TitleBarProjectSwitcher() {
  const { t } = useTranslation();
  const {
    currentProject,
    recentProjects,
    openProject,
    selectProjectFolder,
    removeRecentProject,
  } = useProjectLauncher();
  const upsertGitCloneTask = useAppStore((state) => state.upsertGitCloneTask);
  const projectOpenBehavior = useAppStore((state) => state.projectOpenBehavior);
  const setProjectOpenBehavior = useAppStore((state) => state.setProjectOpenBehavior);
  const [open, setOpen] = useState(false);
  const projectWindows = useOpenProjectsStore((state) => state.windows);
  const setOpenProjectWindows = useOpenProjectsStore((state) => state.setOpenProjectWindows);
  const [cloneOpen, setCloneOpen] = useState(false);
  const [createOpen, setCreateOpen] = useState(false);
  const [createParent, setCreateParent] = useState("");
  const [createName, setCreateName] = useState("");
  const [creating, setCreating] = useState(false);
  const [createError, setCreateError] = useState<string | null>(null);
  const [pendingProjectPath, setPendingProjectPath] = useState<string | null>(null);
  const [rememberOpenChoice, setRememberOpenChoice] = useState(false);
  const [openingChoice, setOpeningChoice] = useState<"current_window" | "new_window" | null>(null);
  const [projectOpenError, setProjectOpenError] = useState<string | null>(null);
  const openingProject = useRef(false);
  const projectSwitcherButton = useRef<HTMLButtonElement>(null);

  useEffect(() => {
    // Zustand 历史路径恢复后再迁移；用原始路径计算旧色，避免规范化改变颜色。
    const initialize = () => {
      const state = useAppStore.getState();
      const paths = [...state.recentProjects.map((project) => project.path), ...Object.keys(state.projectSessions), state.currentProject?.path, state.lastProject?.path].filter((path): path is string => !!path);
      void useProjectIconsStore.getState().setInitialized(paths).catch((error) => console.error("Failed to load project icon preferences:", error));
    };
    if (useAppStore.persist.hasHydrated()) initialize();
    return useAppStore.persist.onFinishHydration(initialize);
  }, []);

  useEffect(() => {
    let disposed = false;
    let unlisten: (() => void) | undefined;
    void onProjectIconPreferenceUpdated((path, preference) => useProjectIconsStore.getState().setPreference(path, preference)).then((stop) => {
      if (disposed) stop(); else unlisten = stop;
    }).catch((error) => console.error("Failed to listen for project icon updates:", error));
    return () => { disposed = true; unlisten?.(); };
  }, []);

  useEffect(() => {
    if (!open) return;
    void setOpenProjectWindows();
    // 仅在菜单展开时刷新，让其他窗口打开、切换和关闭后及时更新列表。
    const interval = window.setInterval(() => void setOpenProjectWindows(), 2000);
    return () => window.clearInterval(interval);
  }, [open, currentProject?.path, setOpenProjectWindows]);

  const quickActions = [
    {
      key: "create-project",
      icon: <FolderAddOutlined />,
      label: t("projectLauncher.createProject"),
      onClick: async () => {
        setCreateOpen(true);
      },
    },
    {
      key: "open-folder",
      icon: <FolderOutlined />,
      label: t("titleBar.projectSwitcherOpenAction"),
      onClick: async () => {
        const path = await selectProjectFolder();
        if (path) await requestProjectOpen(path);
      },
    },
    {
      key: "clone-repo",
      icon: <BranchesOutlined />,
      label: t("projectLauncher.cloneRepo"),
      onClick: async () => {
        setCloneOpen(true);
      },
    },
  ];

  async function handleQuickAction(action: (typeof quickActions)[number]) {
    setOpen(false);
    await waitForOverlayToClose();
    try {
      await action.onClick();
    } catch (error) {
      console.error(`Failed to run project switcher action ${action.key}:`, error);
      message.error(t("sidebar.projectWindowOpenFailed"));
    }
  }

  async function handleOpenRecentProject(path: string) {
    setOpen(false);
    await waitForOverlayToClose();
    await requestProjectOpen(path);
  }

  async function requestProjectOpen(path: string) {
    if (currentProject?.path === path) return;

    // 使用菜单已有快照识别打开的项目，最终命令再次检查并聚焦，避免额外 IPC 阻塞弹窗。
    if (projectWindows.some((project) => project.projectPath && projectPathKey(project.projectPath) === projectPathKey(path))) {
      try {
        await openProject(path, "new_window");
      } catch (error) {
        console.error("Failed to open project window:", error);
        message.error(t("sidebar.projectWindowOpenFailed"));
      }
      return;
    }

    const state = useAppStore.getState();
    const hasRunningSessions = state.sessions.some(isSessionTurnRunning);
    const hasDirtyFiles = Object.values(state.tabsById).some((tab) => tab.dirty);
    if (
      projectOpenBehavior === "ask" ||
      (projectOpenBehavior === "current_window" && (hasRunningSessions || hasDirtyFiles))
    ) {
      setRememberOpenChoice(false);
      setProjectOpenError(null);
      setPendingProjectPath(path);
      return;
    }

    try {
      await openProject(path, projectOpenBehavior);
    } catch (error) {
      console.error("Failed to open project window:", error);
      message.error(t("sidebar.projectWindowOpenFailed"));
    }
  }

  async function confirmProjectOpen(choice: "current_window" | "new_window") {
    const path = pendingProjectPath;
    if (!path || openingProject.current) return;
    openingProject.current = true;
    setOpeningChoice(choice);
    setProjectOpenError(null);
    try {
      await openProject(path, choice);
      if (rememberOpenChoice) setProjectOpenBehavior(choice);
      setPendingProjectPath(null);
    } catch (error) {
      console.error("Failed to open project window:", error);
      const detail = error instanceof Error ? error.message : String(error);
      setProjectOpenError(`${t("sidebar.projectWindowOpenFailed")}: ${detail}`);
    } finally {
      openingProject.current = false;
      setOpeningChoice(null);
    }
  }

  useEffect(() => {
    if (!pendingProjectPath) return;

    function handleKeyDown(event: KeyboardEvent) {
      if (openingProject.current) return;
      if (event.ctrlKey || event.metaKey || event.altKey) return;

      const key = event.key.toLowerCase();
      if (key === "t") {
        event.preventDefault();
        event.stopPropagation();
        void confirmProjectOpen("current_window");
      } else if (key === "w") {
        event.preventDefault();
        event.stopPropagation();
        void confirmProjectOpen("new_window");
      } else if (key === "d") {
        event.preventDefault();
        event.stopPropagation();
        setRememberOpenChoice((checked) => !checked);
      }
    }

    window.addEventListener("keydown", handleKeyDown, true);
    return () => window.removeEventListener("keydown", handleKeyDown, true);
  }, [pendingProjectPath, rememberOpenChoice]);

  function handleRemoveRecentProject(path: string) {
    removeRecentProject(path);
  }

  async function chooseCreateParent() {
    try {
      const selected = await openDialog({
        directory: true,
        multiple: false,
        title: t("projectLauncher.createChooseLocation"),
      });
      if (selected) {
        setCreateParent(selected as string);
        setCreateError(null);
      }
    } catch (error) {
      setCreateError(error instanceof Error ? error.message : String(error));
    }
  }

  function closeCreateProject() {
    setCreateOpen(false);
    setCreateParent("");
    setCreateName("");
    setCreateError(null);
  }

  async function handleCreateProject() {
    if (!createParent.trim() || !createName.trim() || creating) return;
    setCreating(true);
    setCreateError(null);
    try {
      const path = await createProjectDirectory(
        createParent.trim(),
        createParent.trim(),
        createName.trim(),
      );
      closeCreateProject();
      await waitForOverlayToClose();
      await requestProjectOpen(path);
    } catch (error) {
      setCreateError(error instanceof Error ? error.message : String(error));
    } finally {
      setCreating(false);
    }
  }

  const openProjects = collectOpenProjects(projectWindows, currentProject);
  const openProjectPaths = new Set(openProjects.map((project) => projectPathKey(project.path)));
  const otherRecentProjects = recentProjects.filter((project) => !openProjectPaths.has(projectPathKey(project.path)));

  function renderProjectRow(
    project: { name: string; path: string },
    options: { current?: boolean; removable?: boolean } = {},
  ) {
    return (
      <div
        key={project.path}
        className="app-project-switcher-row"
        data-current={options.current ? "true" : "false"}
      >
        <button
          type="button"
          className="app-project-switcher-row-main"
          aria-current={options.current ? "true" : undefined}
          onClick={() => {
            if (!options.current) void handleOpenRecentProject(project.path);
          }}
        >
          <ProjectIcon path={project.path} name={project.name} refresh={open} />
          <div className="app-project-switcher-row-body">
            <div className="app-project-switcher-row-heading">
              <span className="app-project-switcher-row-name" title={project.name}>
                {project.name}
              </span>
              {options.current ? (
                <CheckOutlined className="app-project-switcher-row-check" aria-hidden="true" />
              ) : null}
            </div>
            <div className="app-project-switcher-row-path" title={project.path}>
              {project.path}
            </div>
          </div>
        </button>
        <div className="app-project-switcher-row-actions">
          <button
            type="button"
            className="app-project-switcher-action"
            aria-label={t("projectIcons.edit", { name: project.name })}
            title={t("projectIcons.edit", { name: project.name })}
            onClick={(event) => {
              event.stopPropagation();
              setOpen(false);
              void waitForOverlayToClose().then(() => useProjectIconsStore.getState().setEditor(project));
            }}
          >
            <EditOutlined />
          </button>
          {options.removable ? (
            <button
              type="button"
              className="app-project-switcher-action app-project-switcher-action--danger"
              aria-label={t("projectLauncher.removeRecentProject")}
              title={t("projectLauncher.removeRecentProject")}
              onClick={(event) => {
                event.stopPropagation();
                handleRemoveRecentProject(project.path);
              }}
            >
              <DeleteOutlined />
            </button>
          ) : null}
        </div>
      </div>
    );
  }

  const content = (
    <div className="app-overlay-surface app-project-switcher-panel">
      <div className="app-project-switcher-section app-project-switcher-section--top">
        {quickActions.map((action) => (
          <button
            key={action.key}
            type="button"
            className="app-project-switcher-quick-action"
            onClick={() => void handleQuickAction(action)}
          >
            <span className="app-project-switcher-quick-icon">{action.icon}</span>
            <span className="flex-1 text-[13px] font-medium">{action.label}</span>
            <RightOutlined className="app-project-switcher-quick-arrow" aria-hidden="true" />
          </button>
        ))}
      </div>

      {openProjects.length > 0 ? (
        <div className="app-project-switcher-section">
          <div className="app-project-switcher-section-label">
            <span>{t("titleBar.projectSwitcherCurrentProject")}</span>
            <span className="app-project-switcher-section-count">{openProjects.length}</span>
          </div>
          <div className="app-thin-scrollbar app-project-switcher-list app-project-switcher-list--open">
            {openProjects.map((project) =>
              renderProjectRow(project, {
                current: !!currentProject && projectPathKey(project.path) === projectPathKey(currentProject.path),
              }),
            )}
          </div>
        </div>
      ) : null}

      <div className="app-project-switcher-section">
        <div className="app-project-switcher-section-label">
          <span>{t("common.recent")}</span>
          {otherRecentProjects.length > 0 ? (
            <span className="app-project-switcher-section-count">{otherRecentProjects.length}</span>
          ) : null}
        </div>

        {otherRecentProjects.length === 0 ? (
          <div className="app-project-switcher-empty">
            {t("projectLauncher.noRecentProjects")}
          </div>
        ) : (
          <div className="app-thin-scrollbar app-project-switcher-list app-project-switcher-list--recent">
            {otherRecentProjects.map((project) =>
              renderProjectRow(project, { removable: true }),
            )}
          </div>
        )}
      </div>
    </div>
  );

  return (
    <>
      <Popover
        trigger={["click"]}
        open={open}
        onOpenChange={setOpen}
        content={content}
        placement="bottomLeft"
        align={{ offset: [0, 6] }}
        arrow={false}
        classNames={{ root: "app-project-switcher-popover-overlay" }}
        getPopupContainer={() => document.body}
      >
        <button
          type="button"
          aria-haspopup="menu"
          ref={projectSwitcherButton}
          aria-expanded={open}
          data-open={open ? "true" : "false"}
          className="app-titlebar-project flex h-8 min-w-[124px] max-w-[196px] items-center gap-2 rounded-[6px] px-2 text-left transition-colors"
        >
          {currentProject ? (
            <ProjectIcon path={currentProject.path} name={currentProject.name} compact refresh={open} />
          ) : null}
          <span className="min-w-0 flex-1 truncate text-[12px] font-medium text-[var(--cs-text-primary)]">
            {currentProject?.name ?? t("titleBar.projectSwitcherPlaceholder")}
          </span>
          <DownOutlined className="text-[10px] text-[var(--cs-text-tertiary)]" aria-hidden="true" />
        </button>
      </Popover>
      <ProjectIconEditor onClosed={() => projectSwitcherButton.current?.focus()} />
      <CloneRepositoryModal
        open={cloneOpen}
        onCancel={() => setCloneOpen(false)}
        onCloneStarted={(task) => {
          upsertGitCloneTask({
            taskId: task.taskId,
            status: "starting",
            projectPath: task.projectPath,
            directoryName: task.directoryName,
            remoteUrl: "",
            stage: null,
            progressPercent: null,
            current: null,
            total: null,
            transferred: null,
            speed: null,
            detail: null,
            error: null,
          });
          setCloneOpen(false);
          message.success(t("projectLauncher.cloneStartedInBackground", { name: task.directoryName }));
        }}
      />
      <Modal
        open={createOpen}
        title={t("projectLauncher.createProject")}
        centered
        width={520}
        mask={{ closable: !creating }}
        keyboard={!creating}
        closable={!creating}
        onCancel={closeCreateProject}
        footer={
          <div className="flex justify-end gap-2">
            <Button disabled={creating} onClick={closeCreateProject}>
              {t("common.cancel")}
            </Button>
            <Button
              type="primary"
              loading={creating}
              disabled={!createParent.trim() || !createName.trim()}
              onClick={() => void handleCreateProject()}
            >
              {t("projectLauncher.createAndOpen")}
            </Button>
          </div>
        }
      >
        <div className="pt-2">
          <div className="mb-1.5 text-[12px] font-medium text-[var(--cs-text-secondary)]">
            {t("projectLauncher.cloneLocation")}
          </div>
          <div className="flex gap-2">
            <Input
              value={createParent}
              readOnly
              placeholder={t("projectLauncher.cloneLocationPlaceholder")}
            />
            <Button icon={<FolderOpenOutlined />} onClick={() => void chooseCreateParent()}>
              {t("projectLauncher.browse")}
            </Button>
          </div>
          <div className="mb-1.5 mt-4 text-[12px] font-medium text-[var(--cs-text-secondary)]">
            {t("projectLauncher.directoryName")}
          </div>
          <Input
            value={createName}
            placeholder={t("projectLauncher.directoryNamePlaceholder")}
            disabled={creating}
            onChange={(event) => {
              setCreateName(event.target.value);
              setCreateError(null);
            }}
            onPressEnter={() => void handleCreateProject()}
          />
          {createError ? (
            <div className="mt-3 text-[12px] text-[var(--cs-danger)]">{createError}</div>
          ) : null}
        </div>
      </Modal>
      <Modal
        open={pendingProjectPath !== null}
        title={t("projectLauncher.openProjectTitle")}
        centered
        width={520}
        destroyOnHidden
        closable={openingChoice === null}
        mask={{ closable: openingChoice === null }}
        keyboard={openingChoice === null}
        onCancel={() => {
          if (!openingProject.current) setPendingProjectPath(null);
        }}
        footer={
          <div className="flex justify-end gap-2">
            <Button
              autoFocus
              type="primary"
              loading={openingChoice === "current_window"}
              disabled={openingChoice !== null}
              onClick={() => void confirmProjectOpen("current_window")}
            >
              {t("projectLauncher.openInCurrentWindow")}
            </Button>
            <Button
              loading={openingChoice === "new_window"}
              disabled={openingChoice !== null}
              onClick={() => void confirmProjectOpen("new_window")}
            >
              {t("projectLauncher.openInNewWindow")}
            </Button>
            <Button disabled={openingChoice !== null} onClick={() => setPendingProjectPath(null)}>{t("common.cancel")}</Button>
          </div>
        }
      >
        <div className="pt-1">
          <ProjectOpenDescription
            projectName={pendingProjectPath?.split(/[\\/]/).pop() || pendingProjectPath || ""}
          />
          <Checkbox
            className="mt-4"
            checked={rememberOpenChoice}
            disabled={openingChoice !== null}
            onChange={(event) => setRememberOpenChoice(event.target.checked)}
          >
            {t("projectLauncher.rememberOpenChoice")}
          </Checkbox>
          {projectOpenError ? (
            <div role="alert" className="mt-3 break-words text-sm text-[var(--cs-danger)]">
              {projectOpenError}
            </div>
          ) : null}
        </div>
      </Modal>
    </>
  );
}

function ProjectOpenDescription({ projectName }: { projectName: string }) {
  const { t } = useTranslation();
  const runningSessionCount = useAppStore((state) =>
    state.sessions.filter(isSessionTurnRunning).length
  );
  const dirtyFileCount = useAppStore((state) => Object.values(state.tabsById).filter(
    (tab) => tab.dirty
  ).length);
  if (runningSessionCount === 0 && dirtyFileCount === 0) {
    return (
      <div className="text-sm leading-5 text-[var(--cs-text-secondary)]">
        {t("projectLauncher.openProjectQuestion", { name: projectName })}
      </div>
    );
  }
  const warning = runningSessionCount > 0 && dirtyFileCount > 0
    ? t("projectLauncher.currentWindowRunningAndDirtyWarning", {
      sessionCount: runningSessionCount,
      fileCount: dirtyFileCount,
    })
    : runningSessionCount > 0
      ? t("projectLauncher.currentWindowRunningSessionsWarning", { count: runningSessionCount })
      : t("projectLauncher.currentWindowUnsavedFilesWarning", { count: dirtyFileCount });
  return (
    <div className="flex items-center gap-2 text-sm leading-5 text-[var(--cs-warning)]">
      <WarningOutlined className="shrink-0" />
      <span>{warning}</span>
    </div>
  );
}

function waitForOverlayToClose() {
  return new Promise<void>((resolve) => {
    window.setTimeout(resolve, 0);
  });
}

export default TitleBarProjectSwitcher;
