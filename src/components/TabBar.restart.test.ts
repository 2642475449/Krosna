import { isValidElement, type ReactElement, type ReactNode } from "react";
import { beforeEach, expect, it, vi } from "vitest";
import type { Session } from "@/types";
import type { DragState } from "@/store/types";
import { sidebarPalette, type RowSource } from "@/lib/workspaceRows";

interface TestTab {
  id: string;
  kind: string;
  title: string;
  resourceId: string;
  dirty?: boolean;
  preview?: boolean;
}

interface TestState {
  sessions: Session[];
  tabsById: Record<string, TestTab>;
  panesById: Record<string, { tabIds: string[] }>;
  currentProject: { path: string } | null;
  dragState: DragState | null;
  moveTab: ReturnType<typeof vi.fn>;
  reorderTabs: ReturnType<typeof vi.fn>;
  defaultTerminalShell: string;
  setActiveSession: ReturnType<typeof vi.fn>;
  closeTab: ReturnType<typeof vi.fn>;
  splitTab: ReturnType<typeof vi.fn>;
  setDragState: ReturnType<typeof vi.fn>;
  promoteTab: ReturnType<typeof vi.fn>;
  updateSession: ReturnType<typeof vi.fn>;
  togglePinSession: ReturnType<typeof vi.fn>;
  archiveSession: ReturnType<typeof vi.fn>;
}

const mocks = vi.hoisted(() => ({
  state: {} as TestState,
  source: null as RowSource | null,
  native: false,
  dragEffect: null as (() => () => void) | null,
  restart: vi.fn(),
  archiveRuntime: vi.fn(),
  slots: [] as unknown[],
  cursor: 0,
}));

