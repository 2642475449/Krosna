import { expect, it, vi } from "vitest";
import { DEFAULT_PIXEL_PET_CONFIG } from "./pixelPetConfig";
import { acceptsWorkspaceControls, activateWorkspaceControl, workspacePet, workspaceTheme } from "./workspaceControls";
import { useWorkspaceChromeStore } from "@/store/slices/workspaceChrome";

function state(): Parameters<typeof activateWorkspaceControl>[0] {
  return {
    activeSidebarSection: "sessions", sidebarCollapsed: false, activeSessionId: null, tabsById: {},
    setActiveSidebarSection: vi.fn(), setSidebarCollapsed: vi.fn(), closeTab: vi.fn(), togglePixelPetVisible: vi.fn(),
  };
}

it("toggles the selected section and expands a newly selected section", () => {
  const s = state();
  activateWorkspaceControl(s, "sessions");
  expect(s.setSidebarCollapsed).toHaveBeenCalledWith(true);
  expect(s.setActiveSidebarSection).not.toHaveBeenCalled();
  s.sidebarCollapsed = true;
  activateWorkspaceControl(s, "git");
  expect(s.setActiveSidebarSection).toHaveBeenCalledWith("git");
  expect(s.setSidebarCollapsed).toHaveBeenLastCalledWith(false);
});

it("leaves the settings tab when activating navigation but keeps it when toggling the pet", () => {
  const s = state();
  s.activeSessionId = "__settings__";
  s.tabsById.__settings__ = {
    id: "__settings__", title: "", kind: "settings", resourceId: "", closable: true, pinned: false,
    dirty: false, preview: false, createdAt: 1, lastActivatedAt: 1,
  };
  activateWorkspaceControl(s, "pet");
  expect(s.togglePixelPetVisible).toHaveBeenCalledOnce();
  expect(s.closeTab).not.toHaveBeenCalled();
  activateWorkspaceControl(s, "project");
  expect(s.closeTab).toHaveBeenCalledWith("__settings__");
  expect(s.setActiveSidebarSection).toHaveBeenCalledWith("project");
});

it("only accepts visible fixed containers at the expected scaled edges", () => {
  const fixed = (kind: "Title" | "Rail" | "Status" | "Tabs", rect: number[]) =>
    acceptsWorkspaceControls(kind, rect, 1280, 875, 1.25);
  expect(fixed("Title", [0, 0, 1280, 50])).toBe(true);
  expect(fixed("Rail", [0, 50, 60, 790])).toBe(true);
  expect(fixed("Status", [0, 840, 1280, 35])).toBe(true);
  expect(fixed("Title", [0, 0, 1200, 50])).toBe(false);
  expect(fixed("Status", [0, 820, 1280, 35])).toBe(false);
  expect(fixed("Rail", [0, 50, 60, 200])).toBe(false);
  expect(fixed("Tabs", [0, 0, 1280, 50])).toBe(false);
  expect(acceptsWorkspaceControls("Title", [0, 0, 450, 40], 450, 500, 1)).toBe(false);
});

it("uses paired theme colors and leaves unknown colors and unsupported sprites to the web view", () => {
  expect(workspaceTheme((key) => key === "--cs-text-on-primary" ? "#eee" : "#123"))
    .toMatchObject({ accent: 0x112233, onAccent: 0xeeeeee });
  expect(workspaceTheme((key) => key === "--cs-bg-active" ? "" : "#fff")).toBeUndefined();
  const config = DEFAULT_PIXEL_PET_CONFIG;
  const pet = workspacePet(config, false);
  expect(pet?.visible).toBe(false);
  expect(pet?.rows.length).toBeGreaterThan(0);
  expect(workspacePet({ ...config, palette: {} }, true)).toBeUndefined();
});

it("returns icon and tooltip ownership on fallback without persisting presentation state", () => {
  const store = useWorkspaceChromeStore;
  const theme = workspaceTheme(() => "#123");
  if (!theme) throw new Error("theme");
  store.getState().setPresented({ scaleMilli: 1000, theme, maximized: false, rail: { active: "git", changes: 0 } });
  store.getState().setTooltip("git");
  expect(store.getState()).toMatchObject({ title: true, rail: true, pet: false, tooltip: "git" });
  store.getState().setPresented({ scaleMilli: 1000, theme, maximized: true }, true);
  expect(store.getState()).toMatchObject({ title: true, rail: false, tooltip: null });
  store.getState().setPresented({ scaleMilli: 1000, theme, rail: { active: "project", changes: 0 } }, true);
  expect(store.getState()).toMatchObject({ title: false, rail: false });
  store.getState().setPresented(null);
  expect(store.getState()).toMatchObject({ title: false, rail: false, pet: false, tooltip: null });
});
