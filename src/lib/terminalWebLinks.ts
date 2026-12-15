import type { IBufferRange, ILinkHandler } from "@xterm/xterm";

// 保留 URL 内的成对括号及 IPv6 方括号，排除外层括号和句末标点。
// 不带 g：WebLinksAddon 会自行添加全局标志。
export const TERMINAL_WEB_URL_PATTERN = /https?:\/\/(?:[^\s"'`<>\\|{}()\[\]，。；：！？、]|\([^\s"'`<>\\|{}()，。；：！？、]*\)|\[[0-9a-f:.]+\])+(?<![.,!?:;])/i;
const FILE_URL_LINE_FRAGMENT_PATTERN = /#L(\d+)(?:C(\d+))?(?:-L?\d+(?:C\d+)?)?$/i;

export interface ParsedTerminalFileUrl {
  filePath: string;
  line?: number;
  column?: number;
}

export interface TerminalFileLinkHandlers {
  activate: (
    path: string,
    event: MouseEvent,
    location?: { line?: number; column?: number },
    range?: IBufferRange,
  ) => unknown;
  hover?: (path: string, event: MouseEvent, range?: IBufferRange) => unknown;
  fallbackActivate?: (uri: string, event: MouseEvent, range?: IBufferRange) => unknown;
}

/** file URL 与网页 URL 分流，保留解码后的 Windows、UNC 或 POSIX 路径。 */
export function parseTerminalFileUrl(uri: string): string | null {
  if (!/^file:\/\//i.test(uri) || /[\u0000-\u001f\u007f]/.test(uri) || uri !== uri.trim()) return null;
  try {
    const url = new URL(uri);
    // 查询和片段不属于文件路径；文件名内的 ?/# 必须使用百分号编码。
    if (url.protocol !== "file:" || url.username || url.password || url.port || uri.includes("?") || uri.includes("#")) return null;
    const pathname = decodeURIComponent(url.pathname);
    // U+FFFD 可能来自丢失的路径字节，不能把疑似残缺的 OSC 8 目标当作真实文件打开。
    // 解码后检查也覆盖百分号编码和 URL 构造器替换的孤立代理项。
    if (/[\u0000-\u001f\u007f\ufffd]/.test(pathname) || uri.includes("\ufffd")) return null;
    if (url.hostname) return `//${url.hostname}${pathname}`;
    return /^\/[a-zA-Z]:\//.test(pathname) ? pathname.slice(1) : pathname;
  } catch {
    return null;
  }
}

/** 解析 file:// URL 及常见的 #L123 / #L123-L145 / #L123C5 行列定位锚点。 */
export function parseTerminalFileUrlTarget(uri: string): ParsedTerminalFileUrl | null {
  const fragment = uri.match(FILE_URL_LINE_FRAGMENT_PATTERN);
  const baseUri = fragment ? uri.slice(0, fragment.index) : uri;
  const filePath = parseTerminalFileUrl(baseUri);
  if (filePath === null) return null;
  if (!fragment) return { filePath };
  const line = Number.parseInt(fragment[1], 10);
  const column = fragment[2] ? Number.parseInt(fragment[2], 10) : undefined;
  if (!Number.isFinite(line) || line <= 0) return null;
  if (column !== undefined && (!Number.isFinite(column) || column <= 0)) return null;
  return column !== undefined ? { filePath, line, column } : { filePath, line };
}

function canFallbackOscFileUri(uri: string): boolean {
  const trimmed = uri.trim();
  if (!trimmed) return false;
  if (/^file:\/\//i.test(trimmed)) return true;
  // 仅对无协议前缀的相对路径或盘符路径放行回退，严禁放行 javascript:/ftp:/vscode: 等其他协议。
  return !/^[a-zA-Z][a-zA-Z\d+.-]*:/.test(trimmed) || /^[a-zA-Z]:[\\/]/.test(trimmed);
}

export function createTerminalWebLinkHandler(
  onActivate: (uri: string) => void,
  onHover: (uri: string, event: MouseEvent) => void,
  onLeave: () => void,
  fileLinks?: TerminalFileLinkHandlers,
) {
  const classify = (uri: string):
    | { kind: "web" }
    | { kind: "file"; path: string; line?: number; column?: number }
    | null => {
    try {
      const { protocol } = new URL(uri);
      if (protocol === "http:" || protocol === "https:") return { kind: "web" };
      const parsed = fileLinks && protocol === "file:" ? parseTerminalFileUrlTarget(uri) : null;
      return parsed === null ? null : { kind: "file", path: parsed.filePath, line: parsed.line, column: parsed.column };
    } catch {
      return null;
    }
  };
  return {
    // xterm 默认在调用 handler 前过滤 file:，只有接好本地打开流程才放行。
    allowNonHttpProtocols: Boolean(fileLinks),
    activate: (event: MouseEvent, uri: string, range?: IBufferRange) => {
      // Alt 鼠标手势用于 CLI 的鼠标协议，不应同时触发链接打开。
      if (event.button !== 0 || event.altKey) return;
      const target = classify(uri);
      if (target?.kind === "web") {
        onActivate(uri);
      } else if (target?.kind === "file") {
        const location = target.line !== undefined ? { line: target.line, column: target.column } : undefined;
        if (location !== undefined || range !== undefined) {
          fileLinks?.activate(target.path, event, location, range);
        } else {
          fileLinks?.activate(target.path, event);
        }
      } else if (fileLinks?.fallbackActivate && canFallbackOscFileUri(uri)) {
        fileLinks.fallbackActivate(uri, event, range);
      }
    },
    hover: (event: MouseEvent, uri: string, range?: IBufferRange) => {
      const target = classify(uri);
      if (target?.kind === "web") {
        onHover(uri, event);
      } else if (target?.kind === "file") {
        if (range !== undefined) {
          fileLinks?.hover?.(target.path, event, range);
        } else {
          fileLinks?.hover?.(target.path, event);
        }
      }
    },
    leave: onLeave,
  } satisfies ILinkHandler;
}
