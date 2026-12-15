// @vitest-environment happy-dom
import { act, createElement, StrictMode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { DiffViewer, type DiffViewerProps } from "./DiffViewer";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(), listen: vi.fn(), stop: vi.fn(),
  settings: {
    editorFontSize: 14, language: "zh_CN", nativeEditorLigatures: true,
    tabsById: { diff: { kind: "diff", closable: true } },
    panesById: { left: { id: "left", activeTabId: "diff", tabIds: ["a", "diff", "b"] } },
    activePaneId: "left", openTab: vi.fn(), closeTab: vi.fn(),
  },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("@tauri-apps/api/window", () => ({ getCurrentWindow: () => ({ label: "workbench" }) }));
vi.mock("@tauri-apps/api/event", () => ({ listen: mocks.listen }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/store", () => ({
  useAppStore: Object.assign((selector: (s: typeof mocks.settings) => unknown) => selector(mocks.settings),
    { getState: () => mocks.settings }),
}));

const props: DiffViewerProps = {
  filePath: "src/main.java", tabId: "diff",
  original: "before", modified: "after", originalLabel: "HEAD", modifiedLabel: "Working tree",
};
const stats = { count: 3, added: 7, removed: 4 };
let parent: HTMLDivElement;
let root: Root;
let status: (event: { payload: Record<string, unknown> }) => void;
const render = (changes: Partial<DiffViewerProps> = {}) => act(async () => {
  root.render(createElement(StrictMode, null, createElement(DiffViewer, { ...props, ...changes })));
});
const calls = (name: string) => mocks.invoke.mock.calls.filter(([cmd]) => cmd === name).map(([, args]) => args);

beforeEach(() => {
  vi.clearAllMocks();
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("__TAURI_INTERNALS__", {});
  vi.spyOn(navigator, "platform", "get").mockReturnValue("Win32");
  vi.spyOn(window, "devicePixelRatio", "get").mockReturnValue(1.5);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    return this.hasAttribute("data-native-diff-host") ? new DOMRect(30, 40, 400, 300) : new DOMRect();
  });
  mocks.settings.editorFontSize = 14;
  mocks.listen.mockImplementation(async (_name, handle) => {
    status = handle;
    return mocks.stop;
  });
  mocks.invoke.mockImplementation(async cmd => cmd === "open_native_diff" ? stats : undefined);
  parent = document.body.appendChild(document.createElement("div"));
  root = createRoot(parent);
});

