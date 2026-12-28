import type { ReactNode } from "react";

export type FolderTone = "excluded";

export interface FileIconInfo {
  icon: ReactNode;
  color: string;
  tone?: FolderTone;
}

interface IconVisual {
  svg: string;
  color: string;
  className?: string;
}

const DEFAULT_FILE_COLOR = "#64748b";
const DEFAULT_FOLDER_COLOR = "var(--cs-folder-icon, #64748b)";
const EXCLUDED_FOLDER_COLOR = "#d97706";

const EXCLUDED_FOLDER_NAMES = new Set([
  "node_modules",
  "dist",
  "build",
  "out",
  "target",
  ".next",
  ".nuxt",
  ".output",
  ".cache",
  ".turbo",
  ".parcel-cache",
  ".vite",
  "coverage",
  "__pycache__",
  ".pytest_cache",
  ".venv",
  "venv",
]);

function iconSvg(body: string): string {
  return `<svg viewBox="0 0 16 16" fill="none" focusable="false">${body}</svg>`;
}

function createFolderSvg(isExpanded: boolean, badge = ""): string {
  if (isExpanded) {
    return `<svg viewBox="0 0 16 16" fill="none" focusable="false"><path fill="currentColor" fill-opacity="0.10" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" d="M2 4.2A1.2 1.2 0 0 1 3.2 3h2.55c.35 0 .68.16.9.43l.58.72c.14.17.34.27.56.27h4.26c.66 0 1.2.54 1.2 1.2v.93H4.3c-.56 0-1.05.36-1.22.9L2 10.95V4.2z"/><path fill="currentColor" fill-opacity="0.20" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" d="M3.15 7.42a1.15 1.15 0 0 1 1.1-.82h9.45c.56 0 .96.54.78 1.07l-1.28 4.18a1.2 1.2 0 0 1-1.15.85H2.85c-.55 0-.95-.53-.79-1.06l1.09-4.22z"/>${badge}</svg>`;
  }
  return `<svg viewBox="0 0 16 16" fill="none" focusable="false"><path fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round" d="M2 4.2A1.2 1.2 0 0 1 3.2 3h2.65c.35 0 .68.16.9.43l.62.77c.14.17.34.27.56.27H12.8A1.2 1.2 0 0 1 14 5.67v6.13A1.2 1.2 0 0 1 12.8 13H3.2A1.2 1.2 0 0 1 2 11.8V4.2z"/>${badge}</svg>`;
}

