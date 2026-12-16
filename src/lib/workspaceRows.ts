import type { GitWidget, GraphRow } from "./workspaceGit";
import type { SidebarAction, SidebarInput, SidebarRouter, SidebarHover } from "./workspaceSidebarInput";
import { chromeColor } from "./workspaceColor";
import type { TreeGitTone } from "@/components/layout/sidebar/treeGitStatus";
import type { SessionFeedbackState } from "./sessionFeedback";

export type TabTool = "settings" | "tasks" | "market" | "history";

export type SidebarRow = GraphRow | {
  kind: "git";
  name: string;
  parent: string;
  old?: string;
  change: string;
  added?: string;
  removed?: string;
  selected: boolean;
  disabled: boolean;
  staged: boolean;
  icon: string;
  tint: number;
} | {
  kind: "tab";
  name: string;
  extension?: string;
  agent?: string;
  icon?: string;
  tint?: number;
  tool?: TabTool;
  active: boolean;
  preview: boolean;
  file: boolean;
  dirty: boolean;
  close: boolean;
  hot: boolean;
  status?: Exclude<SessionFeedbackState, "unknown">;
} | {
  kind: "file";
  name: string;
  icon: string;
  tint: number;
  depth: number;
  directory: boolean;
  expanded: boolean;
  selected: boolean;
  active: boolean;
  ignored: boolean;
  excluded: boolean;
  before: boolean;
  after: boolean;
  cut: boolean;
  tone?: TreeGitTone;
  badge?: string;
} | {
  kind: "session";
  name: string;
  agent: string;
  active: boolean;
  time: string;
  status?: Exclude<SessionFeedbackState, "unknown">;
};

type Box = Pick<DOMRect, "left" | "right" | "top" | "bottom">;
const tokens = {
  text: "text-primary", muted: "text-secondary", subtle: "text-tertiary",
  accent: "primary", active: "bg-active", hover: "bg-hover", yellow: "accent-yellow",
  card: "bg-card-solid", border: "border-card", onPrimary: "text-on-primary", divider: "border-sidebar",
  green: "success", danger: "danger", folder: "folder-icon",
} as const;
type Palette = Record<keyof typeof tokens | "radius", number>;

export interface GitWidgetFrame {
  rect: [number, number, number, number];
  clip: [number, number, number, number];
  scaleMilli: number;
  alpha: number;
  hovered: boolean;
  theme: Palette;
  widget: GitWidget;
}

export interface SidebarList {
  input?: SidebarInput;
  origin: [number, number];
  width: number;
  clip: [number, number, number, number];
  scaleMilli: number;
  rowHeight: 22 | 24 | 28 | 36 | 48;
  columns?: number[];
  alpha: number;
  hovered?: number;
  focused: boolean;
  theme: Palette;
  rows: (SidebarRow | null)[];
}

export interface RowSource {
  keyAt?: (index: number) => string | undefined;
  action?: SidebarAction;
  hover?: SidebarHover;
  setHover?: (hover?: SidebarHover) => void;
  count: number;
  rowHeight: SidebarList["rowHeight"];
  column?: (index: number) => Box | undefined;
  read: (index: number, theme: Palette) => SidebarRow;
}

export const SIDEBAR_ROWS_CHANGED = "gpui-sidebar-rows-changed";
export const sidebarSources = new WeakMap<Element, RowSource & { id: string }>();

export interface SidebarCapture {
  router?: SidebarRouter;
  lists: SidebarList[];
  widgets?: GitWidgetFrame[];
  ids: string[];
}

export function sidebarPalette(style: CSSStyleDeclaration): Palette {
  const values = {} as Palette;
  for (const key of Object.keys(tokens) as (keyof typeof tokens)[]) {
    const color = chromeColor(style.getPropertyValue("--cs-" + tokens[key]));
    if (color === undefined) throw new Error("Unsupported sidebar theme");
    values[key] = color;
  }
  values.radius = Math.min(255, Math.max(0, Math.round(parseFloat(style.getPropertyValue("--cs-radius-overlay")) || 0)));
  return values;
}

export function visibleRows(count: number, top: number, bottom: number, height: number, overscan = 0) {
  const start = Math.max(0, Math.min(count, Math.floor(top / height) - overscan));
  const end = Math.max(start, Math.min(count, Math.ceil(bottom / height) + overscan));
  return { start, end };
}

// 文件按名称定宽，会话标签可收缩。只读取可见项及二分查找涉及的外框。
function tabColumns(count: number, column: NonNullable<RowSource["column"]>, left: number, right: number, scale: number) {
  const at = (index: number) => {
    const box = column(index);
    if (!box || !(box.right > box.left)) throw new RangeError("Missing tab bounds");
    return box;
  };
  let start = 0;
  let end = count;
  while (start < end) {
    const mid = Math.floor((start + end) / 2);
    if (at(mid).right <= left) start = mid + 1;
    else end = mid;
  }
  const columns: number[] = [];
  for (; end < count; end++) {
    const box = at(end);
    if (box.left >= right) break;
    if (end - start >= 512) throw new RangeError("Too many tabs");
    if (!columns.length) columns.push(Math.round(box.left * scale));
    const edge = Math.round(box.right * scale);
    if (edge <= columns[columns.length - 1]) throw new RangeError("Invalid tab bounds");
    columns.push(edge);
  }
  return { start, end, columns };
}

// 容器提供滚动偏移和裁剪边界。只读可见行，包含首尾部分露出的两行。
export function sidebarList(
  source: RowSource, rect: Box, clip: Box, scale: number, alpha: number, theme: Palette,
  focused: boolean, hovered: number | undefined, live: Set<number>,
): SidebarList | undefined {
  const { count, rowHeight, read } = source;
  const left = Math.max(clip.left, rect.left);
  const right = Math.min(clip.right, rect.right);
  const top = Math.max(clip.top, rect.top);
  const bottom = Math.min(clip.bottom, rect.bottom);
  const px = (v: number) => Math.round(v * scale);
  if (px(left) >= px(right) || px(top) >= px(bottom)) return;
  const horizontal = rowHeight === 36;
  if (horizontal !== !!source.column) throw new RangeError("Invalid list layout");
  const tabs = source.column && tabColumns(count, source.column, left, right, scale);
  const { start, end } = tabs ?? visibleRows(count, top - rect.top, bottom - rect.top, rowHeight);
  if (start >= end) return;
  if (end - start > 512 || scale < 0.5 || scale > 6 || !Number.isFinite(scale)) {
    throw new RangeError("Unsupported sidebar viewport");
  }
  const rows = Array.from({ length: end - start }, (_, offset) => {
    const index = start + offset;
    return rowHeight === 48 && live.has(index) ? null : read(index, theme);
  });
  return {
    clip: [px(left), px(top), px(right) - px(left), px(bottom) - px(top)],
    origin: [px(rect.left), px(rect.top + (tabs ? 0 : start * rowHeight))],
    columns: tabs?.columns,
    width: px(rect.right) - px(rect.left),
    scaleMilli: Math.round(scale * 1000), rowHeight, alpha: Math.round(alpha * 255),
    hovered: hovered !== undefined && hovered >= start && hovered < end ? hovered - start : undefined,
    focused, theme, rows,
  };
}
