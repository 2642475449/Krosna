import { expect, it } from "vitest";
import {
  buildHideUnchangedRegionsOption,
  countDiffLineStats,
  findDiffChangeIndexForLine,
  resolveEffectiveSideBySide,
  splitDiffDisplayPath,
} from "./gitDiffStats";

it("counts added and removed lines accurately across pure insert, delete, and replace changes", () => {
  expect(
    countDiffLineStats([
      // Pure insertion: 3 lines added
      { originalStartLineNumber: 10, originalEndLineNumber: 0, modifiedStartLineNumber: 11, modifiedEndLineNumber: 13 },
      // Pure deletion: 2 lines removed
      { originalStartLineNumber: 20, originalEndLineNumber: 21, modifiedStartLineNumber: 23, modifiedEndLineNumber: 0 },
      // Replacement: 4 removed, 1 added
      { originalStartLineNumber: 30, originalEndLineNumber: 33, modifiedStartLineNumber: 31, modifiedEndLineNumber: 31 },
    ]),
  ).toEqual({ addedLines: 4, removedLines: 6 });
});

it("finds the diff change containing a hovered or clicked line on either side", () => {
  const changes = [
    { originalStartLineNumber: 5, originalEndLineNumber: 7, modifiedStartLineNumber: 5, modifiedEndLineNumber: 8 },
    { originalStartLineNumber: 20, originalEndLineNumber: 22, modifiedStartLineNumber: 21, modifiedEndLineNumber: 0 },
  ];

  expect(findDiffChangeIndexForLine(changes, 6, "modified")).toBe(0);
  expect(findDiffChangeIndexForLine(changes, 7, "original")).toBe(0);
  expect(findDiffChangeIndexForLine(changes, 21, "modified")).toBe(1);
  expect(findDiffChangeIndexForLine(changes, 21, "original")).toBe(1);
  expect(findDiffChangeIndexForLine(changes, 15, "modified")).toBe(-1);
});

it("splits normalized file paths into fileName and directory", () => {
  expect(splitDiffDisplayPath("src/components/layout/AppLayout.tsx")).toEqual({
    fileName: "AppLayout.tsx",
    directory: "src/components/layout",
  });
  expect(splitDiffDisplayPath("src\\lib\\monaco.ts")).toEqual({
    fileName: "monaco.ts",
    directory: "src/lib",
  });
  expect(splitDiffDisplayPath("README.md")).toEqual({
    fileName: "README.md",
    directory: "",
  });
});

it("resolves side-by-side mode while keeping added and untracked files inline", () => {
  expect(resolveEffectiveSideBySide("side-by-side", "modified")).toBe(true);
  expect(resolveEffectiveSideBySide("inline", "modified")).toBe(false);
  expect(resolveEffectiveSideBySide("side-by-side", "added")).toBe(false);
  expect(resolveEffectiveSideBySide("side-by-side", "untracked")).toBe(false);
});

it("builds unchanged-region folding options with 4 lines of surrounding context", () => {
  expect(buildHideUnchangedRegionsOption(true)).toEqual({
    enabled: true,
    contextLineCount: 4,
    minimumLineCount: 4,
    revealLineCount: 20,
  });
  expect(buildHideUnchangedRegionsOption(false).enabled).toBe(false);
});