// ---------------------------------------------------------------------------
// JetBrains New UI 轻量双色风 16×16 文件图标
// ---------------------------------------------------------------------------
const SVG_GIT = iconSvg(
  `<rect x="3.2" y="3.2" width="9.6" height="9.6" rx="1.6" transform="rotate(45 8 8)" fill="currentColor"/><path d="M6.05 3.65 8 5.6v5.1M8 5.6l2.5 2.5" stroke="#ffffff" stroke-width="1.08" stroke-linecap="round" stroke-linejoin="round"/><circle cx="8" cy="5.6" r="1.15" fill="#ffffff"/><circle cx="8" cy="10.7" r="1.15" fill="#ffffff"/><circle cx="10.5" cy="8.1" r="1.15" fill="#ffffff"/>`,
);
const SVG_GITIGNORE = iconSvg(
  `<rect x="3.2" y="3.2" width="9.6" height="9.6" rx="1.6" transform="rotate(45 8 8)" fill="currentColor"/><circle cx="8" cy="8" r="2.75" stroke="#ffffff" stroke-width="1.18"/><path d="M6.05 9.95 9.95 6.05" stroke="#ffffff" stroke-width="1.18" stroke-linecap="round"/>`,
);
const SVG_MARKDOWN = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.05 10.2V5.8l1.65 2.15L7.35 5.8v4.4M10.85 5.8v4.35m0 0-1.15-1.2m1.15 1.2 1.15-1.2" stroke="#ffffff" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_HTML = iconSvg(
  `<path d="M2.6 2.2h10.8l-1 10-4.4 1.6-4.4-1.6z" fill="currentColor"/><path d="M10.5 5H5.7l.2 2.5h4.2l-.3 2.9-1.8.6-1.8-.6-.12-1.2" stroke="#ffffff" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_XML = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.2"/><path d="M6.2 5.4 3.8 8l2.4 2.6M9.8 5.4 12.2 8l-2.4 2.6" stroke="currentColor" stroke-width="1.22" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_CSS = iconSvg(
  `<path d="M2.6 2.2h10.8l-1 10-4.4 1.6-4.4-1.6z" fill="currentColor"/><path d="M6.0 5.3c.45-.55 1.1-.8 1.95-.8 1.25 0 2.05.6 2.05 1.5 0 .7-.45 1.2-1.25 1.38.9.18 1.45.75 1.45 1.52 0 1-.88 1.65-2.25 1.65-.9 0-1.6-.28-2.05-.85" stroke="#ffffff" stroke-width="1.18" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_JSON = iconSvg(
  `<path d="M6.1 2.9c-1.1 0-1.65.65-1.65 1.65v1.8c0 .7-.35 1.15-1.05 1.4v.5c.7.25 1.05.7 1.05 1.4v1.8c0 1 .55 1.65 1.65 1.65M9.9 2.9c1.1 0 1.65.65 1.65 1.65v1.8c0 .7.35 1.15 1.05 1.4v.5c-.7.25-1.05.7-1.05 1.4v1.8c0 1-.55 1.65-1.65 1.65" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_PNPM = iconSvg(
  `<rect x="2" y="2" width="3.5" height="3.5" rx="0.6" fill="#f9ad00"/><rect x="6.25" y="2" width="3.5" height="3.5" rx="0.6" fill="#f9ad00"/><rect x="10.5" y="2" width="3.5" height="3.5" rx="0.6" fill="#f9ad00"/><rect x="6.25" y="6.25" width="3.5" height="3.5" rx="0.6" fill="#64748b"/><rect x="10.5" y="6.25" width="3.5" height="3.5" rx="0.6" fill="#f9ad00"/><rect x="2" y="10.5" width="3.5" height="3.5" rx="0.6" fill="#64748b"/><rect x="6.25" y="10.5" width="3.5" height="3.5" rx="0.6" fill="#64748b"/><rect x="10.5" y="10.5" width="3.5" height="3.5" rx="0.6" fill="#64748b"/>`,
);
const SVG_YAML = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.6 5.2h6.8M6.65 8h4.75M6.65 10.8h3.4" stroke="#ffffff" stroke-width="1.25" stroke-linecap="round"/><circle cx="4.55" cy="8" r="0.72" fill="#ffffff"/><circle cx="4.55" cy="10.8" r="0.72" fill="#ffffff"/>`,
);
const SVG_TOML = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M5.1 4.9h-1.1v6.2h1.1M10.9 4.9h1.1v6.2h-1.1" stroke="#ffffff" stroke-width="1.05" stroke-opacity="0.72" stroke-linecap="round" stroke-linejoin="round"/><path d="M6.1 5.7h3.8M8 5.7v4.6" stroke="#ffffff" stroke-width="1.25" stroke-linecap="round"/>`,
);
const SVG_TS = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.3 6.2h3.4M6 6.2v4.7M11.55 6.65c-.35-.28-.75-.45-1.25-.45-.68 0-1.15.36-1.15.9 0 1.15 2.4.78 2.4 2.15 0 .68-.55 1.12-1.32 1.12-.6 0-1.1-.22-1.5-.58" stroke="#ffffff" stroke-width="1.22" stroke-linecap="round"/>`,
);
const SVG_JS = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M6.85 6.1v3.3c0 .98-.58 1.55-1.48 1.55-.52 0-.95-.18-1.27-.48M11.6 6.65c-.35-.28-.75-.45-1.25-.45-.68 0-1.12.36-1.12.9 0 1.12 2.38.76 2.38 2.12 0 .68-.55 1.12-1.32 1.12-.6 0-1.08-.22-1.48-.58" stroke="#1e293b" stroke-width="1.26" stroke-linecap="round"/>`,
);
const SVG_REACT = iconSvg(
  `<circle cx="8" cy="8" r="1.4" fill="currentColor"/><ellipse cx="8" cy="8" rx="6" ry="2.3" stroke="currentColor" stroke-width="1.15"/><ellipse cx="8" cy="8" rx="6" ry="2.3" transform="rotate(60 8 8)" stroke="currentColor" stroke-width="1.15"/><ellipse cx="8" cy="8" rx="6" ry="2.3" transform="rotate(120 8 8)" stroke="currentColor" stroke-width="1.15"/>`,
);
const SVG_VUE = iconSvg(
  `<path d="M1.8 3h2.9L8 9.1 11.3 3h2.9L8 13.7z" fill="#41b883"/><path d="M4.7 3h1.95L8 5.6 9.35 3H11.3L8 9.1z" fill="#64748b"/>`,
);
const SVG_VITE = iconSvg(
  `<path d="M13.5 3.3L8 13.3 2.5 3.3l5.5 1 5.5-1z" fill="#7c5dfa" fill-opacity="0.14" stroke="#7c5dfa" stroke-width="1.15" stroke-linejoin="round"/><path d="M8.8 4.4L6.6 8.3h1.8l-.5 2.7 2.3-3.7H8.4l.4-2.9z" fill="#f5b82e"/>`,
);
const SVG_VITEST = iconSvg(
  `<path d="M3.2 4.2L8 12.6l4.8-8.4" stroke="#5fa022" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><path d="M9.6 2.8L7.6 6.2h1.6l-.8 2.8 2.6-3.6H9.2l.4-2.6z" fill="#f5b82e"/>`,
);
const SVG_LICENSE = iconSvg(
  `<circle cx="8" cy="6.2" r="3.8" fill="currentColor" fill-opacity="0.2" stroke="currentColor" stroke-width="1.28"/><path d="M5.8 9.3 4.8 13.8 8 12.1l3.2 1.7-1-4.5" fill="currentColor" fill-opacity="0.2" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><circle cx="8" cy="6.2" r="1.4" fill="currentColor"/>`,
);
const SVG_RUST = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M5.7 11.2V4.8h2.55a1.85 1.85 0 0 1 0 3.7H5.7M8.1 8.5l2.3 2.7" stroke="#ffffff" stroke-width="1.32" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_PYTHON = iconSvg(
  `<path fill="#3776ab" d="M7.9 2C5.2 2 5.4 3.2 5.4 3.2v1.25h2.6v.4H4.3S2.5 4.65 2.5 7.3s1.55 2.55 1.55 2.55h.95V8.6s-.05-1.55 1.5-1.55h2.6s1.45.02 1.45-1.4V3.35S10.8 2 7.9 2zM6.45 2.8a.48.48 0 1 1 0 .96.48.48 0 0 1 0-.96z"/><path fill="#ffd343" d="M8.1 14c2.7 0 2.5-1.2 2.5-1.2v-1.25H8v-.4h3.7s1.8.2 1.8-2.45-1.55-2.55-1.55-2.55H11v1.25s.05 1.55-1.5 1.55H6.9s-1.45-.02-1.45 1.4v2.3S5.2 14 8.1 14zm1.45-.8a.48.48 0 1 1 0-.96.48.48 0 0 1 0 .96z"/>`,
);
const SVG_GO = iconSvg(
  `<path d="M7.2 5.4A3.15 3.15 0 1 0 7.35 9.6V8H5.1" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/><circle cx="11.6" cy="8" r="2.6" stroke="currentColor" stroke-width="1.45"/>`,
);
const SVG_JAVA = iconSvg(
  `<path d="M3.8 7.5h6.8v1.9a3.4 3.4 0 0 1-6.8 0z" fill="#0284c7" fill-opacity="0.24" stroke="#0284c7" stroke-width="1.2" stroke-linejoin="round"/><path d="M10.6 8.1h1a1.15 1.15 0 0 1 0 2.3h-1M3.2 13.4h8.6" stroke="#0284c7" stroke-width="1.25" stroke-linecap="round"/><path d="M5.9 2.8c-.55.9.55 1.5 0 2.4M8.5 2.8c-.55.9.55 1.5 0 2.4" stroke="#ea580c" stroke-width="1.25" stroke-linecap="round"/>`,
);
const SVG_JSP = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.7 5.9v3.05a.92.92 0 0 1-1.1.9M8.85 6.35c-.3-.22-.6-.35-.98-.35-.52 0-.88.3-.88.74 0 .9 1.88.62 1.88 1.68 0 .54-.45.9-1.02.9-.48 0-.82-.18-1.08-.45M10.55 9.85V5.95h1.02a.88.88 0 0 1 0 1.76h-1.02" stroke="#ffffff" stroke-width="0.98" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_C = iconSvg(
  `<path d="M11.6 4.7a5 5 0 1 0 0 6.6" stroke="currentColor" stroke-width="1.7" stroke-linecap="round"/>`,
);
const SVG_CPP = iconSvg(
  `<path d="M6.6 5.2a3.3 3.3 0 1 0 0 5.6" stroke="currentColor" stroke-width="1.48" stroke-linecap="round"/><path d="M8.4 8h2.15M9.48 6.92v2.16M11.65 8h2.15M12.72 6.92v2.16" stroke="currentColor" stroke-width="1.22" stroke-linecap="round"/>`,
);
const SVG_HEADER = iconSvg(
  `<path d="M4.8 3.6v8.8M11.2 3.6v8.8M4.8 8h6.4" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/>`,
);
const SVG_CSHARP = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M7.15 5.9a2.55 2.55 0 1 0 0 4.2" stroke="#ffffff" stroke-width="1.2" stroke-linecap="round"/><path d="M9.15 6.3 8.7 9.7M10.95 6.3l-.45 3.4M8.3 7.4h3.2M8.1 8.6h3.2" stroke="#ffffff" stroke-width="0.92" stroke-linecap="round"/>`,
);
const SVG_RUBY = iconSvg(
  `<path d="M4.6 3.2h6.8l2.7 3.5L8 13.4 1.9 6.7z" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M1.9 6.7h12.2M5.8 3.2 8 13.4l2.2-10.2" stroke="currentColor" stroke-width="1.05" stroke-linejoin="round"/>`,
);
const SVG_LUA = iconSvg(
  `<circle cx="7.5" cy="8.5" r="4.9" fill="currentColor"/><circle cx="9.55" cy="6.45" r="1.35" fill="#ffffff"/><circle cx="12.7" cy="3.1" r="1.45" fill="currentColor"/>`,
);
const SVG_DART = iconSvg(
  `<path d="M2.2 8 5.9 4.3l5.5-1.4 2.4 2.4v6.3l-2.3 2.3H5.9z" fill="currentColor" fill-opacity="0.25" stroke="currentColor" stroke-width="1.05" stroke-linejoin="round"/><path d="M5.9 4.3l7.9 7.3L6.2 13.9 2.2 8z" fill="currentColor"/>`,
);
const SVG_KOTLIN = iconSvg(
  `<path d="M2.5 2.5h11L8 8l5.5 5.5h-11z" fill="currentColor"/>`,
);
const SVG_GRAPHQL = iconSvg(
  `<path d="M8 2.3 13 5.15v5.7L8 13.7 3 10.85v-5.7z" stroke="currentColor" stroke-width="1.05" stroke-linejoin="round"/><path d="M8 2.3 3 10.85h10z" stroke="currentColor" stroke-width="0.95" stroke-linejoin="round"/><circle cx="8" cy="2.3" r="1.15" fill="currentColor"/><circle cx="13" cy="5.15" r="1.15" fill="currentColor"/><circle cx="13" cy="10.85" r="1.15" fill="currentColor"/><circle cx="8" cy="13.7" r="1.15" fill="currentColor"/><circle cx="3" cy="10.85" r="1.15" fill="currentColor"/><circle cx="3" cy="5.15" r="1.15" fill="currentColor"/>`,
);
const SVG_ASTRO = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M8 4.1 11 10.6 8 9.2 5 10.6z" fill="#ffffff"/><path d="M6.8 10.8c.4 1 1.2 1.5 1.2 1.5s.8-.5 1.2-1.5" stroke="#ffffff" stroke-width="0.95" stroke-linecap="round"/>`,
);
const SVG_PHP = iconSvg(
  `<rect x="1.8" y="3.2" width="12.4" height="9.6" rx="2.6" fill="currentColor"/><path d="M3.7 9.9V6.5h1.25a.9.9 0 0 1 0 1.8H3.7M7.1 9.5V5.7m0 1.7a1.1 1.1 0 0 1 1.8.85v1.25M10.8 9.9V6.5h1.25a.9.9 0 0 1 0 1.8H10.8" stroke="#ffffff" stroke-width="0.92" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_SVELTE = iconSvg(
  `<path d="M11.9 3.6c-1.05-1.45-3.1-1.9-4.7-1L4.1 4.45c-1.55.9-2 2.9-.95 4.3.5.65 1.2 1.05 1.95 1.2-.6.75-.65 1.8-.05 2.65 1.05 1.45 3.1 1.9 4.7 1l3.1-1.85c1.55-.9 2-2.9.95-4.3-.5-.65-1.2-1.05-1.95-1.2.6-.75.65-1.8.05-2.65z" fill="currentColor"/><path d="M6.4 6.8 9.7 5M9.6 9.2 6.3 11" stroke="#ffffff" stroke-width="1.1" stroke-linecap="round"/>`,
);
const SVG_SWIFT = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.6 9.8c2.2 1.35 4.9 1.1 6.3-.35.55.55 1 1 1 1.3-.9-2.2-1.35-4.35-2.3-5.9.85 1.55 1.05 2.75.7 3.7C8.9 7.4 7.1 5.75 5.95 4.55c.75 1.4 2 2.85 2.85 3.65-1.3-.55-2.6-1.5-3.75-2.65.9 1.65 2.2 3.15 3.55 4.1-1.25.5-2.7.5-4-.15z" fill="#ffffff"/>`,
);
const SVG_CSV = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.2"/><path d="M2 6h12M6.2 6v8M2 10h12" stroke="currentColor" stroke-width="1.15"/>`,
);
const SVG_CONFIG = iconSvg(
  `<path d="M2.8 5.6h10.4M2.8 10.4h10.4" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/><circle cx="6.2" cy="5.6" r="1.9" fill="currentColor"/><circle cx="9.8" cy="10.4" r="1.9" fill="currentColor"/>`,
);
const SVG_SHELL = iconSvg(
  `<rect x="2" y="2.6" width="12" height="10.8" rx="2.2" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.2"/><path d="M4.6 5.7 7.2 8l-2.6 2.3M8.2 10.3h3.2" stroke="currentColor" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_FONT = iconSvg(
  `<path d="M3.2 4.8V3.3h9.6v1.5M8 3.3v9.4M5.8 12.7h4.4" stroke="currentColor" stroke-width="1.45" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_VECTOR = iconSvg(
  `<path d="M8 2.2 12.4 7.8 9.8 13.4H6.2L3.6 7.8z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M8 2.2v5.4" stroke="currentColor" stroke-width="1.15"/><circle cx="8" cy="8.4" r="1.2" fill="currentColor"/>`,
);
const SVG_LOG = iconSvg(
  `<rect x="2.2" y="2.4" width="11.6" height="11.2" rx="2.2" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.15"/><path d="M6.9 5.5h4.3M6.9 8h4.3M6.9 10.5h2.9" stroke="currentColor" stroke-width="1.2" stroke-linecap="round"/><circle cx="4.8" cy="5.5" r="0.8" fill="currentColor"/><circle cx="4.8" cy="8" r="0.8" fill="currentColor"/><circle cx="4.8" cy="10.5" r="0.8" fill="currentColor"/>`,
);
const SVG_SQL = iconSvg(
  `<ellipse cx="8" cy="4.2" rx="4.6" ry="1.6" stroke="currentColor" stroke-width="1.35"/><path d="M3.4 4.2v7.6c0 .9 2.05 1.6 4.6 1.6s4.6-.7 4.6-1.6V4.2M3.4 8c0 .9 2.05 1.6 4.6 1.6s4.6-.7 4.6-1.6" stroke="currentColor" stroke-width="1.35"/>`,
);
const SVG_IMAGE = iconSvg(
  `<rect x="2.2" y="2.8" width="11.6" height="10.4" rx="1.8" fill="currentColor" fill-opacity="0.14" stroke="currentColor" stroke-width="1.3"/><circle cx="5.7" cy="6" r="1.15" fill="currentColor"/><path d="M3.4 11.7 6.5 8.2l2 2 1.6-1.8 2.5 3.3" stroke="currentColor" stroke-width="1.3" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_AUDIO = iconSvg(
  `<path d="M6.2 11.2V4.1l6-1.2v7.1" stroke="currentColor" stroke-width="1.4" stroke-linecap="round" stroke-linejoin="round"/><circle cx="4.7" cy="11.6" r="1.65" fill="currentColor"/><circle cx="10.7" cy="10.4" r="1.65" fill="currentColor"/>`,
);
const SVG_VIDEO = iconSvg(
  `<rect x="2" y="3.2" width="12" height="9.6" rx="2" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.3"/><path d="M6.6 5.7 10.6 8l-4 2.3V5.7z" fill="currentColor"/>`,
);
const SVG_PDF = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M7.65 4.35c-.55 0-.8.55-.65 1.25.35 1.7 1.9 3.65 3.65 4.35.65.25 1.15-.1 1.05-.65-.15-.65-.9-.95-2-.9-1.85.1-4.15 1.05-5.1 2.05-.4.45-.1 1.1.45.95.8-.2 1.85-1.45 2.55-3.15.65-1.6.75-3.9.05-3.9z" stroke="#ffffff" stroke-width="0.98" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_PPT = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M6 11.25V4.75h2.35a1.9 1.9 0 0 1 0 3.8H6" stroke="#ffffff" stroke-width="1.32" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_WORD = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M4.6 5.45 6.2 10.75 8 6.45l1.8 4.3 1.6-5.3" stroke="#ffffff" stroke-width="1.25" stroke-linecap="round" stroke-linejoin="round"/>`,
);
const SVG_SHEET = iconSvg(
  `<rect x="2" y="2" width="12" height="12" rx="2.6" fill="currentColor"/><path d="M5.4 5.1 10.6 10.9M10.6 5.1 5.4 10.9" stroke="#ffffff" stroke-width="1.38" stroke-linecap="round"/>`,
);
const SVG_ARCHIVE = iconSvg(
  `<path d="M2.2 5.4 3.9 2.6h8.2l1.7 2.8v7a1.2 1.2 0 0 1-1.2 1.2H3.4a1.2 1.2 0 0 1-1.2-1.2z" fill="currentColor" fill-opacity="0.18" stroke="currentColor" stroke-width="1.2" stroke-linejoin="round"/><path d="M2.2 5.4h11.6M8 2.6v2.8" stroke="currentColor" stroke-width="1.2"/><rect x="6.3" y="7.5" width="3.4" height="2" rx="0.6" fill="currentColor"/>`,
);
const SVG_ENV = iconSvg(
  `<path d="M4.2 3.8v8.4M8 3.8v8.4M11.8 3.8v8.4" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/><circle cx="4.2" cy="6.2" r="1.3" fill="currentColor"/><circle cx="8" cy="9.8" r="1.3" fill="currentColor"/><circle cx="11.8" cy="6.2" r="1.3" fill="currentColor"/>`,
);
const SVG_LOCK = iconSvg(
  `<rect x="3.5" y="7" width="9" height="6.2" rx="1.4" fill="currentColor" fill-opacity="0.16" stroke="currentColor" stroke-width="1.3"/><path d="M5.4 7V5.3a2.6 2.6 0 0 1 5.2 0V7" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>`,
);
const SVG_DOCKER = iconSvg(
  `<path fill="currentColor" d="M1.6 8.3h9.8c.45-1.1 1.3-1.7 2.4-1.5.2.9-.2 1.8-.9 2.3.5.1.9.1 1.3 0-.4.9-1.1 1.3-2.1 1.3-.6 2.1-2.5 3.2-5.4 3.2-3.1 0-4.9-1.6-5.1-5.3zm1.6-2.4h1.7v1.7H3.2zm2.2 0h1.7v1.7H5.4zm2.2 0h1.7v1.7H7.6zM5.4 3.7h1.7v1.7H5.4z"/>`,
);
const SVG_TEXT_DOC = iconSvg(
  `<path d="M3.6 2.4h5.9l3 3v8.2a.9.9 0 0 1-.9.9H4.5a.9.9 0 0 1-.9-.9V2.4z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M9.5 2.4v3h3" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M5.6 7.8h4.8M5.6 10.2h3.4" stroke="currentColor" stroke-width="1.25" stroke-linecap="round"/>`,
);
const SVG_DEFAULT_FILE = iconSvg(
  `<path d="M3.6 2.4h5.9l3 3v8.2a.9.9 0 0 1-.9.9H4.5a.9.9 0 0 1-.9-.9V2.4z" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/><path d="M9.5 2.4v3h3" stroke="currentColor" stroke-width="1.25" stroke-linejoin="round"/>`,
);

