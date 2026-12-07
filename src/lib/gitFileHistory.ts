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
