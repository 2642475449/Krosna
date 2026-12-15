import { afterEach, expect, it, vi } from "vitest";
import i18n from "@/i18n";
import { gitDiffContent, gitGraphFileDiff, gitGraphCommitFiles, gitGraphCommitStats } from "./index";

const mocks = vi.hoisted(() => ({ invoke: vi.fn() }));
vi.mock("@tauri-apps/api/core", () => ({ invoke: mocks.invoke }));
afterEach(() => { vi.clearAllMocks(); });

it.each([
  ["working tree", () => gitDiffContent("repo", "large.txt", false)],
  ["history", () => gitGraphFileDiff("repo", "commit", "large.txt")],
] as const)("localizes %s preview budget errors at the IPC boundary", async (_kind, preview) => {
  mocks.invoke.mockRejectedValueOnce("FILE_PREVIEW_TOO_LARGE:git:8");
  await expect(preview()).rejects.toBe(i18n.t("filePreview.tooLargeGitDiff", { limit: 8 }));
  mocks.invoke.mockRejectedValueOnce("repository unavailable");
  await expect(preview()).rejects.toBe("repository unavailable");
});

it("shares pending and resolved lists per repository, independently of statistics", async () => {
  mocks.invoke.mockResolvedValue({ files: [], body: "" });
  const first = gitGraphCommitFiles("a", "oid");
  expect(gitGraphCommitFiles("a", "oid")).toBe(first);
  await first;
  expect(gitGraphCommitFiles("a", "oid")).toBe(first);
  await gitGraphCommitFiles("b", "oid");
  expect(mocks.invoke).toHaveBeenCalledTimes(2);
  expect(mocks.invoke).toHaveBeenLastCalledWith("git_graph_commit_files", { projectPath: "b", oid: "oid" });
  mocks.invoke.mockRejectedValueOnce("busy").mockResolvedValueOnce([40, 3]);
  await expect(gitGraphCommitStats("a", "oid")).rejects.toBe("busy");
  await expect(gitGraphCommitStats("a", "oid")).resolves.toEqual([40, 3]);
  await expect(gitGraphCommitStats("a", "oid")).resolves.toEqual([40, 3]);
  expect(mocks.invoke).toHaveBeenCalledTimes(4);
});