const COLOR_TS = "#3178c6";
const COLOR_JS = "#eab308";
const COLOR_REACT = "#0ea5e9";
const COLOR_MD = "#475569";
const COLOR_HTML = "#ea580c";
const COLOR_XML = "#c87532";
const COLOR_CSS = "#2563eb";
const COLOR_JSON = "#d97706";
const COLOR_YAML = "#e11d48";
const COLOR_TOML = "#0d9488";
const COLOR_GIT = "#f05032";
const COLOR_RUST = "#c2410c";
const COLOR_PYTHON = "#3776ab";
const COLOR_GO = "#0891b2";
const COLOR_JAVA = "#c65353";
const COLOR_SHELL = "#0d9488";
const COLOR_IMAGE = "#059669";
const COLOR_AUDIO = "#7c3aed";
const COLOR_VIDEO = "#db2777";
const COLOR_PDF = "#dc2626";
const COLOR_PPT = "#d24726";
const COLOR_WORD = "#2563eb";
const COLOR_SHEET = "#16a34a";
const COLOR_ARCHIVE = "#d97706";
const COLOR_LICENSE = "#d97706";

const EXACT_FILE_MAP: Record<string, IconVisual> = {
  ".gitignore": { svg: SVG_GITIGNORE, color: "#64748b", className: "app-gitignore-file-icon" },
  ".gitattributes": { svg: SVG_GIT, color: COLOR_GIT },
  ".gitmodules": { svg: SVG_GIT, color: COLOR_GIT },
  ".dockerignore": { svg: SVG_DOCKER, color: "#64748b" },
  "dockerfile": { svg: SVG_DOCKER, color: "#0284c7" },
  "docker-compose.yml": { svg: SVG_DOCKER, color: "#0284c7" },
  "docker-compose.yaml": { svg: SVG_DOCKER, color: "#0284c7" },
  "package.json": { svg: SVG_JSON, color: COLOR_JSON },
  "package-lock.json": { svg: SVG_LOCK, color: COLOR_JSON },
  "pnpm-lock.yaml": { svg: SVG_PNPM, color: "#d94862", className: "app-yaml-file-icon" },
  "pnpm-workspace.yaml": { svg: SVG_PNPM, color: "#d94862", className: "app-yaml-file-icon" },
  "tsconfig.json": { svg: SVG_TS, color: COLOR_TS },
  "jsconfig.json": { svg: SVG_JS, color: COLOR_JS },
  "cargo.toml": { svg: SVG_RUST, color: COLOR_RUST },
  "cargo.lock": { svg: SVG_LOCK, color: COLOR_RUST },
  "license": { svg: SVG_LICENSE, color: COLOR_LICENSE },
  "license.md": { svg: SVG_LICENSE, color: COLOR_LICENSE },
  "license.txt": { svg: SVG_LICENSE, color: COLOR_LICENSE },
  "copying": { svg: SVG_LICENSE, color: COLOR_LICENSE },
  "readme": { svg: SVG_MARKDOWN, color: COLOR_MD, className: "app-markdown-file-icon" },
};