afterEach(async () => {
  await act(async () => root.unmount());
  parent.remove();
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

it("opens once when active, sends physical bounds, reconfigures and hides on tab switches", async () => {
  await render({ isActive: false });
  expect(mocks.invoke).not.toHaveBeenCalled();
  await render();
  expect(mocks.listen).toHaveBeenCalledWith("native-diff-status", expect.any(Function), { target: "workbench" });
  expect(calls("open_native_diff")).toEqual([{
    viewId: expect.any(String), path: "src/main.java", original: "before", modified: "after", sideBySide: true,
    config: expect.objectContaining({ locale: "zh-CN", recovery: false, ligatures: true, font_size: 14 }),
  }]);
  expect(calls("update_native_diff")[0].bounds).toEqual({ x: 45, y: 60, width: 600, height: 450, visible: true });
  expect(parent.querySelector(".cm-editor")).toBeNull();
  const toolbar = parent.querySelector('[role="group"][aria-label="HEAD → Working tree"]')!;
  expect(toolbar.textContent).toContain("src/main.java");
  expect(toolbar.querySelectorAll("button[aria-keyshortcuts]")).toHaveLength(2);
  expect(toolbar.textContent).toContain("−4");
  expect(parent.textContent).toContain("+7");
  expect(parent.textContent).toContain("1 / 3");
  mocks.settings.editorFontSize = 17;
  await render();
  expect(calls("update_native_diff").at(-1).config.font_size).toBe(17);
  await render({ isActive: false });
  expect(calls("update_native_diff").at(-1).bounds.visible).toBe(false);
  await render();
  expect(calls("update_native_diff").at(-1).bounds.visible).toBe(true);
  expect(calls("open_native_diff")).toHaveLength(1);
});

it("routes native status and keyboard shortcuts only for this visible diff", async () => {
  await render({ sideBySide: false });
  const [{ viewId, sideBySide }] = calls("open_native_diff");
  expect(sideBySide).toBe(false);
  const next = parent.querySelector<HTMLButtonElement>('[aria-keyshortcuts="F7"]')!;
  await act(async () => next.click());
  expect(calls("update_native_diff").at(-1)).toEqual({ viewId, index: 1 });
  await act(async () => next.dispatchEvent(new KeyboardEvent("keydown", { key: "F7", shiftKey: true, bubbles: true })));
  expect(calls("update_native_diff").at(-1)).toEqual({ viewId, index: 0 });
  act(() => status({ payload: { viewId: "other", shortcut: "close", index: 1 } }));
  expect(mocks.settings.closeTab).not.toHaveBeenCalled();
  act(() => status({ payload: { viewId, index: 2 } }));
  expect(next.disabled).toBe(true);
  expect(parent.textContent).toContain("3 / 3");
  status({ payload: { viewId, shortcut: "previousTab" } });
  expect(mocks.settings.openTab).toHaveBeenLastCalledWith("a");
  status({ payload: { viewId, shortcut: "nextTab" } });
  expect(mocks.settings.openTab).toHaveBeenLastCalledWith("b");
  status({ payload: { viewId, shortcut: "close" } });
  expect(mocks.settings.closeTab).toHaveBeenCalledWith("diff", "left");
  await render({ isActive: false, sideBySide: false });
  status({ payload: { viewId, shortcut: "close" } });
  expect(mocks.settings.closeTab).toHaveBeenCalledTimes(1);
});

it("waits for stale opens to resolve before closing without revealing or publishing stale statistics", async () => {
  let finish!: (data: typeof stats) => void;
  mocks.invoke.mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
  await render();
  const [{ viewId }] = calls("open_native_diff");
  await render({ modified: "changed", sideBySide: false });
  expect(calls("close_native_diff")).toEqual([]);
  expect(calls("open_native_diff")[1].viewId).not.toBe(viewId);
  await act(async () => finish({ count: 33, added: 80, removed: 1 }));
  expect(calls("close_native_diff")).toEqual([{ viewId }]);
  expect(mocks.stop).toHaveBeenCalledTimes(1);
  expect(calls("update_native_diff").some(call => call.viewId === viewId)).toBe(false);
  expect(parent.textContent).toContain("1 / 3");
});

it("does not reveal a tab deactivated during startup and coalesces changes to its pending frame", async () => {
  let ready!: (data: typeof stats) => void;
  mocks.invoke.mockImplementationOnce(() => new Promise(resolve => { ready = resolve; }));
  await render();
  mocks.settings.editorFontSize = 16;
  await render();
  mocks.settings.editorFontSize = 19;
  await render({ isActive: false });
  expect(calls("update_native_diff")).toHaveLength(0);
  await act(async () => ready(stats));
  expect(calls("update_native_diff")).toMatchObject([{ bounds: { visible: false }, config: { font_size: 19 } }]);
  await render();
  expect(calls("update_native_diff").at(-1).bounds.visible).toBe(true);
  expect(calls("open_native_diff")).toHaveLength(1);
});

it("releases a pending listener without opening if the view disappears before subscription", async () => {
  let subscribe!: (stop: () => void) => void;
  mocks.listen.mockImplementationOnce(() => new Promise(resolve => { subscribe = resolve; }));
  await render();
  await act(async () => root.render(null));
  await act(async () => subscribe(mocks.stop));
  expect(mocks.stop).toHaveBeenCalledTimes(1);
  expect(mocks.invoke).not.toHaveBeenCalled();
});

it.each(["open", "event", "update"])("falls back to CodeMirror after %s failure and cleans up", async failure => {
  vi.spyOn(console, "warn").mockImplementation(() => {});
  if (failure === "open") mocks.invoke.mockRejectedValueOnce(new Error("startup"));
  if (failure === "update") mocks.invoke.mockResolvedValueOnce(stats).mockRejectedValueOnce(new Error("layout"));
  await render();
  const [{ viewId }] = calls("open_native_diff");
  if (failure === "event") await act(async () => status({ payload: { viewId, error: "lost window" } }));
  expect(calls("close_native_diff")).toEqual([{ viewId }]);
  expect(mocks.stop).toHaveBeenCalledTimes(1);
  expect(parent.querySelectorAll(".cm-editor")).toHaveLength(2);
  expect(parent.textContent).toContain("−1");
  expect(parent.textContent).toContain("+1");
  expect(parent.querySelector("[data-native-diff-host]")).toBeNull();
});

it("keeps More last without separate Git and file list buttons", async () => {
  await render();
  const layout = parent.querySelector('button[aria-label="diffTools.unified"]')!;
  const buttons = layout.parentElement!.querySelectorAll("button");
  const labels = Array.from(buttons, button => button.getAttribute("aria-label"));
  expect(labels.at(-1)).toBe("diffTools.more");
  expect(labels).not.toContain("Git");
  expect(labels).not.toContain("diffTools.files");
});

it("routes toolbar commands to the live diff and restores native rendering after folding and wrapping", async () => {
  const refresh = vi.fn(async () => {});
  const same = Array.from({ length: 24 }, (_, i) => "same " + i).join("\n");
  await render({ original: same + "\nbefore", modified: same + "\nafter", onRefresh: refresh });
  const click = (tool: string) => act(async () => {
    parent.querySelector<HTMLButtonElement>('[aria-label="diffTools.' + tool + '"]')!.click();
  });
  await click("refresh");
  expect(refresh).toHaveBeenCalledOnce();
  await click("find");
  expect(calls("update_native_diff").at(-1)).toMatchObject({ findRight: true });
  await act(async () => { parent.querySelector<HTMLButtonElement>('[aria-keyshortcuts="F7"]')!.click(); });
  await click("unified");
  expect(calls("update_native_diff").at(-1)).toMatchObject({ index: 1 });
  expect(calls("open_native_diff").at(-1)).toMatchObject({ sideBySide: false });
  await click("wrap");
  expect(parent.querySelector(".cm-lineWrapping")).toBeTruthy();
  await click("collapse");
  expect(parent.querySelector(".cm-collapsedLines")).toBeTruthy();
  await click("split");
  expect(parent.querySelectorAll(".cm-editor")).toHaveLength(2);
  expect(parent.querySelectorAll(".cm-collapsedLines")).toHaveLength(2);
  await click("wrap");
  expect(parent.querySelector(".cm-lineWrapping")).toBeNull();
  await click("find");
  expect(parent.querySelector(".cm-search")).toBeTruthy();
  await click("collapse");
  expect(parent.querySelector(".cm-editor")).toBeNull();
  expect(calls("open_native_diff").at(-1)).toMatchObject({ sideBySide: true });
});

it("accepts native hunk requests only from the active live comparison and scales the menu point", async () => {
  const onHunk = vi.fn();
  await render({ hunkStaged: false, onHunk });
  const { viewId, hunkStaged } = calls("open_native_diff")[0];
  expect(hunkStaged).toBe(false);
  const hunk = { action: "menu", range: [1, 0, 1, 3], x: 60, y: 90 };
  status({ payload: { viewId: "stale", hunk } });
  status({ payload: { viewId, hunk } });
  expect(onHunk).toHaveBeenCalledWith("menu", hunk.range, 40, 60);
  await render({ hunkStaged: false, isActive: false, onHunk });
  status({ payload: { viewId, hunk } });
  await render({ onHunk });
  status({ payload: { viewId: calls("open_native_diff").at(-1).viewId, hunk } });
  expect(onHunk).toHaveBeenCalledOnce();
});
