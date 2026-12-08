import { convertFileSrc } from "@tauri-apps/api/core";

export type ResolvedMarkdownLink = {
  displayUrl: string;
  projectPath?: string;
};

function cleanMarkdownUrl(url: string) {
  return url.trim().replace(/^`+|`+$/g, "");
}

/**
 * Keep heading identifiers compatible with ordinary Markdown links such as
 * `[Jump to install](#installation)`.  The previous `heading-` prefix made
 * the visible links render correctly but left their targets unreachable.
 */
export function createHeadingAnchorId(heading: string) {
  return heading
    .toLowerCase()
    .replace(/[^\p{L}\p{N}\s-]/gu, "")
    .replace(/\s+/g, "-")
    .replace(/-+/g, "-")
    .trim();
}

export function isLikelyMarkdownPath(value: string) {
  const candidate = cleanMarkdownUrl(value);
  if (!candidate || /\s/.test(candidate)) return false;
  if (candidate === "." || candidate === "..") return true;
  if (/^[A-Za-z]:[\\/]/.test(candidate) || candidate.startsWith("\\\\")) return true;
  if (/^\.{1,2}[\\/]/.test(candidate)) return true;
  if (candidate.includes("/") || candidate.includes("\\")) return true;
  return /^[^<>:"|?*]+\.[A-Za-z0-9]{1,12}(?:#.+)?$/.test(candidate);
}

function getDirectoryPath(filePath: string) {
  const normalized = filePath.replace(/[\\/]+$/, "");
  const separator = normalized.includes("\\") ? "\\" : "/";
  const parts = normalized.split(/[\\/]/);
  parts.pop();
  return parts.join(separator);
}

function joinMarkdownPath(baseDir: string, relativePath: string) {
  const separator = baseDir.includes("\\") ? "\\" : "/";
  const segments = [...baseDir.split(/[\\/]/), ...relativePath.split(/[\\/]/)];
  const resolved: string[] = [];
  for (const segment of segments) {
    if (!segment || segment === ".") continue;
    if (segment === "..") {
      resolved.pop();
      continue;
    }
    resolved.push(segment);
  }
  if (/^[A-Za-z]:$/.test(resolved[0] ?? "")) {
    return `${resolved[0]}${separator}${resolved.slice(1).join(separator)}`;
  }
  return (baseDir.startsWith("/") ? "/" : "") + resolved.join(separator);
}

export function resolveMarkdownLink(
  url: string,
  filePath?: string,
  projectPath?: string
): ResolvedMarkdownLink {
  const cleaned = cleanMarkdownUrl(url);
  if (!cleaned) return { displayUrl: cleaned };
  if (
    cleaned.startsWith("http://") ||
    cleaned.startsWith("https://") ||
    cleaned.startsWith("data:") ||
    cleaned.startsWith("blob:") ||
    cleaned.startsWith("#") ||
    cleaned.startsWith("mailto:") ||
    cleaned.startsWith("tel:")
  ) {
    return { displayUrl: cleaned };
  }
  if (!filePath && !projectPath) {
    return { displayUrl: cleaned };
  }
  const [pathPart, hashPart] = cleaned.split("#");
  const baseDir = filePath ? getDirectoryPath(filePath) : projectPath!;
  const normalizedPathPart = pathPart.replace(/^[/\\]+/, "");
  const absolutePath =
    /^[A-Za-z]:[\\/]/.test(pathPart) || pathPart.startsWith("\\\\")
      ? pathPart
      : projectPath && (pathPart.startsWith("/") || pathPart.startsWith("\\"))
        ? joinMarkdownPath(projectPath, normalizedPathPart)
        : projectPath && /^public[\\/]/i.test(pathPart)
          ? joinMarkdownPath(projectPath, normalizedPathPart)
          : joinMarkdownPath(baseDir, pathPart);
  try {
    const displayUrl = `${convertFileSrc(absolutePath)}${hashPart ? `#${hashPart}` : ""}`;
    return { displayUrl, projectPath: absolutePath };
  } catch {
    return {
      displayUrl: `${absolutePath}${hashPart ? `#${hashPart}` : ""}`,
      projectPath: absolutePath,
    };
  }
}

export function isBadgeImage(src: string, alt?: string): boolean {
  const lowerSrc = src.toLowerCase();
  const lowerAlt = (alt || "").toLowerCase();

  // 检查 URL 是否来自常见的徽章服务
  const badgeDomains = [
    "shields.io",
    "img.shields.io",
    "badge.fury.io",
    "badgen.net",
    "flat.badgen.net",
    "badges.frapsoft.com",
    "badges.gitter.im",
    "ci.appveyor.com/api/badge",
    "travis-ci.org",
    "travis-ci.com",
    "circleci.com",
    "codecov.io",
    "coveralls.io",
    "david-dm.org",
    "snyk.io",
    "opencollective.com",
    "ko-fi.com",
    "buymeacoffee.com",
    "patreon.com",
  ];

  if (badgeDomains.some((domain) => lowerSrc.includes(domain))) {
    return true;
  }

  // 检查 URL 路径是否包含 badge 关键词
  if (lowerSrc.includes("/badge/") || lowerSrc.includes("/badges/") || lowerSrc.includes("badge.")) {
    return true;
  }

  // 检查 alt 文本是否包含徽章相关关键词
  const badgeKeywords = ["badge", "status", "version", "build", "coverage", "license", "npm", "downloads"];
  if (badgeKeywords.some((keyword) => lowerAlt.includes(keyword))) {
    return true;
  }

  // 检查是否是常见的徽章文件名
  if (lowerSrc.includes("shield") || lowerSrc.includes("badge")) {
    return true;
  }

  return false;
}
