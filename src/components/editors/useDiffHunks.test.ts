// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import type { GitDiffDocumentState } from "@/store/types";
import { copyHunkText, useDiffHunks } from "./useDiffHunks";

const mocks = vi.hoisted(() => ({
  invoke: vi.fn(), read: vi.fn(), notify: vi.fn(),
  message: { success: vi.fn(), error: vi.fn(), warning: vi.fn() },
}));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
vi.mock("antd", () => ({ App: { useApp: () => ({ message: mocks.message }) }, Dropdown: () => null }));
vi.mock("@/lib/api", () => ({ gitDiffContent: mocks.read }));
vi.mock("@/lib/gitStatusEvents", () => ({ requestGitStatusRefresh: mocks.notify }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/store", () => ({ useAppStore: {
  getState: () => state,
  setState: (update: (s: typeof state) => Partial<typeof state>) => Object.assign(state, update(state)),
} }));

const snapshot = {
  path: "src/a.txt", name: "a.txt", tabId: "diff", staged: false, changeKind: "modified",
  hunkActionsAvailable: true, isBinary: false, originalLabel: "index", modifiedLabel: "working tree",
  originalContent: "a\nb\nc\n", modifiedContent: "a\nB\nc\n",
};
const state = {
  currentProject: { path: "C:/repo" },
  tabsById: {} as Record<string, { kind: string; dirty: boolean; resourceId: string }>,
  gitDiffDocuments: {} as Record<string, GitDiffDocumentState>,
};
let root: Root;
let tools: ReturnType<typeof useDiffHunks>["props"];
function Harness() {
  tools = useDiffHunks(state.gitDiffDocuments.diff, state.currentProject.path, true).props;
  return null;
}
function render() { act(() => root.render(createElement(Harness))); }
beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  vi.clearAllMocks();
  root = createRoot(document.createElement("div"));
  state.gitDiffDocuments = { diff: { ...snapshot } };
  state.tabsById = {};
  mocks.read.mockResolvedValue({ modifiedContent: snapshot.originalContent });
  render();
});
afterEach(() => {
  act(() => root.unmount());
  vi.unstubAllGlobals();
});
it("keeps the pre-revert snapshot for undo after refreshing, and ignores rapid repeat clicks", async () => {
  await act(async () => {
    tools.onHunk("revert", [1, 1, 1, 1], 0, 0);
    tools.onHunk("revert", [1, 1, 1, 1], 0, 0);
  });
  expect(mocks.invoke).toHaveBeenCalledOnce();
  expect(state.gitDiffDocuments.diff.modifiedContent).toBe(snapshot.originalContent);
  expect(mocks.notify).toHaveBeenCalledWith("C:/repo");
  render();
  await act(async () => { tools.onUndo?.(); });
  expect(mocks.invoke).toHaveBeenLastCalledWith("git_apply_diff_range", {
    projectPath: "C:/repo", filePath: snapshot.path, action: "undo", range: [1, 1, 1, 1],
    original: snapshot.originalContent, modified: snapshot.modifiedContent,
  });
  expect(tools.onUndo).toBeUndefined();
});
it("blocks dirty files, historical and stale snapshots, and staged reverts", () => {
  state.tabsById.a = { kind: "file", dirty: true, resourceId: "C:\\Repo\\src\\a.txt" };
  tools.onHunk("revert", [1, 1, 1, 1], 0, 0);
  expect(mocks.message.warning).toHaveBeenCalled();
  state.tabsById.a.dirty = false;
  state.gitDiffDocuments.diff = { ...snapshot, revision: "abc" };
  tools.onHunk("stage", [1, 1, 1, 1], 0, 0);
  render();
  expect(tools.hunkStaged).toBeUndefined();
  tools.onHunk("stage", [1, 1, 1, 1], 0, 0);
  state.gitDiffDocuments.diff = { ...snapshot, staged: true };
  render();
  tools.onHunk("revert", [1, 1, 1, 1], 0, 0);
  expect(mocks.invoke).not.toHaveBeenCalled();
});
it("refreshes both live views on stage without overwriting history", async () => {
  state.gitDiffDocuments.index = { ...snapshot, staged: true, tabId: "index" };
  state.gitDiffDocuments.history = { ...snapshot, revision: "abc", tabId: "history" };
  await act(async () => { tools.onHunk("stage", [1, 1, 1, 1], 0, 0); });
  expect(mocks.read).toHaveBeenCalledTimes(2);
  expect(state.gitDiffDocuments.history.modifiedContent).toBe(snapshot.modifiedContent);
});
it("copies a single context-free change, including insertions and missing final newline", () => {
  expect(copyHunkText(snapshot, [1, 1, 1, 1])).toBe("@@ -2,1 +2,1 @@\n-b\n+B\n");
  expect(copyHunkText({ ...snapshot, modifiedContent: "A" }, [0, 0, 0, 1]))
    .toBe("@@ -0,0 +1,1 @@\n+A\n\\ No newline at end of file\n");
});
