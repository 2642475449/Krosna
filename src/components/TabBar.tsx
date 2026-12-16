import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { createPortal } from "react-dom";
import { Button, Tooltip, Dropdown, Input, Modal, message } from "antd";
import type { MenuProps } from "antd";
import {
  CloseOutlined,
  ExportOutlined,
  GlobalOutlined,
  LoadingOutlined,
  SettingOutlined,
  PlusOutlined,
  FolderOpenOutlined,
  CopyOutlined,
  StopOutlined,
  CloseCircleOutlined,
  ClockCircleOutlined,
  ShopOutlined,
  ReloadOutlined,
  DownOutlined,
  AimOutlined,
  EditOutlined,
  HistoryOutlined,
  InboxOutlined,
  PushpinOutlined,
  PushpinFilled,
} from "@ant-design/icons";
import { useAppStore, type SplitDirection, type TabDropPosition } from "@/store";
import { openInAssociatedApplication, openInFileManager } from "@/lib/api";
import { revealExplorerPath } from "@/lib/explorer";
import { inspectAgentClis } from "@/lib/api";
import { useWorkspaceRows } from "@/hooks/useWorkspaceRows";
import { chromeColor } from "@/lib/workspaceColor";
import type { TabTool } from "@/lib/workspaceRows";
import { getSessionFeedback } from "@/lib/sessionFeedback";
import { getFileIconByName, getFileVisual } from "@/lib/fileIcon";
import { supportsPreviewModeToggle } from "@/lib/filePreviewMode";
import { normalizeRepoRelativePath } from "@/lib/gitFileHistory";
import { useTranslation } from "react-i18next";
import { ShortcutHint } from "@/components/ui/ShortcutHint";
import { PdfToolbarControls } from "@/components/pdf/PdfToolbarControls";
import { usePdfViewerToolbarStore } from "@/store/slices/pdfViewerToolbar";
import { useShortcutStore } from "@/store/slices/shortcutSlice";
import { getAppShortcut } from "@/lib/appShortcuts";
import { archiveSessionRuntime, closeTabRuntime, confirmCloseTab } from "@/lib/tabClose";
import { isSessionTurnRunning } from "@/lib/sessions";
import { useResumeSession } from "@/hooks/useResumeSession";
import { AgentIcon } from "@/components/AgentIcon";
import { AgentActivityIcon } from "@/components/AgentActivityIcon";
import { AgentSessionStatus } from "@/components/AgentSessionStatus";
import { MarkdownModeButtons } from "@/components/ui/MarkdownModeButtons";
import { SCHEDULED_TASKS_TAB_ID } from "@/lib/scheduledTasks";
import {
  getAgentIdsWithCapability,
  getAgentDisplayName,
  isAiAgentId,
} from "@/lib/agents";
import type {
  AgentCliInfo,
  NewSessionLaunchRequest,
} from "@/types";

const SETTINGS_ID = "__settings__";
const LONG_PRESS_MS = 180;
const MOVE_CANCEL_THRESHOLD = 6;
const INTERACTIVE_AGENT_IDS = getAgentIdsWithCapability("interactiveTerminal");

interface TabMenuIconProps {
  size?: number;
  className?: string;
}

interface TabMenuSvgProps extends TabMenuIconProps {
  children: ReactNode;
}

function TabMenuSvg({ size = 13, className, children }: TabMenuSvgProps) {
  return (
    <svg
      viewBox="0 0 16 16"
      width={size}
      height={size}
      className={className}
      aria-hidden="true"
      fill="none"
      style={{ display: "block" }}
    >
      {children}
    </svg>
  );
}

function SplitRightIcon({ size, className }: TabMenuIconProps) {
  return (
    <TabMenuSvg size={size} className={className}>
      <rect x="2.25" y="2.75" width="11.5" height="10.5" rx="2" stroke="currentColor" strokeWidth="1.35" />
      <path d="M8.5 3.5V12.5" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" />
    </TabMenuSvg>
  );
}

function SplitDownIcon({ size, className }: TabMenuIconProps) {
  return (
    <TabMenuSvg size={size} className={className}>
      <rect x="2.25" y="2.75" width="11.5" height="10.5" rx="2" stroke="currentColor" strokeWidth="1.35" />
      <path d="M3.5 8.5H12.5" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" />
    </TabMenuSvg>
  );
}

interface DropTarget {
  tabId: string | null;
  position: TabDropPosition;
}

interface DragPreviewState {
  tabId: string;
  x: number;
  y: number;
  width: number;
  height: number;
  offsetX: number;
  offsetY: number;
}

interface PressState {
  tabId: string;
  startX: number;
  startY: number;
  timer: number | null;
}

interface TabBarProps {
  paneId: string;
  tabIds: string[];
  activeTabId: string | null;
}

function fileTabParts(title: string) {
  // Truncate the basename only. Dotfiles and names without a suffix stay intact.
  const dot = title.lastIndexOf(".");
  const split = dot > 0 && dot < title.length - 1 && title.length - dot <= 12;
  return { name: split ? title.slice(0, dot) : title, extension: split ? title.slice(dot) : undefined };
}

function FileTabLabel({ title }: { title: string }) {
  const { name, extension } = fileTabParts(title);
  return (
    <>
      <bdi className="app-tabbar-file-stem">{name}</bdi>
      {extension && <span className="app-tabbar-extension">{extension}</span>}
    </>
  );
}

