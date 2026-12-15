// @vitest-environment happy-dom
import { act, createElement, StrictMode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import NativeEditorHost, { nativeEditorBounds } from "./NativeEditorHost";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn(async () => undefined) }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
const settings = vi.hoisted(() => ({ editorFontSize: 14, language: "zh_CN", nativeEditorRecovery: true, nativeEditorLigatures: false }));
vi.mock("@/store", () => ({ useAppStore: (select: (s: typeof settings) => unknown) => select(settings) }));

const ipc = vi.mocked(invoke);
const onReady = vi.fn();
const onError = vi.fn();
const expected = { x: 151, y: 90, width: 600, height: 450, visible: true };
let root: Root;
let parent: HTMLDivElement;
let rect: DOMRect;
let resize: () => void;
let dpr: number;
let pointed: Element | null;

beforeEach(() => {
  vi.clearAllMocks();
  settings.editorFontSize = 14;
  settings.nativeEditorLigatures = false;
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.stubGlobal("ResizeObserver", class {
    constructor(callback: () => void) { resize = callback; }
    observe() {}
    disconnect() {}
  });
  dpr = 1.5;
  pointed = null;
  rect = new DOMRect(100.4, 60, 400, 300);
  vi.spyOn(window, "devicePixelRatio", "get").mockImplementation(() => dpr);
  vi.spyOn(document, "elementFromPoint").mockImplementation(() => pointed);
  vi.spyOn(HTMLElement.prototype, "getBoundingClientRect").mockImplementation(function (this: HTMLElement) {
    return this.hasAttribute("data-native-editor-host") ? rect : new DOMRect();
  });
  parent = document.createElement("div");
  document.body.append(parent);
  root = createRoot(parent);
});

afterEach(async () => {
  await act(async () => root.unmount());
  parent.remove();
  document.documentElement.removeAttribute("data-theme");
  vi.restoreAllMocks();
  vi.unstubAllGlobals();
});

const host = () => parent.querySelector<HTMLElement>("[data-native-editor-host]")!;
const render = (isActive = true, path = "test.ts") => act(async () => {
  root.render(createElement(StrictMode, null, createElement(NativeEditorHost, {
    projectPath: "D:/workspace", path, isActive, onReady, onError,
  })));
});
const nextFrame = () => new Promise<void>((resolve) => requestAnimationFrame(() => resolve()));

it("attaches exactly once in StrictMode with physical bounds and hides while the tab is inactive", async () => {
  await render(false);
  expect(ipc).not.toHaveBeenCalled();
  await render();
  expect(ipc).toHaveBeenCalledTimes(2);
  expect(ipc).toHaveBeenNthCalledWith(1, "attach_native_editor", {
    viewId: expect.any(String), projectPath: "D:/workspace", path: "test.ts",
    config: expect.objectContaining({ locale: "zh-CN", font_size: 14, recovery: true }),
    bounds: { ...expected, visible: false },
  });
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", { viewId: expect.any(String), bounds: expected });
  expect(onReady).toHaveBeenCalledTimes(1);
  await render(false);
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: expect.objectContaining({ visible: false }),
  });
  await render(true);
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", { viewId: expect.any(String), bounds: expected });
  expect(ipc.mock.calls.filter(([name]) => name === "attach_native_editor")).toHaveLength(1);
  expect(onError).not.toHaveBeenCalled();
});

it("coalesces geometry changes, updates theme and font, and forwards keyboard focus", async () => {
  await render();
  rect = new DOMRect(70.3, 30, 220.5, 280);
  dpr = 2;
  resize();
  window.dispatchEvent(new Event("resize"));
  await nextFrame();
  expect(ipc).toHaveBeenCalledTimes(3);
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: { x: 141, y: 60, width: 441, height: 560, visible: true },
  });
  settings.editorFontSize = 18;
  settings.nativeEditorLigatures = true;
  await render();
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), config: expect.objectContaining({ font_size: 18, ligatures: true }),
  });
  host().style.setProperty("--cs-bg-card-solid", "#101010");
  document.documentElement.setAttribute("data-theme", "dark-starry");
  await vi.waitFor(() => expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), config: expect.objectContaining({ dark: true }),
  }));
  await act(async () => host().focus());
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", { viewId: expect.any(String), focus: true });
});