// 直接调用组件并检查 React 元素树：只模拟 hook 调度，不创建 DOM 或运行浏览器副作用。
vi.mock("react", async (importOriginal) => ({
  ...await importOriginal<typeof import("react")>(),
  useCallback: (callback: unknown) => callback,
  useMemo: (factory: () => unknown) => factory(),
  useRef: (value: unknown) => ({ current: value }),
  useEffect: (effect: () => () => void, dependencies?: unknown[]) => {
    if (dependencies?.includes(mocks.state.setDragState)) mocks.dragEffect = effect;
  },
  useLayoutEffect: () => {},
  useState: (initial: unknown) => {
    const index = mocks.cursor++;
    if (!(index in mocks.slots)) mocks.slots[index] = initial;
    return [mocks.slots[index], (next: unknown) => {
      mocks.slots[index] = typeof next === "function" ? next(mocks.slots[index]) : next;
    }];
  },
}));
vi.mock("react-dom", () => ({ createPortal: vi.fn() }));
vi.mock("antd", () => ({
  Button: "test-button", Tooltip: "test-tooltip", Dropdown: "test-dropdown", Input: "test-input", Modal: "test-modal",
  message: { error: vi.fn(), success: vi.fn() },
}));
vi.mock("@ant-design/icons", () => Object.fromEntries([
  "CloseOutlined", "ExportOutlined", "LoadingOutlined", "SettingOutlined", "PlusOutlined",
  "FolderOpenOutlined", "CopyOutlined", "StopOutlined", "CloseCircleOutlined", "ClockCircleOutlined",
  "ShopOutlined", "ReloadOutlined", "DownOutlined", "AimOutlined", "EditOutlined", "HistoryOutlined", "InboxOutlined",
  "PushpinOutlined", "PushpinFilled",
].map((name) => [name, `test-${name}`])));
vi.mock("@/store", () => ({ useAppStore: Object.assign(
  (select: (state: TestState) => unknown) => select(mocks.state),
  { getState: () => mocks.state },
) }));
vi.mock("@/hooks/useWorkspaceRows", () => ({
  useWorkspaceRows: (source: RowSource | null) => {
    mocks.source = source;
    return { native: mocks.native && source !== null };
  },
}));
vi.mock("@/hooks/useResumeSession", () => ({ useResumeSession: () => mocks.restart }));
vi.mock("@/store/slices/shortcutSlice", () => ({ useShortcutStore: () => null }));
vi.mock("@/store/slices/pdfViewerToolbar", () => ({ usePdfViewerToolbarStore: () => undefined }));
vi.mock("@/lib/appShortcuts", () => ({ getAppShortcut: () => null }));
vi.mock("@/lib/api", () => ({
  inspectAgentClis: vi.fn(), openInAssociatedApplication: vi.fn(), openInFileManager: vi.fn(),
}));
vi.mock("@/lib/tabClose", () => ({
  archiveSessionRuntime: mocks.archiveRuntime, closeTabRuntime: vi.fn(), confirmCloseTab: vi.fn(),
}));
vi.mock("@/lib/fileIcon", () => ({
  getFileIconByName: () => ({ color: "", icon: null }),
  getFileVisual: () => ({ color: "#abc", svg: "<svg/>" }),
}));
vi.mock("@/lib/scheduledTasks", () => ({ SCHEDULED_TASKS_TAB_ID: "scheduled" }));
vi.mock("@/components/ui/ShortcutHint", () => ({ ShortcutHint: "test-shortcut" }));
vi.mock("@/components/AgentIcon", () => ({ AgentIcon: "test-agent-icon" }));
vi.mock("@/components/AgentActivityIcon", () => ({ AgentActivityIcon: "test-agent-activity" }));
vi.mock("@/components/AgentSessionStatus", () => ({ AgentSessionStatus: "test-agent-status" }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

import TabBar from "./TabBar";

interface MenuItem { key?: string; disabled?: boolean }
interface DropdownProps {
  children?: ReactNode;
  open: boolean;
  trigger: string[];
  onOpenChange: (open: boolean) => void;
  menu: { items: MenuItem[]; onClick: (event: { key: string }) => void };
}
interface ModalProps {
  children?: ReactNode;
  open: boolean;
  onOk: () => void;
  onCancel: () => void;
}

function elements(node: ReactNode): ReactElement<Record<string, unknown>>[] {
  if (Array.isArray(node)) return node.flatMap(elements);
  if (!isValidElement<Record<string, unknown>>(node)) return [];
  return [node, ...elements(node.props.children as ReactNode)];
}

function render() {
  mocks.cursor = 0;
  const tree = TabBar({ paneId: "main", tabIds: mocks.state.panesById.main.tabIds, activeTabId: "agent" });
  const nodes = elements(tree);
  const menus = nodes.filter((node) => node.type === "test-dropdown" &&
    (node.props.trigger as string[]).includes("contextMenu")) as unknown as ReactElement<DropdownProps>[];
  const tooltips = nodes.filter((node) => node.type === "test-tooltip") as unknown as ReactElement<{ open?: boolean }>[];
  const modal = nodes.find((node) => node.type === "test-modal") as unknown as ReactElement<ModalProps>;
  return { menus, tooltips, modal };
}

function selectRestart() {
  render().menus[0].props.onOpenChange(true);
  expect(render().menus[0].props.open).toBe(true);
  render().menus[0].props.menu.onClick({ key: "restart" });
  return render();
}

beforeEach(() => {
  vi.clearAllMocks();
  mocks.native = false;
  mocks.dragEffect = null;
  mocks.source = null;
  mocks.slots = [];
  mocks.cursor = 0;
  mocks.restart.mockResolvedValue(undefined);
  mocks.archiveRuntime.mockResolvedValue(undefined);
  mocks.state = {
    sessions: [{ id: "agent", name: "Original name", path: "D:/project", createdAt: 1,
      agentId: "codex", active: true, status: "running" }],
    tabsById: { agent: { id: "agent", kind: "session", title: "Original name", resourceId: "agent" } },
    panesById: { main: { tabIds: ["agent"] } },
    currentProject: { path: "D:/project" }, dragState: null, defaultTerminalShell: "powershell",
    setActiveSession: vi.fn(), closeTab: vi.fn(), splitTab: vi.fn(), promoteTab: vi.fn(),
    moveTab: vi.fn(), reorderTabs: vi.fn(), setDragState: vi.fn((next) => { mocks.state.dragState = next; }),
    updateSession: vi.fn(), togglePinSession: vi.fn(), archiveSession: vi.fn(),
  };
});

it("offers restart first only on session menus", () => {
  for (const [id, kind] of [["file", "file"], ["diff", "diff"], ["__settings__", "settings"],
    ["scheduled", "scheduled-tasks"], ["market", "skill-market"]]) {
    mocks.state.tabsById[id] = { id, kind, title: id, resourceId: id };
    mocks.state.panesById.main.tabIds.push(id);
  }
  const { menus } = render();
  expect(menus).toHaveLength(6);
  expect(menus[0].props.menu.items[0].key).toBe("restart");
  for (const menu of menus.slice(1)) {
    expect(menu.props.menu.items.some((item) => item.key === "restart")).toBe(false);
  }
});

it("disables restart while starting and guards stale menu clicks", () => {
  mocks.state.sessions[0].status = "starting";
  expect(render().menus[0].props.menu.items[0]).toMatchObject({ key: "restart", disabled: true });
  const result = selectRestart();
  expect(result.modal.props.open).toBe(false);
  expect(mocks.restart).not.toHaveBeenCalled();
});

it("closes the dropdown before showing running-agent confirmation and respects cancel", () => {
  const { menus, modal } = selectRestart();
  expect(menus[0].props.open).toBe(false);
  expect(modal.props.open).toBe(true);
  expect(mocks.restart).not.toHaveBeenCalled();
  modal.props.onCancel();
  expect(render().modal.props.open).toBe(false);
  expect(mocks.restart).not.toHaveBeenCalled();
});

it("restarts the original running session after confirmation without moving its tab", () => {
  selectRestart().modal.props.onOk();
  expect(mocks.restart).toHaveBeenCalledExactlyOnceWith("agent", { restart: true });
  expect(render().modal.props.open).toBe(false);
  expect(mocks.state.sessions[0].name).toBe("Original name");
  expect(mocks.state.panesById.main.tabIds).toEqual(["agent"]);
  expect(mocks.state.closeTab).not.toHaveBeenCalled();
  expect(mocks.state.setActiveSession).not.toHaveBeenCalled();
});

it.each(["waiting", "completed"] as const)("restarts an idle %s agent directly", (status) => {
  mocks.state.sessions[0].status = status;
  const { menus, modal } = selectRestart();
  expect(menus[0].props.open).toBe(false);
  expect(modal.props.open).toBe(false);
  expect(mocks.restart).toHaveBeenCalledExactlyOnceWith("agent", { restart: true });
});

it("restarts an exited session directly", () => {
  mocks.state.sessions[0].active = false;
  mocks.state.sessions[0].status = "stopped";
  expect(selectRestart().modal.props.open).toBe(false);
  expect(mocks.restart).toHaveBeenCalledExactlyOnceWith("agent", { restart: true });
});

it.each(["cmd", "powershell"] as const)("confirms restarting a live %s terminal", (agentId) => {
  mocks.state.sessions[0].agentId = agentId;
  mocks.state.sessions[0].status = "waiting";
  const { modal } = selectRestart();
  expect(modal.props.open).toBe(true);
  expect(elements(modal.props.children)[0].props.children).toBe("tabBar.restartTerminalDescription");
  expect(mocks.restart).not.toHaveBeenCalled();
  modal.props.onOk();
  expect(mocks.restart).toHaveBeenCalledExactlyOnceWith("agent", { restart: true });
});

it.each(["project", "closed", "removed", "starting"] as const)(
  "does not execute a pending restart after its target becomes %s", (change) => {
    const { modal } = selectRestart();
    if (change === "project") mocks.state.currentProject = { path: "D:/other" };
    if (change === "closed") mocks.state.panesById.main.tabIds = [];
    if (change === "removed") mocks.state.sessions = [];
    if (change === "starting") mocks.state.sessions[0].status = "starting";
    // 使用确认框原有回调，验证执行前重新检查最新 store，而非依赖重渲染或 effect。
    modal.props.onOk();
    expect(mocks.restart).not.toHaveBeenCalled();
    expect(render().modal.props.open).toBe(false);
  },
);

it("omits file path actions on session menus while keeping them on file and diff menus with close actions last", () => {
  for (const [id, kind] of [["file", "file"], ["diff", "diff"]]) {
    mocks.state.tabsById[id] = { id, kind, title: id, resourceId: `D:/project/${id}.ts` };
    mocks.state.panesById.main.tabIds.push(id);
  }
  const { menus } = render();
  const keysOf = (index: number) => menus[index].props.menu.items
    .map((item) => item.key ?? "divider");

  expect(keysOf(0)).toEqual([
    "restart", "rename", "pin", "archive", "divider",
    "split-right-move", "split-down-move", "divider",
    "close", "close-others", "close-all",
  ]);
  expect(keysOf(1)).toEqual([
    "split-right-move", "split-down-move", "divider",
    "copy-path", "reveal-in-explorer", "open-folder", "git-file-history", "open-associated-app", "divider",
    "close", "close-others", "close-all",
  ]);
  expect(keysOf(2)).toEqual([
    "split-right-move", "split-down-move", "divider",
    "copy-path", "reveal-in-explorer", "git-file-history", "open-associated-app", "divider",
    "close", "close-others", "close-all",
  ]);
});

it("suppresses tab bar tooltips while a tab context menu is open and restores them on close", () => {
  const initial = render();
  expect(initial.tooltips.length).toBeGreaterThan(0);
  expect(initial.tooltips.every((tip) => tip.props.open === undefined)).toBe(true);

  initial.menus[0].props.onOpenChange(true);
  const whileOpen = render();
  expect(whileOpen.tooltips.every((tip) => tip.props.open === false)).toBe(true);

  whileOpen.menus[0].props.onOpenChange(false);
  const afterClose = render();
  expect(afterClose.tooltips.every((tip) => tip.props.open === undefined)).toBe(true);
});

it("keeps session activity, file suffixes, dirty and preview states in native tab order", () => {
  mocks.native = true;
  const state = mocks.state;
  state.tabsById.file = { id: "file", kind: "file", resourceId: "folder/入口.ts", title: "入口.ts", dirty: true };
  state.tabsById.hidden = { id: "hidden", kind: "file", resourceId: ".env", title: ".env", preview: true };
  state.tabsById.diff = { id: "diff", kind: "diff", resourceId: "file.ts", title: "file.ts (index)", preview: true };
  state.panesById.main.tabIds.push("closed", "file", "hidden", "diff");
  const { menus } = render();
  const source = mocks.source;
  expect(menus).toHaveLength(4);
  expect(source).toMatchObject({ rowHeight: 36, count: 4 });
  const theme = sidebarPalette({ getPropertyValue: () => "#abc" } as unknown as CSSStyleDeclaration);
  expect(source?.read(0, theme)).toMatchObject({ kind: "tab", name: "Original name", agent: "codex", active: true, status: "running" });
  expect(source?.read(1, theme)).toMatchObject({ name: "入口", extension: ".ts", dirty: true, file: true, close: false });
  expect(source?.read(2, theme)).toMatchObject({ name: ".env", extension: undefined, preview: true });
  expect(source?.read(3, theme)).toMatchObject({ name: "file.ts (index)", file: false, preview: true });
});

it.each(["main", "other"])("returns native tabs to the existing long-press gesture for drops into %s", (pane) => {
  mocks.native = true;
  const { state } = mocks;
  state.tabsById.target = { id: "target", kind: "file", title: "target.rs", resourceId: "target.rs" };
  state.panesById.main.tabIds.push("target");
  const { menus } = render();
  expect(mocks.source?.count).toBe(2);
  const item = elements(menus[0]).find((el) => String(el.props.className).includes("app-tab-chrome"));
  const events = new Map<string, (point?: { clientX: number; clientY: number }) => void>();
  const target = {
    dataset: { tabId: "target" },
    getBoundingClientRect: () => ({ left: 200, top: 40, right: 400, bottom: 76, width: 200 }),
  };
  const bar = { dataset: { tabbarPane: pane }, querySelectorAll: () => [target] };
  const timers: (() => void)[] = [];
  vi.stubGlobal("window", {
    setTimeout: (fn: () => void) => timers.push(fn),
    addEventListener: events.set.bind(events), removeEventListener: events.delete.bind(events),
  });
  vi.stubGlobal("document", {
    body: { style: {} }, elementFromPoint: () => ({ closest: () => bar }),
  });
  try {
    const down = item?.props.onPointerDown as (point: { button: number; clientX: number; clientY: number }) => void;
    down({ button: 0, clientX: 80, clientY: 56 });
    expect(state.dragState).toBeNull();
    timers[0]();
    expect(state.dragState).toMatchObject({ phase: "dragging", sourceTabId: "agent" });
    render();
    expect(mocks.source).toBeNull();
    const cleanup = mocks.dragEffect?.();
    events.get("pointermove")?.({ clientX: 364, clientY: 57 });
    events.get("pointerup")?.();
    if (pane === "main") {
      expect(state.reorderTabs).toHaveBeenCalledExactlyOnceWith("agent", "target", "after", "main");
    } else {
      expect(state.moveTab).toHaveBeenCalledExactlyOnceWith("agent", "main", "other", "target", "after");
    }
    cleanup?.();
    expect(state.dragState).toBeNull();
    render();
    expect(mocks.source?.count).toBe(2);
  } finally {
    vi.unstubAllGlobals();
  }
});
