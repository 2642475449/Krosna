// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot, type Root } from "react-dom/client";
import { beforeEach, afterEach, expect, it, vi } from "vitest";
import type { GitGraphCommit, GitGraphCommitDetail } from "@/types";
import GitLogTabView from "./GitLogTabView";

const api = vi.hoisted(() => ({
  gitGraphCommit: vi.fn(), gitGraphCommitFiles: vi.fn(), gitGraphCommitStats: vi.fn(), gitGraphHistory: vi.fn(), gitGraphFileDiff: vi.fn(),
}));
const openGitDiffTab = vi.hoisted(() => vi.fn());
vi.mock("@/lib/api", () => api);
vi.mock("@ant-design/icons", () => ({
  CopyOutlined: () => null, DiffOutlined: () => null, LoadingOutlined: () => null,
  ReloadOutlined: () => null, SearchOutlined: () => null,
}));
vi.mock("@/store", () => ({ useAppStore: (selector: (s: unknown) => unknown) => selector({ openGitDiffTab }) }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key, i18n: { language: "en" } }) }));
vi.mock("antd", () => ({ message: { error: vi.fn(), success: vi.fn() } }));
vi.mock("@/lib/fileIcon", () => ({ getFileIconByName: () => ({ icon: null }) }));
vi.mock("./layout/sidebar/GitGraphCommitMarkdown", () => ({ GitGraphCommitMarkdown: ({ source }: { source: string }) => source }));

function commit(oid: string): GitGraphCommit {
  return { oid, shortOid: oid, summary: "subject " + oid, authorName: "Alice", authorEmail: "a@b.com",
    timestampMs: 1234, parentOids: oid === "target" ? ["parent"] : [], refs: [] };
}

function detail(oid: string): GitGraphCommitDetail {
  return { oid, body: "body " + oid, changedFiles: 2, insertions: 19, deletions: 3, files: [
    { path: "other", oldPath: null, status: "added" },
    { path: "src/Foo.java", oldPath: "Foo.java", status: "renamed" },
  ] };
}

let root: Root;
let el: HTMLDivElement;
async function render(commitHash: string) {
  await act(async () => root.render(createElement(GitLogTabView, { projectPath: "repo", commitHash, path: "src/Foo.java" })));
}
async function click(selector: string) {
  await act(async () => el.querySelector<HTMLElement>(selector)!.click());
}

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  el = document.createElement("div");
  document.body.append(el);
  root = createRoot(el);
  vi.clearAllMocks();
  api.gitGraphCommit.mockImplementation(async (_, oid) => commit(oid));
  api.gitGraphCommitStats.mockResolvedValue([19, 3]);
  api.gitGraphCommitFiles.mockImplementation(async (_, oid) => detail(oid));
  api.gitGraphHistory.mockResolvedValue([commit("head"), commit("target"), commit("parent")]);
});

afterEach(async () => {
  await act(async () => root.unmount());
  el.remove();
  vi.unstubAllGlobals();
});

it("selects the requested commit, surfaces the source file first and opens a rename diff", async () => {
  api.gitGraphFileDiff.mockResolvedValue({ filePath: "src/Foo.java", originalContent: "a", modifiedContent: "b" });
  await render("target");
  expect(el.querySelector('[aria-selected="true"]')?.textContent).toContain("subject target");
  expect(el.querySelector(".gl-file")?.textContent).toContain("Foo.java");
  await click(".gl-file");
  expect(api.gitGraphFileDiff).toHaveBeenCalledWith("repo", "target", "src/Foo.java", "Foo.java");
  expect(openGitDiffTab).toHaveBeenCalledWith(expect.objectContaining({
    revision: "target", hunkActionsAvailable: false, oldPath: "Foo.java", originalContent: "a",
  }), { preview: true });
  await click(".gl-parents button");
  expect(el.querySelector("aside")?.textContent).toContain("body parent");
});

it("loads older history directly from an off-page target and ignores a stale inspector response", async () => {
  let finish!: (value: GitGraphCommitDetail) => void;
  api.gitGraphHistory.mockResolvedValueOnce([commit("head")]).mockResolvedValueOnce([commit("parent")]);
  api.gitGraphCommitFiles.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
  await render("target");
  expect(api.gitGraphHistory).toHaveBeenLastCalledWith("repo", 150, "target");
  await click('[aria-selected="false"]');
  await act(async () => finish(detail("target")));
  expect(el.querySelector("aside")?.textContent).toContain("body parent");
  expect(el.querySelector("aside")?.textContent).not.toContain("body target");
});

it("recovers from failed metadata lookup and updates a reused tab", async () => {
  api.gitGraphCommit.mockRejectedValueOnce(new Error("unknown revision"));
  await render("target");
  expect(el.querySelector('[role="alert"]')?.textContent).toContain("unknown revision");
  await click('[role="alert"] button');
  expect(el.querySelector("aside")?.textContent).toContain("body target");
  await render("head");
  expect(el.querySelector("aside")?.textContent).toContain("body head");
});


it("keeps large imports usable while statistics are pending and renders only the visible files", async () => {
  vi.useFakeTimers();
  try {
    const files = Array.from({ length: 12_000 }, (_, i) => ({ path: "p/File" + i + ".java", status: "added" }));
    files.push({ path: "src/Foo.java", status: "added" });
    api.gitGraphCommitFiles.mockResolvedValueOnce({ body: "Initial import", files });
    let finish!: (stats: number[]) => void;
    api.gitGraphCommitStats.mockReturnValueOnce(new Promise(resolve => { finish = resolve; }));
    api.gitGraphFileDiff.mockResolvedValue({ filePath: "src/Foo.java", originalContent: "", modifiedContent: "a" });
    await render("target");
    expect(el.querySelector(".gl-file")?.textContent).toContain("Foo.java");
    expect(el.querySelectorAll(".gl-file").length).toBeLessThan(60);
    await act(async () => { vi.advanceTimersByTime(110); });
    expect(api.gitGraphCommitStats).toHaveBeenCalledWith("repo", "target");
    await click(".gl-file");
    expect(openGitDiffTab).toHaveBeenCalled();
    const list = el.querySelector<HTMLElement>(".gl-file-list")!;
    vi.spyOn(list, "getBoundingClientRect").mockReturnValue(new DOMRect(0, -11990 * 28, 400, 12001 * 28));
    act(() => { el.querySelector("aside")!.dispatchEvent(new Event("scroll")); });
    expect(el.querySelector("aside")?.textContent).toContain("File11999.java");
    await act(async () => finish([412345, 0]));
    expect(el.querySelector(".gl-stats")?.textContent).toContain("+412345");
  } finally {
    vi.useRealTimers();
  }
});