it("clips at parent and viewport edges and releases hidden surfaces", async () => {
  await render();
  parent.style.overflow = "hidden";
  parent.getBoundingClientRect = () => new DOMRect(130, 50, 150, 180);
  Object.defineProperties(parent, { clientWidth: { value: 150 }, clientHeight: { value: 180 } });
  expect(nativeEditorBounds(host())).toEqual({ x: 195, y: 90, width: 225, height: 255, visible: true });
  parent.style.overflow = "visible";
  rect = new DOMRect(-22, -40, 100, 200);
  expect(nativeEditorBounds(host())).toEqual({ x: 0, y: 0, width: 117, height: 240, visible: true });
  parent.hidden = true;
  expect(nativeEditorBounds(host()).visible).toBe(false);
});

it("uses relative physical cutouts for portals, including pointer-transparent tooltips", async () => {
  await render();
  const portal = document.createElement("div");
  portal.className = "ant-tooltip";
  portal.style.pointerEvents = "none";
  portal.getBoundingClientRect = () => new DOMRect(80, 80.5, 140, 60);
  parent.append(portal);
  pointed = host();
  const clipped = { ...expected, occlusions: [{ x: 0, y: 30, width: 179, height: 91 }] };
  await vi.waitFor(() => expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: clipped,
  }));
  portal.remove();
  await vi.waitFor(() => expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: expected,
  }));
});

it("ignores hidden or underlying fixed surfaces and hides for full modal masks and dragging", async () => {
  await render();
  const mask = document.createElement("div");
  mask.className = "fixed";
  mask.getBoundingClientRect = () => new DOMRect(0, 0, 1000, 800);
  parent.append(mask);
  pointed = host();
  expect(nativeEditorBounds(host())).toEqual(expected);
  pointed = mask;
  mask.className = "ant-modal-mask";
  expect(nativeEditorBounds(host()).visible).toBe(false);
  mask.style.opacity = "0";
  expect(nativeEditorBounds(host())).toEqual(expected);
  mask.remove();
  pointed = null;
  window.dispatchEvent(new Event("dragenter"));
  await Promise.resolve();
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: expect.objectContaining({ visible: false }),
  });
  window.dispatchEvent(new Event("drop"));
  await nextFrame();
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", { viewId: expect.any(String), bounds: expected });
});

it("does not measure on unrelated high-frequency terminal output", async () => {
  await render();
  const terminal = document.createElement("div");
  terminal.className = "xterm";
  parent.append(terminal);
  await nextFrame();
  await nextFrame();
  const measure = vi.spyOn(host(), "getBoundingClientRect").mockClear();
  terminal.append(document.createElement("span"));
  terminal.style.color = "red";
  await nextFrame();
  await nextFrame();
  expect(measure).not.toHaveBeenCalled();
});

it("lets either pane request the shared editing surface and removes the switch after a peer closes", async () => {
  const props = { projectPath: "D:/workspace", path: "test.ts", isActive: true, onError };
  const pair = (showPeer: boolean) => act(async () => root.render(createElement(StrictMode, null,
    createElement(NativeEditorHost, { ...props, key: "main", statusTabId: "main" }),
    showPeer && createElement(NativeEditorHost, { ...props, key: "aux" }),
  )));
  await pair(true);
  const buttons = parent.querySelectorAll("button");
  expect(buttons).toHaveLength(2);
  expect(buttons[0].textContent).toBe("fileTabs.nativeShowHere");
  const views = ipc.mock.calls.filter(([name]) => name === "attach_native_editor")
    .map(([, data]) => (data as { viewId: string }).viewId);
  expect(new Set(views).size).toBe(2);
  await act(async () => buttons[0].click());
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", { viewId: views[0], focus: true });
  await pair(false);
  expect(parent.querySelector("button")).toBeNull();
  expect(ipc).toHaveBeenCalledWith("detach_native_editor", { viewId: views[1] });
});
