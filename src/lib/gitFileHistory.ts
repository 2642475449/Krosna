import type { GitFileHistoryCommit, GitGraphCommit } from "@/types";

export type FileHistoryDateFilter = "all" | "7d" | "30d" | "90d" | "1y";

export interface FileHistoryFilterCriteria {
  query: string;
  author: string | null;
  dateRange: FileHistoryDateFilter;
  nowMs?: number;
}

export interface FileHistoryComparePair {
  base: GitFileHistoryCommit;
  target: GitFileHistoryCommit;
}

export const DEFAULT_FILE_HISTORY_COMMIT_WIDTH = 360;
export const MIN_FILE_HISTORY_COMMIT_WIDTH = 240;
export const MIN_FILE_HISTORY_INSPECTOR_WIDTH = 320;

export const MIN_FILE_HISTORY_HEADER_HEIGHT = 56;
export const DEFAULT_FILE_HISTORY_HEADER_AUTO_MAX_HEIGHT = 184;
export const MIN_FILE_HISTORY_INSPECTOR_CONTENT_HEIGHT = 200;

export const FILE_HISTORY_RESIZER_STEP = 16;

export interface FileHistoryCommitPaneWidthInput {
  containerWidth: number;
  commitPaneWidth: number;
}

export interface FileHistoryCommitPaneWidth {
  commitWidth: number;
  maxCommitWidth: number;
}

export interface FileHistoryHeaderHeightInput {
  containerHeight: number;
  headerHeight: number | null;
}

export interface FileHistoryHeaderHeightLayout {
  height: number | null;
  maxHeight: number;
  autoMaxHeight: number;
}

/**
 * 规范化提交列表栏宽度到合法范围。
 */
export function clampFileHistoryCommitWidth(width: number, maxWidth: number): number {
  const safeMax = Math.max(MIN_FILE_HISTORY_COMMIT_WIDTH, Math.round(maxWidth));
  if (!Number.isFinite(width)) return Math.min(DEFAULT_FILE_HISTORY_COMMIT_WIDTH, safeMax);
  return Math.round(Math.min(safeMax, Math.max(MIN_FILE_HISTORY_COMMIT_WIDTH, width)));
}

/**
 * 根据当前容器总宽度计算提交列表栏的有效宽度及上限，
 * 确保右侧差异预览栏始终保留足够阅读空间。
 */
export function resolveFileHistoryCommitPaneWidth({
  containerWidth,
  commitPaneWidth,
}: FileHistoryCommitPaneWidthInput): FileHistoryCommitPaneWidth {
  const safeContainerWidth =
    Number.isFinite(containerWidth) && containerWidth > 0 ? Math.round(containerWidth) : 1200;

  const maxCommitWidth = Math.max(
    MIN_FILE_HISTORY_COMMIT_WIDTH,
    safeContainerWidth - MIN_FILE_HISTORY_INSPECTOR_WIDTH,
  );
  const commitWidth = clampFileHistoryCommitWidth(commitPaneWidth, maxCommitWidth);

  return {
    commitWidth,
    maxCommitWidth,
  };
}

/**
 * 规范化提交详情区高度到合法范围。
 */
export function clampFileHistoryHeaderHeight(height: number, maxHeight: number): number {
  const safeMax = Math.max(MIN_FILE_HISTORY_HEADER_HEIGHT, Math.round(maxHeight));
  if (!Number.isFinite(height)) {
    return Math.min(DEFAULT_FILE_HISTORY_HEADER_AUTO_MAX_HEIGHT, safeMax);
  }
  return Math.round(Math.min(safeMax, Math.max(MIN_FILE_HISTORY_HEADER_HEIGHT, height)));
}

/**
 * 根据右侧检视区总高度计算提交详情区的自适应最大高度与拖动高度上限，
 * 确保下方操作栏与差异预览区始终保留最小可用空间。
 */
export function resolveFileHistoryHeaderHeight({
  containerHeight,
  headerHeight,
}: FileHistoryHeaderHeightInput): FileHistoryHeaderHeightLayout {
  const safeContainerHeight =
    Number.isFinite(containerHeight) && containerHeight > 0 ? Math.round(containerHeight) : 640;
  const maxHeight = Math.max(
    MIN_FILE_HISTORY_HEADER_HEIGHT,
    safeContainerHeight - MIN_FILE_HISTORY_INSPECTOR_CONTENT_HEIGHT,
  );
  const autoMaxHeight = Math.min(DEFAULT_FILE_HISTORY_HEADER_AUTO_MAX_HEIGHT, maxHeight);
  const height =
    headerHeight === null ? null : clampFileHistoryHeaderHeight(headerHeight, maxHeight);

  return {
    height,
    maxHeight,
    autoMaxHeight,
  };
}

const DAY_MS = 24 * 60 * 60 * 1000;

