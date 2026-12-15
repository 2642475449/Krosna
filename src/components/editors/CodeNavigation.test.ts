// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import CodeNavigation from "./CodeNavigation";
import { SYMBOL_REQUEST, navigationPath, symbolAt } from "./symbolNavigation";
import { consumePendingFileNavigation } from "@/lib/fileNavigation";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("antd", () => ({ Modal: ({ children }: { children: React.ReactNode }) => children, Spin: () => null }));
vi.mock("@/lib/fileDocument", () => ({ fileDocumentKey: (root: string, path: string) => root + path }));
vi.mock("@/store", () => ({ useAppStore: { getState: () => state } }));

const path = "D:\\repo\\Main.java";
const pane = { activeTabId: "tab", id: "pane" };
const state = {
  currentProject: { path: "D:\\repo" }, panesById: { pane }, activePaneId: "pane",
  tabsById: { tab: { kind: "file", resourceId: path } }, openFileTab: vi.fn(),
};
const hit = { path: "src/A.java", line: 12, column: 8, preview: "call();" };
const query = { line: 2, column: 3, symbol: "call", references: false };
const send = () => window.dispatchEvent(new CustomEvent(SYMBOL_REQUEST, { detail: { path, query } }));
const host = document.createElement("div");
let root: ReturnType<typeof createRoot>;
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  pane.activeTabId = "tab";
  document.body.append(host);
  root = createRoot(host);
  act(() => root.render(createElement(CodeNavigation)));
});
afterEach(() => {
  act(() => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  vi.clearAllMocks();
});

it("keeps UTF-16 offsets, relative paths and rejects traversal", () => {
  expect(symbolAt("😀 名称();", 4)).toEqual({ symbol: "名称", column: 4 });
  expect(navigationPath("/repo", "a.java", "src/A.java")).toBe("src/A.java");
  expect(navigationPath("/repo", "a.java", "../A.java")).toBeNull();
});

it("routes native requests directly to the sole definition and reveals the exact range", async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ mode: "definition", matches: [hit] });
  await act(async () => {
    window.dispatchEvent(new CustomEvent("krosna:native-document", { detail: {
      kind: "navigate", path, projectPath: "D:\\repo", message: JSON.stringify(query),
    } }));
  });
  expect(invoke).toHaveBeenCalledWith("code_navigation", expect.objectContaining({ path: "Main.java" }));
  expect(state.openFileTab).toHaveBeenCalledWith("D:\\repo\\src\\A.java", { preview: false });
  expect(consumePendingFileNavigation("D:/repo/src/A.java")).toMatchObject({ lineNumber: 12, startColumn: 8, endColumn: 12 });
});

it("selects a reference using the keyboard", async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ mode: "references", matches: [hit, { ...hit, path: "B.java" }] });
  await act(async () => { send(); });
  const list = host.querySelector('[role="listbox"]')!;
  for (const key of ["ArrowDown", "Enter"]) {
    act(() => { list.dispatchEvent(new KeyboardEvent("keydown", { key, bubbles: true })); });
  }
  expect(state.openFileTab).toHaveBeenCalledWith("D:\\repo\\B.java", { preview: false });
});

it("drops replies after leaving the source tab", async () => {
  vi.mocked(invoke).mockResolvedValueOnce({ mode: "definition", matches: [hit] });
  await act(async () => { send(); pane.activeTabId = "other"; });
  expect(state.openFileTab).not.toHaveBeenCalled();
  expect(host.textContent).toBe("");
});