const EXTENSION_MAP: Record<string, IconVisual> = {
  // TypeScript / JavaScript
  ts: { svg: SVG_TS, color: COLOR_TS },
  mts: { svg: SVG_TS, color: COLOR_TS },
  cts: { svg: SVG_TS, color: COLOR_TS },
  tsx: { svg: SVG_REACT, color: COLOR_REACT },
  js: { svg: SVG_JS, color: COLOR_JS },
  mjs: { svg: SVG_JS, color: COLOR_JS },
  cjs: { svg: SVG_JS, color: COLOR_JS },
  jsx: { svg: SVG_REACT, color: COLOR_REACT },

  // Web & Frameworks
  html: { svg: SVG_HTML, color: COLOR_HTML },
  htm: { svg: SVG_HTML, color: COLOR_HTML },
  css: { svg: SVG_CSS, color: COLOR_CSS },
  scss: { svg: SVG_CSS, color: "#db2777" },
  sass: { svg: SVG_CSS, color: "#db2777" },
  less: { svg: SVG_CSS, color: "#1d4ed8" },
  vue: { svg: SVG_VUE, color: "#41b883" },
  svelte: { svg: SVG_SVELTE, color: "#ff3e00" },
  astro: { svg: SVG_ASTRO, color: "#ea580c" },

  // Data & Config
  json: { svg: SVG_JSON, color: COLOR_JSON },
  jsonc: { svg: SVG_JSON, color: COLOR_JSON },
  json5: { svg: SVG_JSON, color: COLOR_JSON },
  yml: { svg: SVG_YAML, color: COLOR_YAML, className: "app-yaml-file-icon" },
  yaml: { svg: SVG_YAML, color: COLOR_YAML, className: "app-yaml-file-icon" },
  toml: { svg: SVG_TOML, color: COLOR_TOML },
  xml: { svg: SVG_XML, color: COLOR_XML, className: "app-xml-file-icon" },
  svg: { svg: SVG_VECTOR, color: "#d97706" },
  csv: { svg: SVG_CSV, color: COLOR_SHEET },
  ini: { svg: SVG_CONFIG, color: DEFAULT_FILE_COLOR },
  conf: { svg: SVG_CONFIG, color: DEFAULT_FILE_COLOR },
  env: { svg: SVG_ENV, color: "#ca8a04" },
  lock: { svg: SVG_LOCK, color: DEFAULT_FILE_COLOR },
  log: { svg: SVG_LOG, color: DEFAULT_FILE_COLOR },

  // Docs & Office
  md: { svg: SVG_MARKDOWN, color: COLOR_MD, className: "app-markdown-file-icon" },
  mdx: { svg: SVG_MARKDOWN, color: COLOR_MD, className: "app-markdown-file-icon" },
  markdown: { svg: SVG_MARKDOWN, color: COLOR_MD, className: "app-markdown-file-icon" },
  txt: { svg: SVG_TEXT_DOC, color: DEFAULT_FILE_COLOR },
  pdf: { svg: SVG_PDF, color: COLOR_PDF },
  doc: { svg: SVG_WORD, color: COLOR_WORD },
  docx: { svg: SVG_WORD, color: COLOR_WORD },
  ppt: { svg: SVG_PPT, color: COLOR_PPT, className: "app-powerpoint-file-icon" },
  pptx: { svg: SVG_PPT, color: COLOR_PPT, className: "app-powerpoint-file-icon" },
  pps: { svg: SVG_PPT, color: COLOR_PPT, className: "app-powerpoint-file-icon" },
  ppsx: { svg: SVG_PPT, color: COLOR_PPT, className: "app-powerpoint-file-icon" },
  xls: { svg: SVG_SHEET, color: COLOR_SHEET },
  xlsx: { svg: SVG_SHEET, color: COLOR_SHEET },

  // Backend & Systems
  rs: { svg: SVG_RUST, color: COLOR_RUST },
  py: { svg: SVG_PYTHON, color: COLOR_PYTHON },
  pyw: { svg: SVG_PYTHON, color: COLOR_PYTHON },
  go: { svg: SVG_GO, color: COLOR_GO },
  java: { svg: SVG_JAVA, color: COLOR_JAVA },
  jsp: { svg: SVG_JSP, color: COLOR_JAVA, className: "app-jsp-file-icon" },
  kt: { svg: SVG_KOTLIN, color: "#7f52ff" },
  kts: { svg: SVG_KOTLIN, color: "#7f52ff" },
  c: { svg: SVG_C, color: "#2563eb" },
  h: { svg: SVG_HEADER, color: "#7c3aed" },
  cpp: { svg: SVG_CPP, color: "#00599c" },
  hpp: { svg: SVG_HEADER, color: "#7c3aed" },
  cc: { svg: SVG_CPP, color: "#00599c" },
  cs: { svg: SVG_CSHARP, color: "#16a34a" },
  rb: { svg: SVG_RUBY, color: "#cc342d" },
  php: { svg: SVG_PHP, color: "#5b64b2" },
  swift: { svg: SVG_SWIFT, color: "#f05138" },
  dart: { svg: SVG_DART, color: "#0175c2" },
  lua: { svg: SVG_LUA, color: "#3b82f6" },
  sql: { svg: SVG_SQL, color: "#0284c7" },
  graphql: { svg: SVG_GRAPHQL, color: "#e10098" },
  gql: { svg: SVG_GRAPHQL, color: "#e10098" },

  // Shell & Scripts
  sh: { svg: SVG_SHELL, color: COLOR_SHELL },
  bash: { svg: SVG_SHELL, color: COLOR_SHELL },
  zsh: { svg: SVG_SHELL, color: COLOR_SHELL },
  fish: { svg: SVG_SHELL, color: COLOR_SHELL },
  ps1: { svg: SVG_SHELL, color: COLOR_TS },
  psm1: { svg: SVG_SHELL, color: COLOR_TS },
  bat: { svg: SVG_SHELL, color: "#ca8a04" },
  cmd: { svg: SVG_SHELL, color: "#ca8a04" },

  // Media & Fonts
  png: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  jpg: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  jpeg: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  gif: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  webp: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  ico: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  bmp: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  avif: { svg: SVG_IMAGE, color: COLOR_IMAGE },
  mp3: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  wav: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  ogg: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  flac: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  m4a: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  aac: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  wma: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  oga: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  opus: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  aif: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  aiff: { svg: SVG_AUDIO, color: COLOR_AUDIO },
  mp4: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  webm: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  mov: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  m4v: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  mkv: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  avi: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  wmv: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  mpg: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  mpeg: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  "3gp": { svg: SVG_VIDEO, color: COLOR_VIDEO },
  m2ts: { svg: SVG_VIDEO, color: COLOR_VIDEO },
  woff: { svg: SVG_FONT, color: "#64748b" },
  woff2: { svg: SVG_FONT, color: "#64748b" },
  ttf: { svg: SVG_FONT, color: "#64748b" },
  otf: { svg: SVG_FONT, color: "#64748b" },

  // Archives
  zip: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  rar: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  "7z": { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  tar: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  gz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  gzip: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  bz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  bz2: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  xz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  lz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  lz4: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  zst: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  tgz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  tbz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  tbz2: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  txz: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
  cab: { svg: SVG_ARCHIVE, color: COLOR_ARCHIVE, className: "app-archive-file-icon" },
};

interface FolderStyle {
  color: string;
  badge?: string;
}

const FOLDER_STYLE_MAP: Record<string, FolderStyle> = {
  src: {
    color: "#0ea5e9",
    badge: `<path d="M9.6 9.3l-1 .9 1 .9M12.2 9.3l1 .9-1 .9" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>`,
  },
  docs: {
    color: "#3b82f6",
    badge: `<path d="M9.4 9.2h3.4M9.4 10.9h2.2" stroke="currentColor" stroke-width="1.15" stroke-linecap="round"/>`,
  },
  scripts: {
    color: "#14b8a6",
    badge: `<path d="M9.2 9.1l1.2 1-1.2 1M11.1 11.1h1.6" stroke="currentColor" stroke-width="1.15" stroke-linecap="round" stroke-linejoin="round"/>`,
  },
  public: { color: "#10b981" },
  assets: { color: "#10b981" },
  images: { color: "#10b981" },
  test: { color: "#65a30d" },
  tests: { color: "#65a30d" },
  ".github": {
    color: "#6366f1",
    badge: `<circle cx="11.4" cy="10.2" r="2.1" fill="currentColor" fill-opacity="0.22" stroke="currentColor" stroke-width="1.1"/>`,
  },
  ".krosna": {
    color: "#8b5cf6",
    badge: `<circle cx="11.4" cy="10.1" r="1.35" fill="currentColor"/>`,
  },
  ".vscode": { color: "#2563eb" },
};

export function getFileExtension(name: string): string {
  const normalizedName = name.trim().toLowerCase();
  const lastDotIndex = normalizedName.lastIndexOf(".");
  if (lastDotIndex <= 0 || lastDotIndex === normalizedName.length - 1) return "";
  return normalizedName.slice(lastDotIndex + 1);
}

function createFileIcon(svg: string, color: string, className = ""): FileIconInfo {
  return {
    icon: (
      <span
        className={`app-seti-file-icon ${className}`.trim()}
        aria-hidden="true"
        dangerouslySetInnerHTML={{ __html: svg.replace(/<svg\b/, `<svg color="${color}"`) }}
      />
    ),
    color,
  };
}

function resolvePrefixVisual(normalizedName: string): IconVisual | null {
  if (normalizedName.startsWith("vite.config.")) {
    return { svg: SVG_VITE, color: "#646cff" };
  }
  if (normalizedName.startsWith("vitest.config.")) {
    return { svg: SVG_VITEST, color: "#729b1b" };
  }
  if (normalizedName.startsWith("tsconfig.") && normalizedName.endsWith(".json")) {
    return { svg: SVG_TS, color: COLOR_TS };
  }
  if (normalizedName === ".env" || normalizedName.startsWith(".env.")) {
    return { svg: SVG_ENV, color: "#ca8a04" };
  }
  if (normalizedName.startsWith("eslint.config.") || normalizedName.startsWith(".eslintrc")) {
    return { svg: SVG_JS, color: "#6366f1" };
  }
  if (normalizedName.startsWith("prettier.config.") || normalizedName.startsWith(".prettierrc")) {
    return { svg: SVG_JSON, color: "#0ea5e9" };
  }
  return null;
}

export function isMarkdownFile(path: string): boolean {
  const normalizedPath = path.replace(/[\\/]+$/, "");
  const fileName = normalizedPath.split(/[\\/]/).filter(Boolean).pop() ?? path;
  const extension = fileName.split(".").pop()?.toLowerCase() ?? "";
  return extension === "md" || extension === "markdown";
}

function fileVisualByName(fileName: string): IconVisual {
  const normalizedName = fileName.trim().toLowerCase();

  const exactVisual = EXACT_FILE_MAP[normalizedName];
  if (exactVisual) {
    return exactVisual;
  }

  const prefixVisual = resolvePrefixVisual(normalizedName);
  if (prefixVisual) {
    return prefixVisual;
  }

  const extension = getFileExtension(normalizedName);
  const extVisual = EXTENSION_MAP[extension];
  if (extVisual) {
    return extVisual;
  }

  return { svg: SVG_DEFAULT_FILE, color: DEFAULT_FILE_COLOR };
}

export function getFileIconByName(fileName: string): FileIconInfo {
  const visual = fileVisualByName(fileName);
  return createFileIcon(visual.svg, visual.color, visual.className);
}

export function getFileVisual(
  fileName: string,
  isDir = false,
  isExpanded = false,
  inheritedTone?: FolderTone,
): IconVisual & { tone?: FolderTone } {
  if (!isDir) {
    const fileVisual = fileVisualByName(fileName);
    return inheritedTone ? { ...fileVisual, tone: inheritedTone } : fileVisual;
  }

  const normalizedName = fileName.trim().toLowerCase();
  const isExcluded = EXCLUDED_FOLDER_NAMES.has(normalizedName) || inheritedTone === "excluded";
  const semanticStyle = isExcluded ? undefined : FOLDER_STYLE_MAP[normalizedName];
  const color = isExcluded ? EXCLUDED_FOLDER_COLOR : (semanticStyle?.color ?? DEFAULT_FOLDER_COLOR);
  const svg = createFolderSvg(isExpanded, isExpanded ? undefined : semanticStyle?.badge);
  return { svg, color, tone: isExcluded ? "excluded" : undefined };
}

export function getFileIcon(
  fileName: string,
  isDir = false,
  isExpanded = false,
  inheritedTone?: FolderTone,
): FileIconInfo {
  const { svg, color, className, tone } = getFileVisual(fileName, isDir, isExpanded, inheritedTone);
  if (!isDir) {
    const file = createFileIcon(svg, color, className);
    return tone ? { ...file, tone } : file;
  }

  return {
    icon: (
      <span
        className="app-folder-icon"
        aria-hidden="true"
        dangerouslySetInnerHTML={{ __html: svg.replace(/<svg\b/, `<svg color="${color}"`) }}
      />
    ),
    color,
    tone,
  };
}
