import type { DiffLineRange } from "@/lib/gitDiffNavigation";
import { shouldRenderGitDiffSideBySide } from "@/lib/gitDiffLayout";
import type { GitDiffViewMode } from "@/store/slices/gitDiffView";

export interface DiffLineStats {
  addedLines: number;
  removedLines: number;
}

export const DEFAULT_DIFF_UNCHANGED_CONTEXT_LINES = 4;
export const DEFAULT_DIFF_UNCHANGED_MINIMUM_LINES = 4;
export const DEFAULT_DIFF_UNCHANGED_REVEAL_LINES = 20;

export function countDiffLineStats(changes: readonly DiffLineRange[]): DiffLineStats {
  let addedLines = 0;
  let removedLines = 0;

  for (const change of changes) {
    if (change.originalEndLineNumber > 0) {
      removedLines += Math.max(
        0,
        change.originalEndLineNumber - change.originalStartLineNumber + 1,
      );
    }
    if (change.modifiedEndLineNumber > 0) {
      addedLines += Math.max(
        0,
        change.modifiedEndLineNumber - change.modifiedStartLineNumber + 1,
      );
    }
  }

  return { addedLines, removedLines };
}

export function findDiffChangeIndexForLine(
  changes: readonly DiffLineRange[],
  lineNumber: number,
  side: "original" | "modified",
): number {
  if (lineNumber <= 0 || changes.length === 0) return -1;

  for (let index = 0; index < changes.length; index += 1) {
    const change = changes[index];
    const start = side === "original" ? change.originalStartLineNumber : change.modifiedStartLineNumber;
    const end = side === "original" ? change.originalEndLineNumber : change.modifiedEndLineNumber;

    if (end > 0) {
      if (lineNumber >= start && lineNumber <= end) return index;
    } else if (start > 0 && lineNumber === start) {
      return index;
    }
  }

  return -1;
}

export function splitDiffDisplayPath(filePath: string): { fileName: string; directory: string } {
  const normalized = filePath.replace(/\\/g, "/").replace(/\/+$/, "");
  const lastSlash = normalized.lastIndexOf("/");
  if (lastSlash < 0) {
    return { fileName: normalized, directory: "" };
  }
  return {
    fileName: normalized.slice(lastSlash + 1),
    directory: normalized.slice(0, lastSlash),
  };
}

export function resolveEffectiveSideBySide(
  viewMode: GitDiffViewMode,
  changeKind: string | null | undefined,
): boolean {
  if (!shouldRenderGitDiffSideBySide(changeKind)) {
    return false;
  }
  return viewMode === "side-by-side";
}

export function buildHideUnchangedRegionsOption(enabled: boolean) {
  return {
    enabled,
    contextLineCount: DEFAULT_DIFF_UNCHANGED_CONTEXT_LINES,
    minimumLineCount: DEFAULT_DIFF_UNCHANGED_MINIMUM_LINES,
    revealLineCount: DEFAULT_DIFF_UNCHANGED_REVEAL_LINES,
  };
}