function TabBar({ paneId, tabIds, activeTabId }: TabBarProps) {
  const resumeSession = useResumeSession();
  const closeKeys = useShortcutStore((s) => getAppShortcut(s.overrides, "closeTab"));
  const { t } = useTranslation();
  const openTabs = tabIds;
  const activeSessionId = activeTabId;
  const sessions = useAppStore((s) => s.sessions);
  const tabsById = useAppStore((s) => s.tabsById);
  const dragState = useAppStore((s) => s.dragState);
  const currentProject = useAppStore((s) => s.currentProject);
  const setActiveSession = useAppStore((s) => s.setActiveSession);
  const closeTab = useAppStore((s) => s.closeTab);
  const splitTab = useAppStore((s) => s.splitTab);
  const setDragState = useAppStore((s) => s.setDragState);
  const promoteTab = useAppStore((s) => s.promoteTab);
  const updateSession = useAppStore((s) => s.updateSession);
  const togglePinSession = useAppStore((s) => s.togglePinSession);
  const archiveSession = useAppStore((s) => s.archiveSession);

  const [dragPreview, setDragPreview] = useState<DragPreviewState | null>(null);
  const [availableAgents, setAvailableAgents] = useState<AgentCliInfo[] | null>(null);
  const [loadingAgents, setLoadingAgents] = useState(false);
  // 这里只保存浮层目标，进程状态始终读取 store，避免确认期间使用过期会话。
  const [pendingRestartId, setPendingRestartId] = useState<string | null>(null);
  const [renamingSessionId, setRenamingSessionId] = useState<string | null>(null);
  const [renameValue, setRenameValue] = useState("");
  const [openTabMenuId, setOpenTabMenuId] = useState<string | null>(null);
  const [hasOverflow, setHasOverflow] = useState(false);
  const [overflowMenuOpen, setOverflowMenuOpen] = useState(false);
  const [newSessionMenuOpen, setNewSessionMenuOpen] = useState(false);
  const tabBarRef = useRef<HTMLDivElement | null>(null);
  const overflowControlRef = useRef<HTMLDivElement | null>(null);
  const tabRefs = useRef<Record<string, HTMLDivElement | null>>({});
  const tabListRef = useRef<HTMLDivElement | null>(null);
  const pressStateRef = useRef<PressState | null>(null);
  const suppressClickRef = useRef(false);
  const archivingSessionIdsRef = useRef<Set<string>>(new Set());

  const draggingTabId = dragState?.phase === "dragging" ? dragState.sourceTabId : null;
  const suppressTabTooltips = Boolean(
    openTabMenuId || overflowMenuOpen || newSessionMenuOpen || draggingTabId
  );
  const dropTarget: DropTarget | null =
    dragState?.phase === "dragging" &&
    dragState.targetPaneId === paneId &&
    (dragState.position === "before" || dragState.position === "after")
      ? { tabId: dragState.targetTabId, position: dragState.position }
      : null;
  const isCrossPaneDropTarget =
    dragState?.phase === "dragging" &&
    dragState.targetPaneId === paneId &&
    dragState.sourcePaneId !== paneId;
  const ownsActiveDrag = dragState?.sourcePaneId === paneId;
  const activeTab = activeSessionId ? tabsById[activeSessionId] : undefined;
  const isActiveMarkdownTab = Boolean(
    activeTab && activeTab.kind === "file" && supportsPreviewModeToggle(activeTab.resourceId)
  );
  const activePdfToolbar = usePdfViewerToolbarStore((s) =>
    activeTab && activeTab.kind === "file" ? s.viewers[activeTab.id] : undefined
  );
  const activeMarkdownViewMode = activeTab?.markdownViewMode ?? "preview";
  const setTabMarkdownViewMode = useAppStore((s) => s.setTabMarkdownViewMode);

  const sessionById = useMemo(
    () => new Map(sessions.map((session) => [session.id, session])),
    [sessions]
  );
  const pendingRestart = pendingRestartId ? sessionById.get(pendingRestartId) : undefined;
  const renamingSession = renamingSessionId ? sessionById.get(renamingSessionId) : undefined;

  useEffect(() => {
    if (pendingRestartId && (!pendingRestart || pendingRestart.path !== currentProject?.path ||
      !tabIds.includes(pendingRestartId) || pendingRestart.status === "starting")) {
      setPendingRestartId(null);
    }
  }, [currentProject?.path, pendingRestart, pendingRestartId, tabIds]);

  useEffect(() => {
    if (renamingSessionId && (!renamingSession || renamingSession.path !== currentProject?.path ||
      !tabIds.includes(renamingSessionId))) {
      setRenamingSessionId(null);
      setRenameValue("");
    }
  }, [currentProject?.path, renamingSession, renamingSessionId, tabIds]);

  function openRenameSession(sessionId: string) {
    setOpenTabMenuId(null);
    const state = useAppStore.getState();
    const session = state.sessions.find((item) => item.id === sessionId);
    if (!session || session.path !== state.currentProject?.path ||
      !state.panesById[paneId]?.tabIds.includes(sessionId)) return;
    setRenamingSessionId(sessionId);
    setRenameValue(session.name);
  }

  function confirmRenameSession() {
    const trimmed = renameValue.trim();
    const sessionId = renamingSessionId;
    if (!sessionId || !trimmed) return;
    setRenamingSessionId(null);
    setRenameValue("");
    const state = useAppStore.getState();
    const session = state.sessions.find((item) => item.id === sessionId);
    if (!session || session.path !== state.currentProject?.path ||
      !state.panesById[paneId]?.tabIds.includes(sessionId)) return;
    updateSession(sessionId, { name: trimmed, titleSource: "manual" });
    message.success(t("sidebar.sessionRenamed"));
  }

  async function handleArchiveSession(sessionId: string) {
    if (archivingSessionIdsRef.current.has(sessionId)) return;
    const state = useAppStore.getState();
    const session = state.sessions.find((item) => item.id === sessionId);
    if (!session || session.path !== state.currentProject?.path ||
      !state.panesById[paneId]?.tabIds.includes(sessionId)) return;
    archivingSessionIdsRef.current.add(sessionId);
    try {
      await archiveSessionRuntime(sessionId, archiveSession);
      message.success(t("sidebar.sessionArchived"));
    } catch (error) {
      console.error("Failed to stop and archive session:", error);
      message.error(t("sidebar.sessionArchiveFailed"));
    } finally {
      archivingSessionIdsRef.current.delete(sessionId);
    }
  }

  function requestRestart(sessionId: string) {
    setOpenTabMenuId(null);
    const state = useAppStore.getState();
    const session = state.sessions.find((item) => item.id === sessionId);
    if (!session || session.status === "starting" || session.path !== state.currentProject?.path ||
      !state.panesById[paneId]?.tabIds.includes(sessionId)) return;
    if (isSessionTurnRunning(session) || (session.active && (session.agentId === "cmd" || session.agentId === "powershell"))) {
      setPendingRestartId(sessionId);
    } else {
      void resumeSession(sessionId, { restart: true });
    }
  }

  function confirmRestart() {
    const sessionId = pendingRestartId;
    setPendingRestartId(null);
    if (!sessionId) return;
    const state = useAppStore.getState();
    const session = state.sessions.find((item) => item.id === sessionId);
    if (!session || session.status === "starting" || session.path !== state.currentProject?.path ||
      !state.panesById[paneId]?.tabIds.includes(sessionId)) return;
    void resumeSession(sessionId, { restart: true });
  }

  const revealTab = useCallback((tabId: string | null) => {
    const list = tabListRef.current;
    const tab = tabId ? tabRefs.current[tabId] : null;
    if (!list || !tab) return;
    const viewport = list.getBoundingClientRect();
    const bounds = tab.getBoundingClientRect();
    if (bounds.left < viewport.left || bounds.width > viewport.width) list.scrollLeft += bounds.left - viewport.left;
    else if (bounds.right > viewport.right) list.scrollLeft += bounds.right - viewport.right;
  }, []);

  const tabLayoutKey = useMemo(
    () => tabIds.map((id) => {
      const tab = tabsById[id];
      return `${id}:${tab?.kind}:${tab?.kind === "file" ? tab.title : ""}`;
    }).join("\0"),
    [tabIds, tabsById],
  );
  const hasOverflowRef = useRef(hasOverflow);
  hasOverflowRef.current = hasOverflow;

  useLayoutEffect(() => {
    const list = tabListRef.current;
    const bar = tabBarRef.current;
    if (!list || !bar) return;
    const tabs = list.querySelectorAll<HTMLElement>("[data-tab-id]");
    const update = () => {
      let minWidth = 0;
      for (const tab of tabs) {
        // File tabs keep their intrinsic widths. Session tabs can still shrink.
        minWidth += tab.hasAttribute("data-file-tab")
          ? tab.getBoundingClientRect().width || tab.offsetWidth
          : Number.parseFloat(getComputedStyle(tab).minWidth) || tab.offsetWidth;
      }
      // 计算不含下拉按钮的可用宽度并增加 1px 滞回，避免临界宽度反复显隐。
      const availableWidth = list.clientWidth + (overflowControlRef.current?.offsetWidth ?? 0);
      const next = hasOverflowRef.current
        ? minWidth > availableWidth - 1
        : minWidth > availableWidth + 1;
      setHasOverflow((prev) => (prev === next ? prev : next));
    };
    update();
    const observer = new ResizeObserver(update);
    observer.observe(bar);
    observer.observe(list);
    for (const tab of tabs) if (tab.hasAttribute("data-file-tab")) observer.observe(tab);
    return () => observer.disconnect();
  }, [tabLayoutKey]);

  useEffect(() => {
    if (!hasOverflow) setOverflowMenuOpen(false);
  }, [hasOverflow]);

  useEffect(() => {
    setOverflowMenuOpen(false);
    setNewSessionMenuOpen(false);
    setOpenTabMenuId(null);
  }, [currentProject?.path, paneId]);

  useLayoutEffect(() => {
    const list = tabListRef.current;
    if (!list) return;
    // 仅滚动标签区域，避免把新建按钮或外层分栏一起滚走。
    const revealActiveTab = () => revealTab(activeTabId);
    revealActiveTab();
    const observer = new ResizeObserver(revealActiveTab);
    observer.observe(list);
    for (const tab of list.querySelectorAll<HTMLElement>("[data-file-tab]")) observer.observe(tab);
    return () => observer.disconnect();
  }, [activeTabId, tabLayoutKey, revealTab]);

  const loadAvailableAgents = useCallback(async (
    options?: { forceRefresh?: boolean; showLoading?: boolean },
  ) => {
    const forceRefresh = options?.forceRefresh === true;
    const showLoading = options?.showLoading === true;
    if (showLoading) {
      setLoadingAgents(true);
    }
    try {
      const agents = await inspectAgentClis(forceRefresh ? { forceRefresh: true } : undefined);
      setAvailableAgents(agents);
    } catch (error) {
      console.error("Failed to load agents for the new-session menu:", error);
      setAvailableAgents([]);
    } finally {
      if (showLoading) {
        setLoadingAgents(false);
      }
    }
  }, []);

  useEffect(() => {
    if (!currentProject || availableAgents) return;
    let disposed = false;
    void (async () => {
      try {
        setLoadingAgents(true);
        const agents = await inspectAgentClis();
        if (!disposed) {
          setAvailableAgents(agents);
        }
      } catch (error) {
        console.error("Failed to load agents for the new-session menu:", error);
        if (!disposed) {
          setAvailableAgents([]);
        }
      } finally {
        if (!disposed) {
          setLoadingAgents(false);
        }
      }
    })();
    return () => {
      disposed = true;
    };
  }, [availableAgents, currentProject]);

  function cleanupPressState() {
    if (pressStateRef.current?.timer) {
      window.clearTimeout(pressStateRef.current.timer);
    }
    pressStateRef.current = null;
  }

  function finishDragging() {
    cleanupPressState();
    setDragPreview(null);
    setDragState(null);
    document.body.style.userSelect = "";
    document.body.style.cursor = "";
  }

  useEffect(() => {
    function handlePointerMove(event: PointerEvent) {
      if (!draggingTabId) {
        const pressState = pressStateRef.current;
        if (!pressState) return;
        const movedX = event.clientX - pressState.startX;
        const movedY = event.clientY - pressState.startY;
        if (Math.hypot(movedX, movedY) > MOVE_CANCEL_THRESHOLD) {
          cleanupPressState();
        }
        return;
      }
      if (!ownsActiveDrag) return;

      const elementAtPointer = document.elementFromPoint(event.clientX, event.clientY);
      const targetBar = elementAtPointer?.closest<HTMLElement>("[data-tabbar-pane]");
      const targetPaneId = targetBar?.dataset.tabbarPane ?? null;
      let nextTarget: DropTarget | null = null;
      if (targetBar) {
        for (const node of targetBar.querySelectorAll<HTMLElement>("[data-tab-id]")) {
          const tabId = node.dataset.tabId;
          if (!tabId) continue;
          const rect = node.getBoundingClientRect();
          if (
            event.clientX >= rect.left &&
            event.clientX <= rect.right &&
            event.clientY >= rect.top &&
            event.clientY <= rect.bottom
          ) {
            nextTarget = {
              tabId,
              position: event.clientX <= rect.left + rect.width / 2 ? "before" : "after",
            };
            break;
          }
        }
      }

      const latestDragState = useAppStore.getState().dragState;
      if (latestDragState?.phase === "dragging") {
        const isOwnTab =
          targetPaneId === latestDragState.sourcePaneId &&
          nextTarget?.tabId === latestDragState.sourceTabId;
        setDragState({
          ...latestDragState,
          type:
            targetPaneId && targetPaneId !== latestDragState.sourcePaneId
              ? "tab-move"
              : "tab-reorder",
          targetPaneId,
          targetTabId: isOwnTab ? null : nextTarget?.tabId ?? null,
          position: isOwnTab
            ? null
            : nextTarget?.position ?? (targetPaneId ? "into-empty-pane" : null),
        });
      }

      setDragPreview((current) =>
        current
          ? {
              ...current,
              x: event.clientX - current.offsetX,
              y: event.clientY - current.offsetY,
            }
          : current
      );
    }

    function handlePointerUp() {
      if (!draggingTabId) {
        cleanupPressState();
        return;
      }
      if (!ownsActiveDrag) return;
      const latest = useAppStore.getState();
      const latestDragState = latest.dragState;
      if (latestDragState?.phase === "dragging" && latestDragState.targetPaneId) {
        if (latestDragState.sourcePaneId !== latestDragState.targetPaneId) {
          latest.moveTab(
            latestDragState.sourceTabId,
            latestDragState.sourcePaneId,
            latestDragState.targetPaneId,
            latestDragState.targetTabId,
            latestDragState.position === "before" || latestDragState.position === "after"
              ? latestDragState.position
              : undefined
          );
        } else if (
          latestDragState.targetTabId &&
          (latestDragState.position === "before" || latestDragState.position === "after")
        ) {
          latest.reorderTabs(
            latestDragState.sourceTabId,
            latestDragState.targetTabId,
            latestDragState.position,
            latestDragState.sourcePaneId
          );
        }
      }
      finishDragging();
    }

    window.addEventListener("pointermove", handlePointerMove);
    window.addEventListener("pointerup", handlePointerUp);
    return () => {
      window.removeEventListener("pointermove", handlePointerMove);
      window.removeEventListener("pointerup", handlePointerUp);
      document.body.style.userSelect = "";
      document.body.style.cursor = "";
    };
  }, [draggingTabId, ownsActiveDrag, setDragState]);

  function getTabMenuItems(tabId: string): MenuProps["items"] {
    const isSettings = tabId === SETTINGS_ID;
    const tab = tabsById[tabId];
    const isScheduledTasks = tabId === SCHEDULED_TASKS_TAB_ID || tab?.kind === "scheduled-tasks";
    const isSkillMarket = tab?.kind === "skill-market";
    const isFile = tab?.kind === "file";
    const isDiff = tab?.kind === "diff";
    const isFileHistory = tab?.kind === "file-history";
    const isFileVersion = tab?.kind === "file-version";
    const session = isSettings || isScheduledTasks || isSkillMarket || isFile || isDiff || isFileHistory || isFileVersion ? null : sessionById.get(tabId);

    const items: MenuProps["items"] = [];
    const appendSection = (section: NonNullable<MenuProps["items"]>) => {
      if (section.length === 0) return;
      if (items.length > 0) {
        items.push({ type: "divider" });
      }
      items.push(...section);
    };

    if (session) {
      const isPinned = Boolean(session.pinned);
      appendSection([
        {
          key: "restart",
          label: t("tabBar.restartSession"),
          icon: <ReloadOutlined />,
          disabled: session.status === "starting",
        },
        {
          key: "rename",
          label: t("sidebar.renameSession"),
          icon: <EditOutlined />,
        },
        {
          key: "pin",
          label: isPinned ? t("sidebar.unpinSession") : t("sidebar.pinSession"),
          icon: isPinned
            ? <PushpinFilled className="app-tabbar-context-menu-pin-active" />
            : <PushpinOutlined />,
        },
        {
          key: "archive",
          label: t("sidebar.archiveSession"),
          icon: <InboxOutlined />,
        },
      ]);
    }

    if (openTabs.length > 1 && currentProject) {
      appendSection([
        {
          key: "split-right-move",
          label: t("tabBar.splitMoveRight"),
          icon: <SplitRightIcon />,
        },
        {
          key: "split-down-move",
          label: t("tabBar.splitMoveDown"),
          icon: <SplitDownIcon />,
        },
      ]);
    }

    if (isFile || isDiff) {
      const fileSection: NonNullable<MenuProps["items"]> = [
        {
          key: "copy-path",
          label: t("common.copyPath"),
          icon: <CopyOutlined />,
        },
        {
          key: "reveal-in-explorer",
          label: t("common.openInExplorer"),
          icon: <AimOutlined />,
        },
      ];
      if (isFile) {
        fileSection.push({
          key: "open-folder",
          label: t("tabBar.openInSystemFileManager"),
          icon: <FolderOpenOutlined />,
        });
      }
      fileSection.push({
        key: "git-file-history",
        label: t("sidebar.gitFileHistory"),
        icon: <HistoryOutlined />,
      });
      fileSection.push({
        key: "open-associated-app",
        label: t("common.openInAssociatedApp"),
        icon: <ExportOutlined />,
      });
      appendSection(fileSection);
    }

    appendSection([
      {
        key: "close",
        label: (
          <span className="app-tabbar-context-menu-shortcut-row">
            <span>{t("tabBar.closeTab")}</span>
            {closeKeys && <ShortcutHint keys={closeKeys} />}
          </span>
        ),
        icon: <CloseOutlined />,
      },
      ...(openTabs.length > 1 ? [
        {
          key: "close-others",
          label: t("tabBar.closeOtherTabs"),
          icon: <StopOutlined />,
        },
        {
          key: "close-all",
          label: t("tabBar.closeAllTabs"),
          icon: <CloseCircleOutlined />,
        },
      ] : []),
    ]);

    return items;
  }

  function handleTabMenuClick(key: string, tabId: string) {
    const isSettings = tabId === SETTINGS_ID;
    const tab = tabsById[tabId];
    const isScheduledTasks = tabId === SCHEDULED_TASKS_TAB_ID || tab?.kind === "scheduled-tasks";
    const isSkillMarket = tab?.kind === "skill-market";
    const isFile = tab?.kind === "file";
    const isDiff = tab?.kind === "diff";
    const isFileHistory = tab?.kind === "file-history";
    const isFileVersion = tab?.kind === "file-version";
    const session = isSettings || isScheduledTasks || isSkillMarket || isFile || isDiff || isFileHistory || isFileVersion ? null : sessionById.get(tabId);
    const targetPath = isFile || isDiff || isFileHistory || isFileVersion ? tab?.resourceId : undefined;

    if (key.startsWith("split-")) {
      const [, direction, mode] = key.split("-");
      splitTab(tabId, direction as SplitDirection, paneId, mode as "copy" | "move");
      return;
    }

    switch (key) {
      case "restart":
        if (session) requestRestart(session.id);
        return;
      case "rename":
        if (session) openRenameSession(session.id);
        return;
      case "pin":
        if (session) {
          const wasPinned = Boolean(session.pinned);
          togglePinSession(session.id);
          message.success(wasPinned ? t("sidebar.sessionUnpinned") : t("sidebar.sessionPinned"));
        }
        return;
      case "archive":
        if (session) void handleArchiveSession(session.id);
        return;
      case "reveal-in-explorer":
        if (targetPath) {
          revealExplorerPath(targetPath, "file");
        }
        return;
      case "close":
        void requestCloseTabs([tabId]);
        return;
      case "close-others":
        void requestCloseTabs(openTabs.filter((id) => id !== tabId));
        return;
      case "close-all":
        void requestCloseTabs([...openTabs]);
        return;
      case "open-folder":
        if (targetPath) {
          openInFileManager(targetPath).catch(() => message.error(t("sidebar.openFolderFailed")));
        }
        break;
      case "git-file-history":
        if (targetPath && currentProject) {
          const relative = normalizeRepoRelativePath(currentProject.path, targetPath);
          useAppStore.getState().openGitFileHistoryTab(relative);
        }
        return;
      case "copy-path":
        if (targetPath) {
          navigator.clipboard.writeText(targetPath).then(() => message.success(t("sidebar.copyPathSuccess")));
        }
        break;
      case "open-associated-app":
        if (targetPath) {
          openInAssociatedApplication(targetPath).catch(() =>
            message.error(t("sidebar.openAssociatedAppFailed"))
          );
        }
        break;
    }
  }

  async function requestCloseTabs(tabIds: string[]) {
    const projectPath = currentProject?.path ?? null;
    const confirmedIds: string[] = [];

    for (const id of tabIds) {
      const nextTab = useAppStore.getState().tabsById[id];
      const canClose = await confirmCloseTab(nextTab, t);
      if ((useAppStore.getState().currentProject?.path ?? null) !== projectPath) {
        return;
      }
      if (!canClose) {
        break;
      }
      confirmedIds.push(id);
    }

    if (confirmedIds.length === 0) {
      return;
    }

    const { tabsById: latestTabsById, panesById: latestPanesById } = useAppStore.getState();
    const runtimeTargets: NonNullable<typeof latestTabsById[string]>[] = [];

    for (const id of confirmedIds) {
      const nextTab = latestTabsById[id];
      if (!nextTab) continue;
      const openInAnotherPane = Object.entries(latestPanesById).some(
        ([otherPaneId, pane]) => otherPaneId !== paneId && pane.tabIds.includes(id),
      );
      if (!openInAnotherPane) {
        runtimeTargets.push(nextTab);
      }
    }

    // Remove all confirmed tabs synchronously so React batches them into one UI update
    // instead of waiting for each PTY/runtime teardown sequentially.
    for (const id of confirmedIds) {
      closeTab(id, paneId);
    }

    await Promise.allSettled(runtimeTargets.map((target) => closeTabRuntime(target)));
  }

  function handleCreateSession(request: NewSessionLaunchRequest) {
    if (!currentProject) return;
    setActiveSession(activeSessionId, paneId);
    window.dispatchEvent(
      new CustomEvent<NewSessionLaunchRequest>("session:create-request", { detail: request }),
    );
  }

  const newSessionMenuItems: MenuProps["items"] = [
    {
      key: "terminals",
      type: "group",
      label: t("newSessionMenu.terminals"),
      children: [
        {
          key: "terminal:powershell",
          icon: <AgentIcon agentId="powershell" size={16} />,
          label: t("newSessionMenu.powershell"),
        },
        {
          key: "terminal:cmd",
          icon: <AgentIcon agentId="cmd" size={16} />,
          label: t("newSessionMenu.cmd"),
        },
      ],
    },
    { type: "divider" },
    {
      key: "agents",
      type: "group",
      label: t("newSessionMenu.agents"),
      children: availableAgents === null || loadingAgents
        ? [{ key: "agents:loading", disabled: true, icon: <LoadingOutlined spin />, label: t("newSessionMenu.detecting") }]
        : INTERACTIVE_AGENT_IDS
            .filter((agentId) =>
              availableAgents.some((item) => item.id === agentId && item.installed),
            )
            .map((agentId) => {
              const agent = availableAgents.find((item) => item.id === agentId);
              return {
                key: `agent:${agentId}`,
                icon: <AgentIcon agentId={agentId} size={16} />,
                label: agent?.name ?? getAgentDisplayName(agentId),
              };
            }),
    },
  ];

  function handleNewSessionMenuClick(key: string) {
    if (key === "terminal:powershell" || key === "terminal:cmd") {
      handleCreateSession({ kind: "terminal", shell: key.endsWith("cmd") ? "cmd" : "powershell" });
      return;
    }
    if (!key.startsWith("agent:")) return;
    const agentId = key.slice("agent:".length);
    if (!isAiAgentId(agentId)) return;
    const agent = availableAgents?.find((item) => item.id === agentId && item.installed);
    if (agent) {
      handleCreateSession({ kind: "agent", agent });
    }
  }

  // 原生行、溢出菜单和浏览器回退共用同一份标签顺序与标题。
  const entries = openTabs.flatMap((tabId) => {
    const tab = tabsById[tabId];
    const isSettings = tabId === SETTINGS_ID || tab?.kind === "settings";
    const isScheduledTasks = tabId === SCHEDULED_TASKS_TAB_ID || tab?.kind === "scheduled-tasks";
    const isSkillMarket = tab?.kind === "skill-market";
    const isFile = tab?.kind === "file";
    const isDiff = tab?.kind === "diff";
    const isFileHistory = tab?.kind === "file-history";
    const isFileVersion = tab?.kind === "file-version";
    const isGitLog = tab?.kind === "git-log";
    const hasFileIcon = isFile || isDiff || isFileVersion;
    const tool: TabTool | undefined = isSettings ? "settings" : isScheduledTasks ? "tasks"
      : isSkillMarket ? "market" : isFileHistory || isGitLog ? "history" : undefined;
    const session = tool || hasFileIcon ? null : sessionById.get(tabId);
    if (!tool && !hasFileIcon && !session) return [];
    const filePath = isFile || isFileHistory || isFileVersion ? tab?.resourceId ?? null : null;
    const diffPath = isDiff ? tab?.resourceId ?? null : null;
    const fileHistoryDisplayTitle = isGitLog ? t("gitFileHistory.logTitle") : isFileHistory
      ? t("gitFileHistory.tabTitle", { name: (tab?.resourceId ?? "").split(/[\\/]/).pop() ?? tab?.title ?? "" })
      : null;
    const title = isSettings ? t("common.settings") : isScheduledTasks ? t("scheduledTasks.title")
      : isSkillMarket ? t("settings.skillMarket.title") : fileHistoryDisplayTitle ?? tab?.title ?? session?.name ?? "";
    return [{ tabId, tab, session, tool, title, isFile, hasFileIcon, filePath, diffPath, fileHistoryDisplayTitle }];
  });

  const { native } = useWorkspaceRows(draggingTabId || !entries.length ? null : {
    rowHeight: 36,
    count: entries.length,
    column: (index) => tabRefs.current[entries[index].tabId]?.getBoundingClientRect(),
    read(index, theme) {
      const { tabId, tab, session, tool, title, isFile, hasFileIcon } = entries[index];
      const node = tabRefs.current[tabId];
      const active = tabId === activeSessionId;
      const over = !!node?.matches(":hover, :focus-within");
      const hot = over && !!node?.querySelector(".app-tabbar-action:is(:hover, :focus-within)");
      const close = hot || (isFile && !tab?.dirty && (active || over));
      const visual = hasFileIcon ? getFileVisual(title) : undefined;
      const item = session && useAppStore.getState().projectAttentionItems?.[session.path]?.find((entry) => entry.sessionId === session.id);
      const status = session ? getSessionFeedback(session, item ?? undefined)?.state : undefined;
      return {
        kind: "tab", active, file: isFile, preview: !!tab?.preview, dirty: !!tab?.dirty, close, hot,
        ...(isFile ? fileTabParts(title) : { name: title + (tab?.dirty ? " *" : "") }),
        tool, agent: session ? session.agentId ?? "claude" : undefined,
        status: status === "unknown" ? undefined : status,
        icon: visual?.svg, tint: visual ? chromeColor(visual.color) ?? theme.muted : undefined,
      };
    },
  }, tabListRef);

  const overflowItems: MenuProps["items"] = entries.map(({ tabId, tab, session, title, tool, hasFileIcon }) => {
    const fileVisual = hasFileIcon ? getFileIconByName(title) : null;
    return {
      key: tabId,
      icon: tool === "settings" ? <SettingOutlined /> : tool === "tasks" ? <ClockCircleOutlined />
        : tool === "market" ? <ShopOutlined />
        : tool === "history" ? <HistoryOutlined />
        : fileVisual
          ? <span style={{ color: fileVisual.color }}>{fileVisual.icon}</span>
          : <AgentIcon agentId={session?.agentId ?? "claude"} size={15} />,
      label: <span className="app-tabbar-overflow-label">
        <span className="app-tabbar-overflow-title">{title}{tab?.dirty ? " *" : ""}</span>
        {session && <AgentSessionStatus session={session} />}
      </span>,
    };
  });

  return (
    <div
      ref={tabBarRef}
      data-tabbar-pane={paneId}
      className="app-shell-chrome app-glass-tabbar app-tabbar flex items-end shrink-0"
      style={{
        background: isCrossPaneDropTarget
          ? "color-mix(in srgb, var(--cs-primary) 10%, transparent)"
          : "transparent",
        minHeight: 36,
        boxShadow: isCrossPaneDropTarget
          ? "inset 0 -2px 0 var(--cs-primary)"
          : undefined,
      }}
    >
      <div
        ref={tabListRef}
        className="app-tabbar-tabs"
        role="tablist"
        aria-label={t("tabBar.allTabs")}
        onWheel={(event) => {
          const list = event.currentTarget;
          if (event.ctrlKey || list.scrollWidth <= list.clientWidth || event.deltaX !== 0) return;
          const unit = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? list.clientWidth : 1;
          list.scrollLeft += event.deltaY * unit;
        }}
      >
      {entries.map(({ tabId, tab, session, title, tool, isFile, hasFileIcon, filePath, diffPath, fileHistoryDisplayTitle }, index) => {
        const isActive = tabId === activeSessionId;
        const isDragging = draggingTabId === tabId;
        const fileVisual = !native && hasFileIcon ? getFileIconByName(title) : null;

        return (
          <Dropdown
            key={tabId}
            open={openTabMenuId === tabId}
            onOpenChange={(open) => {
              setOpenTabMenuId(open ? tabId : null);
              if (open) {
                setOverflowMenuOpen(false);
                setNewSessionMenuOpen(false);
              }
            }}
            menu={{
              items: getTabMenuItems(tabId),
              className: "app-tabbar-context-menu",
              onClick: ({ key }) => {
                setOpenTabMenuId(null);
                handleTabMenuClick(key, tabId);
              },
            }}
            trigger={["contextMenu"]}
          >
            <div
              data-tab-id={tabId}
              data-gpui-index={index}
              data-file-tab={isFile ? "" : undefined}
              ref={(node) => {
                tabRefs.current[tabId] = node;
              }}
              className="app-tabbar-tab relative"
            >
              {dropTarget?.tabId === tabId && (
                <div
                  className="absolute top-1 bottom-1 z-20 w-0.5 rounded-full"
                  style={{
                    background: "var(--cs-primary)",
                    left: dropTarget.position === "before" ? 0 : undefined,
                    right: dropTarget.position === "after" ? 0 : undefined,
                  }}
                />
              )}
              <div
                data-active={isActive ? "true" : "false"}
                className={`tab-item app-tab-chrome app-marker-host app-marker-bottom app-glass-tab ${isActive ? "app-glass-tab-active" : ""} flex items-center gap-1.5 px-3 cursor-pointer`}
                style={{
                  opacity: isDragging ? 0.2 : 1,
                  transform: isDragging ? "scale(0.98)" : "none",
                }}
                onPointerDown={(event) => {
                  if (event.button === 1) {
                    event.preventDefault();
                    event.stopPropagation();
                    return;
                  }
                  if (event.button !== 0) return;
                  cleanupPressState();
                  suppressClickRef.current = false;
                  const timer = window.setTimeout(() => {
                    const node = tabRefs.current[tabId];
                    const rect = node?.getBoundingClientRect();
                    suppressClickRef.current = true;
                    document.body.style.userSelect = "none";
                    document.body.style.cursor = "grabbing";
                    if (rect) {
                      setDragPreview({
                        tabId,
                        x: rect.left,
                        y: rect.top,
                        width: rect.width,
                        height: rect.height,
                        offsetX: event.clientX - rect.left,
                        offsetY: event.clientY - rect.top,
                      });
                    }
                    setDragState({
                      type: "tab-reorder",
                      sourceTabId: tabId,
                      sourcePaneId: paneId,
                      targetPaneId: paneId,
                      targetTabId: null,
                      position: null,
                      phase: "dragging",
                      startedAt: Date.now(),
                    });
                  }, LONG_PRESS_MS);
                  pressStateRef.current = {
                    tabId,
                    startX: event.clientX,
                    startY: event.clientY,
                    timer,
                  };
                }}
                onMouseDown={(event) => {
                  if (event.button === 1) event.preventDefault();
                }}
                onAuxClick={(event) => {
                  if (event.button !== 1) return;
                  event.preventDefault();
                  event.stopPropagation();
                  void requestCloseTabs([tabId]);
                }}
                onClick={(event) => {
                  if (suppressClickRef.current) {
                    event.preventDefault();
                    event.stopPropagation();
                    suppressClickRef.current = false;
                    return;
                  }
                  setActiveSession(tabId, paneId);
                }}
                onDoubleClick={() => promoteTab(tabId)}
              >
                <button
                  type="button"
                  role="tab"
                  className="app-tabbar-select"
                  aria-label={tab?.dirty ? title + ", " + t("statusBar.file.unsaved") : title}
                  aria-description={filePath ?? diffPath ?? undefined}
                  aria-selected={isActive}
                  tabIndex={isActive || (!activeTabId && tabId === openTabs[0]) ? 0 : -1}
                  onKeyDown={(event) => {
                    if (event.altKey || event.ctrlKey || event.metaKey || event.nativeEvent.isComposing) return;
                    if (event.key === "Delete") {
                      event.preventDefault();
                      if (!event.repeat) void requestCloseTabs([tabId]);
                      return;
                    }
                    if (!["ArrowLeft", "ArrowRight", "Home", "End"].includes(event.key)) return;
                    event.preventDefault();
                    const tabs = Array.from(tabListRef.current!.querySelectorAll<HTMLButtonElement>('[role="tab"]'));
                    const i = tabs.indexOf(event.currentTarget);
                    const next = event.key === "Home" ? 0 : event.key === "End" ? tabs.length - 1
                      : (i + (event.key === "ArrowLeft" ? -1 : 1) + tabs.length) % tabs.length;
                    const target = tabs[next];
                    const id = target.closest<HTMLElement>("[data-tab-id]")?.dataset.tabId;
                    if (!id) return;
                    target.focus({ preventScroll: true });
                    revealTab(id);
                    setActiveSession(id, paneId);
                  }}
                >
                  {native ? (
                    <span aria-hidden="true" className={session ? "w-[15px]" : hasFileIcon ? "w-4" : "w-3"} />
                  ) : tool === "settings" ? (
                    <SettingOutlined className="text-xs" />
                  ) : tool === "tasks" ? (
                    <ClockCircleOutlined className="text-xs" />
                  ) : tool === "market" ? (
                    <ShopOutlined className="text-xs" />
                  ) : tool === "history" ? (
                    <HistoryOutlined className="text-xs text-[var(--cs-primary)]" />
                  ) : hasFileIcon ? (
                    <span className="text-xs inline-flex" style={{ color: fileVisual?.color }}>{fileVisual?.icon}</span>
                  ) : (
                    <AgentActivityIcon
                      agentId={session?.agentId ?? "claude"}
                      active={session?.active}
                      status={session?.status}
                      size={15}
                    />
                  )}
                  {tool && tool !== "history" ? (
                    <span className="app-tabbar-title text-xs" title={title}>{native ? null : title}</span>
                  ) : hasFileIcon || tool === "history" ? (
                    <Tooltip
                      title={<><div>{fileHistoryDisplayTitle ?? tab?.title}</div><div>{filePath ?? diffPath}</div></>}
                      mouseEnterDelay={0.5}
                      open={suppressTabTooltips ? false : undefined}
                    >
                      <span className={`app-tabbar-title text-xs ${tab?.preview ? "italic" : ""}`}>
                        {native ? (isFile ? title : null) : isFile ? <FileTabLabel title={title} /> : title + (tab?.dirty ? " *" : "")}
                      </span>
                    </Tooltip>
                  ) : (
                    <Tooltip
                      title={tab?.title ?? session!.name}
                      mouseEnterDelay={0.5}
                      open={suppressTabTooltips ? false : undefined}
                    >
                      <span className={`app-tabbar-title text-xs ${tab?.preview ? 'italic opacity-70' : ''}`}>
                        {native ? null : title + (tab?.dirty ? " *" : "")}
                      </span>
                    </Tooltip>
                  )}
                </button>
                <span className="app-tabbar-action">
                  {!native && isFile && tab?.dirty && (
                    <span className="app-tabbar-action-status app-tabbar-unsaved" aria-hidden="true" />
                  )}
                  {session && (
                    <span className="app-tabbar-action-status">
                      <AgentSessionStatus session={session} visible={isActive} compact={native} />
                    </span>
                  )}
                  <Button
                    type="text"
                    size="small"
                    aria-label={t("tabBar.closeTab")}
                    aria-description={title}
                    tabIndex={-1}
                    icon={native ? undefined : <CloseOutlined className="text-[10px]" />}
                    className="tab-close-btn !p-0 !w-5 !h-5 !min-w-0 flex items-center justify-center"
                    style={{ color: "var(--cs-text-tertiary)" }}
                    onPointerDown={(event) => {
                      if (event.button === 0) event.stopPropagation();
                    }}
                    onDoubleClick={(event) => event.stopPropagation()}
                    onClick={(e) => {
                      e.stopPropagation();
                      void requestCloseTabs([tabId]);
                    }}
                  />
                </span>
              </div>
            </div>
          </Dropdown>
        );
      })}
      </div>
      {currentProject && (
        <div
          className="shrink-0 flex items-center justify-center px-1.5 gap-1.5"
          style={{ minHeight: 36 }}
        >
          <Dropdown
            trigger={["click"]}
            placement="bottomLeft"
            open={newSessionMenuOpen}
            onOpenChange={(open) => {
              setNewSessionMenuOpen(open);
              if (open) {
                setOpenTabMenuId(null);
                setOverflowMenuOpen(false);
                void loadAvailableAgents({ showLoading: availableAgents === null });
              }
            }}
            menu={{
              items: newSessionMenuItems,
              onClick: ({ key }) => {
                setNewSessionMenuOpen(false);
                handleNewSessionMenuClick(key);
              },
              style: { minWidth: 244, padding: 6 },
            }}
          >
          <Tooltip
            title={t("newSessionMenu.tooltip")}
            mouseEnterDelay={0.4}
            open={suppressTabTooltips ? false : undefined}
          >
            <button
              type="button"
              aria-label={t("sidebar.newSession")}
              className="app-tabbar-new-button"
            >
              <PlusOutlined style={{ fontSize: 12, fontWeight: 600 }} />
            </button>
          </Tooltip>
          </Dropdown>
        </div>
      )}
      {hasOverflow && (
        <div ref={overflowControlRef} className="app-tabbar-overflow-control">
          <Dropdown
            trigger={["click"]}
            placement="bottomRight"
            open={overflowMenuOpen}
            onOpenChange={(open) => {
              setOverflowMenuOpen(open);
              if (open) {
                setOpenTabMenuId(null);
                setNewSessionMenuOpen(false);
              }
            }}
            menu={{
              items: overflowItems,
              selectable: true,
              selectedKeys: activeTabId ? [activeTabId] : [],
              className: "app-tabbar-overflow-menu",
              onClick: ({ key }) => {
                setOverflowMenuOpen(false);
                if (!useAppStore.getState().panesById[paneId]?.tabIds.includes(key)) return;
                setActiveSession(key, paneId);
                revealTab(key);
              },
            }}
          >
            <Tooltip
              title={t("tabBar.allTabs")}
              mouseEnterDelay={0.4}
              open={suppressTabTooltips ? false : undefined}
            >
              <button
                type="button"
                aria-label={t("tabBar.allTabs")}
                aria-haspopup="menu"
                aria-expanded={overflowMenuOpen}
                className="app-tabbar-mode-button app-tabbar-overflow-button"
              >
                <DownOutlined />
              </button>
            </Tooltip>
          </Dropdown>
        </div>
      )}
      {isActiveMarkdownTab && activeTab ? (
        <div
          className="ml-auto shrink-0 flex items-center pr-2"
          style={{ minHeight: 36 }}
        >
          <MarkdownModeButtons
            mode={activeMarkdownViewMode}
            onChange={(mode) => setTabMarkdownViewMode(activeTab.id, mode)}
          />
        </div>
      ) : activePdfToolbar ? (
        <div className="ml-auto flex min-h-[36px] shrink-0 items-center pr-2">
          <PdfToolbarControls {...activePdfToolbar} compact />
        </div>
      ) : activeTab?.kind === "file" && /\.(html?|xhtml)$/i.test(activeTab.resourceId) ? (
        <div
          className="ml-auto shrink-0 flex items-center pr-2"
          style={{ minHeight: 36 }}
        >
          <Tooltip title={t("fileTabs.openInBrowser")}>
            <Button
              type="text"
              size="small"
              icon={<GlobalOutlined />}
              aria-label={t("fileTabs.openInBrowser")}
              onClick={() => {
                void openInAssociatedApplication(activeTab.resourceId).catch((error) => {
                  message.error(error instanceof Error ? error.message : t("fileTabs.openFailed"));
                });
              }}
            />
          </Tooltip>
        </div>
      ) : null}
      <Modal
        centered
        open={Boolean(pendingRestart)}
        title={t("tabBar.restartSessionTitle", { name: pendingRestart?.name })}
        okText={t("tabBar.restartSession")}
        cancelText={t("common.cancel")}
        okButtonProps={{ danger: true }}
        onOk={confirmRestart}
        onCancel={() => setPendingRestartId(null)}
      >
        <p>{t(pendingRestart && (pendingRestart.agentId === "cmd" || pendingRestart.agentId === "powershell")
          ? "tabBar.restartTerminalDescription" : "tabBar.restartAgentDescription")}</p>
      </Modal>
      <Modal
        centered
        open={Boolean(renamingSession)}
        title={t("sidebar.renameSessionTitle")}
        okText={t("common.confirm")}
        cancelText={t("common.cancel")}
        okButtonProps={{ disabled: !renameValue.trim() }}
        onOk={confirmRenameSession}
        onCancel={() => {
          setRenamingSessionId(null);
          setRenameValue("");
        }}
        destroyOnHidden
      >
        <Input
          value={renameValue}
          onChange={(e) => setRenameValue(e.target.value)}
          onPressEnter={confirmRenameSession}
          placeholder={t("sidebar.sessionNamePlaceholder")}
          autoFocus
        />
      </Modal>
      {dragPreview && typeof document !== "undefined" &&
        createPortal(
          <div
            className="fixed z-[9999] flex items-center gap-1.5 px-3 pointer-events-none"
            style={{
              left: dragPreview.x,
              top: dragPreview.y,
              width: dragPreview.width,
              height: dragPreview.height,
              background: "color-mix(in srgb, var(--cs-bg-card-solid, var(--cs-bg-card)) 98%, white 2%)",
              borderTop: "1px solid color-mix(in srgb, var(--cs-border-card, var(--cs-border-sidebar)) 92%, transparent)",
              borderLeft: "1px solid color-mix(in srgb, var(--cs-border-card, var(--cs-border-sidebar)) 92%, transparent)",
              borderRight: "1px solid color-mix(in srgb, var(--cs-border-card, var(--cs-border-sidebar)) 92%, transparent)",
              borderBottom: "2px solid var(--cs-primary)",
              color: "var(--cs-text-primary)",
              borderRadius: "8px",
              boxShadow: "0 10px 28px rgba(0,0,0,0.22)",
              transform: "rotate(1deg)",
              backdropFilter: "blur(14px) saturate(155%)",
              WebkitBackdropFilter: "blur(14px) saturate(155%)",
            }}
          >
            {(() => {
              const previewTab = tabsById[dragPreview.tabId];
              const isPreviewFile = previewTab?.kind === "file" || previewTab?.kind === "diff";
              const previewFileVisual = isPreviewFile && previewTab?.title ? getFileIconByName(previewTab.title) : null;
              if (dragPreview.tabId === SETTINGS_ID) {
                return <SettingOutlined className="text-xs" />;
              }
              if (dragPreview.tabId === SCHEDULED_TASKS_TAB_ID || previewTab?.kind === "scheduled-tasks") {
                return <ClockCircleOutlined className="text-xs" />;
              }
              if (previewTab?.kind === "skill-market") return <ShopOutlined className="text-xs" />;
              if (previewFileVisual) {
                return <span className="text-xs inline-flex" style={{ color: previewFileVisual.color }}>{previewFileVisual.icon}</span>;
              }
              return (
                <AgentIcon
                  agentId={sessionById.get(dragPreview.tabId)?.agentId ?? "claude"}
                  size={15}
                />
              );
            })()}
            {dragPreview.tabId === SETTINGS_ID ? (
              <span className="text-xs">{t("common.settings")}</span>
            ) : dragPreview.tabId === SCHEDULED_TASKS_TAB_ID || tabsById[dragPreview.tabId]?.kind === "scheduled-tasks" ? (
              <span className="text-xs">{t("scheduledTasks.title")}</span>
            ) : tabsById[dragPreview.tabId]?.kind === "skill-market" ? (
              <span className="text-xs">{t("settings.skillMarket.title")}</span>
            ) : (
              <span className="text-xs truncate">
                {tabsById[dragPreview.tabId]?.title ?? sessionById.get(dragPreview.tabId)?.name}
              </span>
            )}
            <CloseOutlined style={{ fontSize: 10, opacity: 0.55 }} />
          </div>,
          document.body
        )}
    </div>
  );
}

export default TabBar;