const DATE_RANGE_DAYS: Record<Exclude<FileHistoryDateFilter, "all">, number> = {
  "7d": 7,
  "30d": 30,
  "90d": 90,
  "1y": 365,
};

/**
 * File history hides commits that did not touch the selected file. Reconnect
 * each visible commit to the next visible one so the graph keeps one lane
 * instead of treating gaps in repository history as new branches.
 */
export function linearizeFileHistoryCommits(
  commits: GitGraphCommit[],
): GitGraphCommit[] {
  return commits.map((commit, index) => ({
    ...commit,
    parentOids: commits[index + 1] ? [commits[index + 1].oid] : [],
  }));
}

/**
 * 按搜索词（提交说明 / 完整或短哈希）、作者与时间范围筛选文件历史提交。
 */
export function filterFileHistoryCommits(
  commits: GitFileHistoryCommit[],
  criteria: FileHistoryFilterCriteria,
): GitFileHistoryCommit[] {
  const normalizedQuery = criteria.query.trim().toLowerCase();
  const normalizedAuthor = criteria.author?.trim() || null;
  const nowMs = criteria.nowMs ?? Date.now();
  const minTimestampMs =
    criteria.dateRange === "all"
      ? null
      : nowMs - DATE_RANGE_DAYS[criteria.dateRange] * DAY_MS;

  return commits.filter((commit) => {
    if (normalizedAuthor && commit.authorName !== normalizedAuthor) {
      return false;
    }
    if (minTimestampMs !== null && commit.timestampMs < minTimestampMs) {
      return false;
    }
    if (normalizedQuery) {
      const haystacks = [
        commit.summary.toLowerCase(),
        commit.oid.toLowerCase(),
        commit.shortOid.toLowerCase(),
        commit.authorName.toLowerCase(),
      ];
      if (!haystacks.some((item) => item.includes(normalizedQuery))) {
        return false;
      }
    }
    return true;
  });
}

/**
 * 从提交列表中提取去重并排序后的作者列表。
 */
export function extractFileHistoryAuthors(commits: GitFileHistoryCommit[]): string[] {
  const seen = new Set<string>();
  for (const commit of commits) {
    const name = commit.authorName.trim();
    if (name) {
      seen.add(name);
    }
  }
  return Array.from(seen).sort((a, b) => a.localeCompare(b));
}

/**
 * 按时间先后确定双提交对比顺序（旧提交 → 新提交）；若时间戳相同，按列表位置（下方为更旧）排序。
 */
export function orderCommitsForComparison(
  first: GitFileHistoryCommit,
  second: GitFileHistoryCommit,
  commits: GitFileHistoryCommit[],
): FileHistoryComparePair {
  if (first.timestampMs !== second.timestampMs) {
    return first.timestampMs < second.timestampMs
      ? { base: first, target: second }
      : { base: second, target: first };
  }
  const firstIndex = commits.findIndex((item) => item.oid === first.oid);
  const secondIndex = commits.findIndex((item) => item.oid === second.oid);
  return firstIndex > secondIndex
    ? { base: first, target: second }
    : { base: second, target: first };
}

/**
 * 提取作者头像首字母（英文取前 1-2 位字母，中文取首个字符）。
 */
export function getAuthorAvatarText(authorName: string): string {
  const trimmed = authorName.trim();
  if (!trimmed) return "?";
  if (/[\u4e00-\u9fa5]/.test(trimmed[0])) {
    return trimmed[0];
  }
  const parts = trimmed.split(/\s+/).filter(Boolean);
  if (parts.length >= 2) {
    return `${parts[0][0]}${parts[1][0]}`.toUpperCase();
  }
  return trimmed.slice(0, 2).toUpperCase();
}

/**
 * 将相对路径或绝对路径规范化为仓库内 POSIX 相对路径。
 */
export function normalizeRepoRelativePath(
  projectPath: string,
  filePath: string,
): string {
  const normalizedProject = projectPath.replace(/\\/g, "/").replace(/\/+$/, "");
  const normalizedFile = filePath.replace(/\\/g, "/");
  if (
    normalizedProject
    && normalizedFile.toLowerCase().startsWith(`${normalizedProject.toLowerCase()}/`)
  ) {
    return normalizedFile.slice(normalizedProject.length + 1);
  }
  return normalizedFile.replace(/^\/+/, "");
}

/**
 * 格式化提交时间为紧凑的等宽字符串（当年省略年份，跨年含年份）。
 */
export function formatCompactCommitDate(
  timestampMs: number,
  nowMs: number = Date.now(),
): string {
  const date = new Date(timestampMs);
  const now = new Date(nowMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  const monthDayTime = `${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
  if (date.getFullYear() === now.getFullYear()) {
    return monthDayTime;
  }
  return `${date.getFullYear()}-${monthDayTime}`;
}
