import { describe, expect, it } from "vitest";
import type { GitFileHistoryCommit, GitGraphCommit } from "@/types";
import {
  extractFileHistoryAuthors,
  filterFileHistoryCommits,
  formatCompactCommitDate,
  getAuthorAvatarText,
  linearizeFileHistoryCommits,
  normalizeRepoRelativePath,
  orderCommitsForComparison,
} from "./gitFileHistory";

function createGraphCommit(oid: string, parentOids: string[]): GitGraphCommit {
  return {
    oid,
    shortOid: oid.slice(0, 7),
    summary: oid,
    authorName: "Test",
    authorEmail: "test@example.com",
    timestampMs: 1,
    parentOids,
    refs: [],
  };
}

function createFileCommit(
  oid: string,
  overrides: Partial<GitFileHistoryCommit> = {},
): GitFileHistoryCommit {
  return {
    oid,
    shortOid: oid.slice(0, 7),
    summary: `commit ${oid}`,
    authorName: "Alice",
    authorEmail: "alice@example.com",
    timestampMs: 1_700_000_000_000,
    parentOids: [],
    refs: [],
    filePath: "src/app.ts",
    oldFilePath: null,
    changeStatus: "modified",
    ...overrides,
  };
}

describe("linearizeFileHistoryCommits", () => {
  it("connects consecutive visible commits into a single lane", () => {
    const visible = [
      createGraphCommit("c3", ["unrelated-parent"]),
      createGraphCommit("c2", ["another-unrelated-parent"]),
      createGraphCommit("c1", []),
    ];

    const result = linearizeFileHistoryCommits(visible);

    expect(result.map((commit) => commit.parentOids)).toEqual([["c2"], ["c1"], []]);
  });
});

describe("filterFileHistoryCommits", () => {
  it("filters by query, author, and date range", () => {
    const nowMs = Date.UTC(2026, 5, 10, 12, 0, 0);
    const commits = [
      createFileCommit("aaaa1111", {
        summary: "feat(cgt): add review workflow",
        authorName: "xh",
        timestampMs: nowMs - 2 * 24 * 60 * 60 * 1000,
      }),
      createFileCommit("bbbb2222", {
        summary: "fix(ui): polish spacing",
        authorName: "Bob",
        timestampMs: nowMs - 40 * 24 * 60 * 60 * 1000,
      }),
    ];

    expect(
      filterFileHistoryCommits(commits, {
        query: "aaaa11",
        author: null,
        dateRange: "all",
        nowMs,
      }).map((item) => item.oid),
    ).toEqual(["aaaa1111"]);

    expect(
      filterFileHistoryCommits(commits, {
        query: "",
        author: "Bob",
        dateRange: "all",
        nowMs,
      }).map((item) => item.oid),
    ).toEqual(["bbbb2222"]);

    expect(
      filterFileHistoryCommits(commits, {
        query: "",
        author: null,
        dateRange: "30d",
        nowMs,
      }).map((item) => item.oid),
    ).toEqual(["aaaa1111"]);
  });
});

describe("orderCommitsForComparison", () => {
  it("always orders older commit as base and newer commit as target", () => {
    const newer = createFileCommit("new1111", { timestampMs: 2000 });
    const older = createFileCommit("old1111", { timestampMs: 1000 });

    expect(orderCommitsForComparison(newer, older, [newer, older])).toEqual({
      base: older,
      target: newer,
    });
    expect(orderCommitsForComparison(older, newer, [newer, older])).toEqual({
      base: older,
      target: newer,
    });
  });

  it("falls back to list position when timestamps are identical", () => {
    const newerInList = createFileCommit("top1111", { timestampMs: 1000 });
    const olderInList = createFileCommit("bot1111", { timestampMs: 1000 });

    expect(
      orderCommitsForComparison(newerInList, olderInList, [newerInList, olderInList]),
    ).toEqual({
      base: olderInList,
      target: newerInList,
    });
  });
});

describe("file history formatting helpers", () => {
  it("extracts sorted unique authors", () => {
    const authors = extractFileHistoryAuthors([
      createFileCommit("1", { authorName: "Zed" }),
      createFileCommit("2", { authorName: "Alice" }),
      createFileCommit("3", { authorName: "Zed" }),
    ]);
    expect(authors).toEqual(["Alice", "Zed"]);
  });

  it("computes avatar initials and normalizes relative paths", () => {
    expect(getAuthorAvatarText("xh")).toBe("XH");
    expect(getAuthorAvatarText("Jane Doe")).toBe("JD");
    expect(getAuthorAvatarText("张三")).toBe("张");
    expect(
      normalizeRepoRelativePath("E:\\7.project\\test\\Termflow", "E:\\7.project\\test\\Termflow\\tools\\cgt\\README.md"),
    ).toBe("tools/cgt/README.md");
  });

  it("formats commit timestamps compactly", () => {
    const sameYearNow = new Date(2026, 10, 1, 12, 0, 0).getTime();
    const sameYearCommit = new Date(2026, 9, 30, 17, 25, 0).getTime();
    const prevYearCommit = new Date(2025, 9, 30, 17, 25, 0).getTime();

    expect(formatCompactCommitDate(sameYearCommit, sameYearNow)).toBe("10-30 17:25");
    expect(formatCompactCommitDate(prevYearCommit, sameYearNow)).toBe("2025-10-30 17:25");
  });
});
