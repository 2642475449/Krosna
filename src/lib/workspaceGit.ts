import type { getGitPrimaryAction } from "./gitPrimaryAction";
import type { GitGraphCommit } from "@/types";
import { getContrastRatio, MIN_TEXT_CONTRAST_RATIO } from "./colorContrast";
import { chromeColor } from "./workspaceColor";

export type GitWidget =
  | { kind: "branch"; name: string; ahead: number; behind: number; open: boolean }
  | { kind: "views"; changes: string; graph: string; count: number; history: boolean; graphActive: boolean; hot?: "changes" | "graph" }
  | { kind: "composer"; text: string; placeholder: boolean; scroll: number; scope: string; mixed: boolean;
      ai: string; enabled: boolean; loading: boolean; hot?: "generate" | "profiles" }
  | { kind: "actions"; name: string; action: ReturnType<typeof getGitPrimaryAction>; ready: boolean;
      menu: boolean; loading: boolean; hot?: "primary" | "menu" };

export const gitWidgets = new WeakMap<Element, { id: string; read: (el: HTMLElement) => GitWidget }>();

// 提交图中普通行、加载提示和展开文件等高。直接把可见下标映射到提交或文件。
export function graphSlot(slot: number, expanded: number, count: number) {
  if (expanded < 0 || slot <= expanded) return { commit: slot, file: -1 };
  if (slot <= expanded + count) return { commit: expanded, file: slot - expanded - 1 };
  return { commit: slot - count, file: -1 };
}

type Lane = { id: string; color: string };
type Link = { kind: "line" | "join" | "fork" | "up" | "down"; from: number; to: number; color: string };
type GraphLink = Omit<Link, "color"> & { color: number };

export type GraphRow = {
  kind: "graph";
  name: string;
  columns: number;
  links: GraphLink[];
  selected: boolean;
  node?: {
    lane: number; color: number; head: boolean; merge: boolean; oid: string;
    badges: { name: string; color?: number; ink?: number }[];
  };
  file?: {
    parent: string; old?: string; icon: string; tint: number; badge: string; ink: number; opening: boolean;
  };
  note?: "empty" | "loading" | "error";
};

export function graphColor(color: string) {
  const result = chromeColor(color);
  if (result === undefined) throw new RangeError("Unsupported graph color");
  return result;
}

// 徽标用主题文字或卡片底色中更清晰的一种。必要时小幅调整徽标底色，保留泳道颜色。
export function graphBadgeColors(value: string, theme: { text: number; card: number }) {
  const hex = (n: number) => "#" + n.toString(16).padStart(6, "0");
  const { text, card } = theme;
  const useText = getContrastRatio(hex(text), value) >= getContrastRatio(hex(card), value);
  const ink = useText ? text : card;
  const target = useText ? card : text;
  const base = graphColor(value);
  for (let step = 0; step < 10; step++) {
    const channel = (offset: number) => Math.round(
      (((base >> offset) & 255) * (10 - step) + ((target >> offset) & 255) * step) / 10,
    ) << offset;
    const color = channel(16) | channel(8) | channel(0);
    if (getContrastRatio(hex(ink), hex(color)) >= MIN_TEXT_CONTRAST_RATIO) return { color, ink };
  }
  return { color: target, ink };
}

// 两种绘制路径共用分叉、汇合、直连的判定。宿主无需接收完整提交 ID 或父提交列表。
export function graphGeometry(commit: Pick<GitGraphCommit, "oid" | "parentOids">, input: Lane[], output: Lane[], fallback: string) {
  const source = input.findIndex((item) => item.id === commit.oid);
  const lane = source < 0 ? input.length : source;
  const columns = Math.max(1, input.length, output.length, lane + 1);
  const continues = commit.parentOids.length > 0;
  const color = (continues ? output[lane]?.color : undefined) ?? input[lane]?.color ?? fallback;
  const links: Link[] = [];
  let next = 0;
  input.forEach((item, from) => {
    if (item.id === commit.oid) {
      if (from !== lane) links.push({ kind: "join", from, to: lane, color: item.color });
      else if (continues) next++;
    } else if (item.id === output[next]?.id) {
      links.push({ kind: "line", from, to: next++, color: item.color });
    }
  });
  for (const parent of commit.parentOids.slice(1)) {
    let to = output.length - 1;
    while (to >= 0 && output[to].id !== parent) to--;
    if (to >= 0) links.push({ kind: "fork", from: lane, to, color: output[to].color });
  }
  if (source >= 0) links.push({ kind: "up", from: lane, to: lane, color: input[lane].color });
  if (continues) links.push({ kind: "down", from: lane, to: lane, color });
  return { lane, columns, color, links };
}

export function graphPath(link: Link, unit: number, radius: number) {
  const x = (link.from + 1) * unit;
  const end = (link.to + 1) * unit;
  const height = unit * 2;
  switch (link.kind) {
    case "join": return `M${x} 0 A${unit} ${unit} 0 0 1 ${x - unit} ${unit} H${end}`;
    case "fork": return `M${x} ${unit} H${end - unit} A${unit} ${unit} 0 0 1 ${end} ${height}`;
    case "up": return `M${x} 0 V${unit}`;
    case "down": return `M${x} ${unit} V${height}`;
    case "line": return x === end ? `M${x} 0 V${height}`
      : `M${x} 0 V${unit - radius} A${radius} ${radius} 0 0 1 ${x - radius} ${unit} H${end + radius} A${radius} ${radius} 0 0 0 ${end} ${unit + radius} V${height}`;
  }
}
