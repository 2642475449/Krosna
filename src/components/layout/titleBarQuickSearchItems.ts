import type { FileTreeEntryKind, ProjectEntryMatchIndices } from "@/types";

export const MAX_DEFAULT_QUICK_SEARCH_ITEMS = 10;
export const MAX_PERSISTED_RECENT_FILES = 20;
const QUICK_SEARCH_RECENT_STORAGE_PREFIX = "krosna:quick-search-recent:";

export interface QuickSearchItem {
  key: string;
  path: string;
  name: string;
  relativePath: string;
  parentPath: string;
  kind: FileTreeEntryKind;
  matchIndices?: ProjectEntryMatchIndices;
}

export function normalizePath(path: string): string {
  return path.replace(/\\/g, "/").replace(/\/+/g, "/").replace(/\/$/, "");
}

export function pathDedupeKey(path: string): string {
  return normalizePath(path).toLocaleLowerCase();
}

export function buildRelativePath(rootPath: string, targetPath: string): string {
  const normalizedRoot = normalizePath(rootPath);
  const normalizedTarget = normalizePath(targetPath);
  const prefix = `${normalizedRoot}/`;
  if (normalizedTarget === normalizedRoot) {
    return ".";
  }
  const compare = /^[a-z]:\//i.test(prefix) ? pathDedupeKey : (value: string) => value;
  const targetPrefix = normalizedTarget.slice(0, prefix.length);
  if (targetPrefix.endsWith("/") && compare(targetPrefix) === compare(prefix)) {
    return normalizedTarget.slice(prefix.length);
  }
  return targetPath;
}

export function getParentPath(relativePath: string): string {
  const normalized = normalizePath(relativePath);
  const separatorIndex = normalized.lastIndexOf("/");
  return separatorIndex < 0 ? "." : normalized.slice(0, separatorIndex) || ".";
}

function getBaseName(path: string): string {
  const normalized = normalizePath(path);
  const separatorIndex = normalized.lastIndexOf("/");
  return separatorIndex < 0 ? normalized : normalized.slice(separatorIndex + 1) || normalized;
}

function getStorageKey(projectPath: string): string {
  return `${QUICK_SEARCH_RECENT_STORAGE_PREFIX}${pathDedupeKey(projectPath)}`;
}

function dedupePaths(paths: string[], limit: number): string[] {
  const seen = new Set<string>();
  const result: string[] = [];
  for (const rawPath of paths) {
    const trimmed = rawPath.trim();
    if (!trimmed) continue;
    const key = pathDedupeKey(trimmed);
    if (seen.has(key)) continue;
    seen.add(key);
    result.push(trimmed);
    if (result.length >= limit) break;
  }
  return result;
}

export function loadRecentQuickSearchPaths(projectPath: string): string[] {
  if (typeof window === "undefined" || !projectPath) return [];
  try {
    const raw = window.localStorage.getItem(getStorageKey(projectPath));
    if (!raw) return [];
    const parsed: unknown = JSON.parse(raw);
    if (!Array.isArray(parsed)) return [];
    return dedupePaths(
      parsed.filter((item): item is string => typeof item === "string"),
      MAX_PERSISTED_RECENT_FILES
    );
  } catch {
    return [];
  }
}

export function saveRecentQuickSearchPaths(projectPath: string, paths: string[]): void {
  if (typeof window === "undefined" || !projectPath) return;
  try {
    const normalized = dedupePaths(paths, MAX_PERSISTED_RECENT_FILES);
    window.localStorage.setItem(getStorageKey(projectPath), JSON.stringify(normalized));
  } catch {
    // Ignore storage quota / privacy mode errors
  }
}

export function recordRecentQuickSearchPaths(
  projectPath: string,
  newPaths: string[],
  existingPaths?: string[]
): string[] {
  const basePaths = existingPaths ?? loadRecentQuickSearchPaths(projectPath);
  const merged = dedupePaths([...newPaths, ...basePaths], MAX_PERSISTED_RECENT_FILES);
  saveRecentQuickSearchPaths(projectPath, merged);
  return merged;
}

export function buildDefaultQuickSearchItems(
  projectPath: string,
  recentFilePaths: string[],
): QuickSearchItem[] {
  return dedupePaths(recentFilePaths, MAX_DEFAULT_QUICK_SEARCH_ITEMS).map((path) => {
    const relativePath = buildRelativePath(projectPath, path);
    return {
      key: pathDedupeKey(path),
      path,
      name: getBaseName(path),
      relativePath,
      parentPath: getParentPath(relativePath),
      kind: "file",
    };
  });
}

export function parseQuickSearchQuery(input: string): { keyword: string; line?: number } {
  const query = input.trim();
  const suffix = /:(\d+)$/.exec(query);
  if (!suffix) return { keyword: query };
  const keyword = query.slice(0, suffix.index).trimEnd();
  const line = Number(suffix[1]);
  if (!keyword || !Number.isSafeInteger(line) || line < 1) {
    return { keyword: query };
  }
  return { keyword, line };
}
