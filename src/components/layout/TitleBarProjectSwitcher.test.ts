import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { ReactElement, ReactNode } from "react";

const mocks = vi.hoisted(() => ({
  index: 0,
  open: vi.fn(),
  setPending: vi.fn(),
  removeRecent: vi.fn(),
  setEditor: vi.fn(),
  currentProject: null as { name: string; path: string } | null,
  recentProjects: [] as { name: string; path: string }[],
  windows: [] as { label: string; mode: string; projectName?: string; projectPath: string | null }[],
  cleanups: [] as (() => void)[],
}));
vi.mock("react", async (original) => ({
  ...await original<typeof import("react")>(),
  useRef: (current: unknown) => ({ current }),
  useState: (initial: unknown) => {
    const index = mocks.index++;
    return [index === 7 ? "D:/target" : initial, index === 7 ? mocks.setPending : vi.fn()];
  },
  useEffect: (effect: () => (() => void) | undefined, deps: unknown[]) => {
    if (deps[0] === "D:/target") { const cleanup = effect(); if (cleanup) mocks.cleanups.push(cleanup); }
  },
}));
vi.mock("antd", () => ({ Button: "button", Checkbox: "checkbox", Input: "input", Modal: "modal", Popover: "popover", message: {} }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/hooks/useProjectLauncher", () => ({
  useProjectLauncher: () => ({
    currentProject: mocks.currentProject,
    recentProjects: mocks.recentProjects,
    openProject: mocks.open,
    removeRecentProject: mocks.removeRecent,
  }),
}));
vi.mock("@/store", () => ({ useAppStore: (select: (state: unknown) => unknown) => select({ projectOpenBehavior: "ask", sessions: [], tabsById: {} }) }));
vi.mock("@/store/slices/openProjects", () => ({ useOpenProjectsStore: (select: (state: unknown) => unknown) => select({ windows: mocks.windows }) }));
vi.mock("@/store/slices/projectIcons", () => ({
  useProjectIconsStore: Object.assign(vi.fn(), {
    getState: () => ({ setEditor: mocks.setEditor }),
  }),
}));
vi.mock("./ProjectIcon", () => ({ ProjectIcon: "icon" }));
vi.mock("./ProjectIconEditor", () => ({ ProjectIconEditor: "editor" }));
vi.mock("./CloneRepositoryModal", () => ({ default: "clone" }));
vi.mock("@/lib/api", () => ({ createProjectDirectory: vi.fn(), onProjectIconPreferenceUpdated: vi.fn() }));
vi.mock("@/lib/sessions", () => ({ isSessionTurnRunning: () => false }));
vi.mock("@tauri-apps/plugin-dialog", () => ({ open: vi.fn() }));
import TitleBarProjectSwitcher from "./TitleBarProjectSwitcher";

type Element = ReactElement<{
  children?: ReactNode;
  className?: string;
  content?: Element;
  open?: boolean;
  footer?: Element;
  onClick?: (event?: { stopPropagation: () => void }) => void;
  "data-current"?: string;
  "aria-label"?: string;
}>;

function collectElements(node: ReactNode, predicate: (el: Element) => boolean, acc: Element[] = []): Element[] {
  if (!node || typeof node !== "object") return acc;
  if (Array.isArray(node)) {
    for (const child of node) collectElements(child, predicate, acc);
    return acc;
  }
  const el = node as Element;
  if (predicate(el)) acc.push(el);
  if (el.props?.children) collectElements(el.props.children, predicate, acc);
  return acc;
}

let buttons: Element[];
beforeEach(() => {
  vi.clearAllMocks();
  mocks.index = 0;
  mocks.currentProject = null;
  mocks.recentProjects = [];
  mocks.windows = [];
  vi.stubGlobal("window", new EventTarget());
  const tree = TitleBarProjectSwitcher() as Element;
  const children = tree.props.children as Element[];
  const modal = children.find((child) => child.props.open === true)!;
  buttons = modal.props.footer!.props.children as Element[];
});
afterEach(() => { mocks.cleanups.splice(0).forEach((cleanup) => cleanup()); vi.unstubAllGlobals(); });

it.each([0, 1, 2])("leaves Enter available to the focused footer button %s", (index) => {
  const event = new Event("keydown", { cancelable: true });
  Object.assign(event, { key: "Enter" });
  window.dispatchEvent(event);
  expect(event.defaultPrevented).toBe(false);
  expect(mocks.open).not.toHaveBeenCalled();
  // 浏览器原生按钮激活随后只执行焦点按钮自己的 click handler。
  buttons[index].props.onClick!();
  if (index === 2) {
    expect(mocks.open).not.toHaveBeenCalled();
    expect(mocks.setPending).toHaveBeenCalledWith(null);
  } else {
    expect(mocks.open).toHaveBeenCalledWith("D:/target", index === 0 ? "current_window" : "new_window");
  }
});

it("places active check beside project name and keeps trailing rail aligned for actions only", () => {
  mocks.index = 0;
  mocks.currentProject = { name: "zhubao", path: "E:/7.project/test/zhubao" };
  mocks.windows = [
    { label: "main", mode: "project", projectName: "zhubao", projectPath: "E:/7.project/test/zhubao" },
    { label: "w2", mode: "project", projectName: "renmin", projectPath: "E:/7.project/git/renmin" },
  ];
  mocks.recentProjects = [
    { name: "zhubao", path: "E:/7.project/test/zhubao" },
    { name: "kehui", path: "E:/7.project/git/kehui" },
  ];

  const tree = TitleBarProjectSwitcher() as Element;
  const popover = (tree.props.children as Element[]).find((child) => child.type === "popover")!;
  const rows = collectElements(popover.props.content, (el) => el.props.className === "app-project-switcher-row");
  expect(rows).toHaveLength(3);

  const [currentRow, otherOpenRow, recentRow] = rows;
  expect(currentRow.props["data-current"]).toBe("true");
  expect(otherOpenRow.props["data-current"]).toBe("false");

  const currentHeadingChecks = collectElements(
    collectElements(currentRow, (el) => el.props.className === "app-project-switcher-row-heading")[0],
    (el) => el.props.className === "app-project-switcher-row-check",
  );
  expect(currentHeadingChecks).toHaveLength(1);

  const currentActions = collectElements(
    collectElements(currentRow, (el) => el.props.className === "app-project-switcher-row-actions")[0],
    (el) => el.type === "button",
  );
  const otherOpenActions = collectElements(
    collectElements(otherOpenRow, (el) => el.props.className === "app-project-switcher-row-actions")[0],
    (el) => el.type === "button",
  );
  const recentActions = collectElements(
    collectElements(recentRow, (el) => el.props.className === "app-project-switcher-row-actions")[0],
    (el) => el.type === "button",
  );

  expect(currentActions).toHaveLength(1);
  expect(otherOpenActions).toHaveLength(1);
  expect(recentActions).toHaveLength(2);

  const stopPropagation = vi.fn();
  recentActions[1].props.onClick!({ stopPropagation });
  expect(stopPropagation).toHaveBeenCalledTimes(1);
  expect(mocks.removeRecent).toHaveBeenCalledWith("E:/7.project/git/kehui");
});
