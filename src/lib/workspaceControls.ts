import type { WorkspaceControl, WorkspaceControls, WorkspaceRegionKind } from "@/lib/api";
import { chromeColor } from "@/lib/workspaceColor";
import { getPetSpriteFrame } from "@/lib/pixelPetSprites";
import { isSettingsTab, isWorkspaceSettingsVisible } from "@/lib/workspaceSettings";
import type { AppState } from "@/store/types";

type ControlState = Pick<AppState, "activeSessionId" | "tabsById" | "closeTab" | "activeSidebarSection" |
  "sidebarCollapsed" | "setSidebarCollapsed" | "setActiveSidebarSection" | "togglePixelPetVisible">;

// 原生鼠标和网页键盘走相同的业务动作，始终以点击时的工作区为准。
export function activateWorkspaceControl(state: ControlState, action: WorkspaceControl) {
  if (action === "pet") {
    state.togglePixelPetVisible();
    return;
  }
  if (action !== "sessions" && action !== "project" && action !== "git") return;
  if (isWorkspaceSettingsVisible(state)) {
    const settings = Object.keys(state.tabsById).find((id) => isSettingsTab(id, state.tabsById));
    if (settings) state.closeTab(settings);
  }
  if (action === state.activeSidebarSection) {
    state.setSidebarCollapsed(!state.sidebarCollapsed);
  } else {
    state.setActiveSidebarSection(action);
    state.setSidebarCollapsed(false);
  }
}

const tokens = {
  app: "bg-app", header: "bg-header", card: "bg-card-solid", border: "border-card",
  sideBorder: "border-sidebar", text: "text-primary", secondary: "text-secondary",
  hover: "bg-hover", active: "bg-active", accent: "primary", onAccent: "text-on-primary",
  closeHover: "window-close-hover-bg", closePressed: "window-close-pressed-bg", closeText: "window-close-text",
} as const;

export function workspaceTheme(read: (key: string) => string): WorkspaceControls["theme"] | undefined {
  const theme = {} as WorkspaceControls["theme"];
  for (const key of Object.keys(tokens) as (keyof typeof tokens)[]) {
    const color = chromeColor(read("--cs-" + tokens[key]));
    if (color === undefined || color > 0xffffff) return;
    theme[key] = color;
  }
  return theme;
}

export function workspacePet(config: AppState["pixelPetConfig"], visible: boolean): WorkspaceControls["pet"] {
  const rows = getPetSpriteFrame("idle", 0, config);
  const width = rows[0]?.length ?? 0;
  if (!width || width > 64 || rows.length > 64 ||
      rows.some((row) => row.length !== width || /[^\x20-\x7e]/.test(row))) return;
  const palette: Record<string, number> = {};
  for (const key of new Set(rows.join(""))) {
    if (key === "." || !config.palette[key]) continue;
    const color = chromeColor(config.palette[key]);
    if (color === undefined || color > 0xffffff) return;
    palette[key] = color;
  }
  if (Object.keys(palette).length) return { visible, rows, palette };
}

// 只检查容器是否仍采用固定布局。按钮的排列、命中范围和缩放由宿主计算。
export function acceptsWorkspaceControls(
  kind: WorkspaceRegionKind, [x, y, w, h]: number[], width: number, height: number, scale: number,
): boolean {
  if (!Number.isFinite(scale) || scale < 0.5 || scale > 6 || width < 600 * scale || height < 320 * scale) return false;
  const near = (a: number, b: number) => Math.abs(a - Math.round(b)) <= 1;
  if (kind === "Title") return x === 0 && y === 0 && w === width && near(h, 40 * scale);
  if (kind === "Rail") return x === 0 && near(y, 40 * scale) && near(w, 48 * scale) && h >= 240 * scale;
  if (kind === "Status") return x === 0 && w === width && y + h === height && near(h, 28 * scale);
  return false;
}
