import { createElement, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { beforeEach, expect, it, vi } from "vitest";
import { useAppStore } from "@/store";
import { useQuickCommandUsageStore } from "@/store/slices/quickCommandUsage";
import type { TerminalQuickCommand } from "@/types";
import { QuickCommandsButton } from "./QuickCommandsButton";

vi.mock("@/store", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/store")>();
  return { ...actual, useAppStore: Object.assign(
    <T>(selector: (state: ReturnType<typeof actual.useAppStore.getState>) => T) => selector(actual.useAppStore.getState()),
    actual.useAppStore,
  ) };
});
vi.mock("@/store/slices/quickCommandUsage", async (importOriginal) => {
  const actual = await importOriginal<typeof import("@/store/slices/quickCommandUsage")>();
  return { ...actual, useQuickCommandUsageStore: Object.assign(
    <T>(selector: (state: ReturnType<typeof actual.useQuickCommandUsageStore.getState>) => T) => selector(actual.useQuickCommandUsageStore.getState()),
    actual.useQuickCommandUsageStore,
  ) };
});
// 将 Popover 内容直接渲染到静态结果，用 node 环境验证按钮和列表使用同一排序。
vi.mock("antd", async (importOriginal) => ({
  ...await importOriginal<typeof import("antd")>(),
  Popover: ({ children, content }: { children: ReactNode; content: ReactNode }) => createElement("div", null, children, content),
}));
vi.mock("./QuickCommandDialog", () => ({ QuickCommandDialog: () => null }));

const path = "E:/project";
const preview: TerminalQuickCommand = {
  id: "preview", label: "Preview command", command: "pnpm tauri dev", action: "terminal-command", appendEnter: true,
  scope: { type: "repository", repositoryId: path },
};
const build: TerminalQuickCommand = { ...preview, id: "build", label: "Build command", command: "pnpm tauri build" };

beforeEach(() => {
  useAppStore.setState(useAppStore.getInitialState(), true);
  useAppStore.getState().setCurrentProject({ path, name: "Project" });
  useAppStore.getState().setTerminalQuickCommands([preview, build]);
  useQuickCommandUsageStore.setState({ usageByProject: {}, selectedByProject: {} });
});

it("renders a two-segment control with a left dropdown selector and a right triangle launch button", () => {
  const markup = renderToStaticMarkup(createElement(QuickCommandsButton));
  const selectIndex = markup.indexOf("quick-command-trigger-select");
  const runIndex = markup.indexOf("quick-command-trigger-run");
  expect(selectIndex).toBeGreaterThan(-1);
  expect(runIndex).toBeGreaterThan(selectIndex);
  expect(markup).toContain("quick-command-trigger-chevron");
  expect(markup).toContain("quick-command-trigger-play-icon");
  expect(markup).toContain('aria-haspopup="listbox"');
});

it("shows the last used command as both the default selected command and the first menu item", () => {
  useQuickCommandUsageStore.getState().setProjectUsage(path, { preview: 100, build: 200 });
  const markup = renderToStaticMarkup(createElement(QuickCommandsButton));
  const [trigger, ...items] = markup.split("data-qc-item=");
  expect(trigger).toContain(build.label);
  expect(trigger).not.toContain(preview.label);
  expect(items[0]).toContain(build.label);
  expect(items[0]).toContain('data-active="true"');
  expect(items[1]).toContain(preview.label);
  expect(items[1]).toContain('data-active="false"');
});

it("uses the explicitly selected command per project without altering menu recency order", () => {
  useQuickCommandUsageStore.getState().setProjectUsage(path, { preview: 100, build: 200 });
  useQuickCommandUsageStore.getState().setSelectedCommand(path, preview.id);
  const markup = renderToStaticMarkup(createElement(QuickCommandsButton));
  const [trigger, ...items] = markup.split("data-qc-item=");
  expect(trigger).toContain(preview.label);
  expect(trigger).not.toContain(build.label);
  expect(items[0]).toContain(build.label);
  expect(items[0]).toContain('data-active="false"');
  expect(items[1]).toContain(preview.label);
  expect(items[1]).toContain('data-active="true"');
});

it("falls back to the first available command after the selected or most recent one is deleted", () => {
  useQuickCommandUsageStore.getState().setProjectUsage(path, { preview: 100, build: 200 });
  useQuickCommandUsageStore.getState().setSelectedCommand(path, build.id);
  useAppStore.getState().setTerminalQuickCommands([preview]);
  const markup = renderToStaticMarkup(createElement(QuickCommandsButton));
  expect(markup).toContain(preview.label);
  expect(markup).not.toContain(build.label);
});

it("uses each project's own history and selection and preserves configuration order without history", () => {
  useQuickCommandUsageStore.getState().setProjectUsage("E:/other", { build: 300 });
  useQuickCommandUsageStore.getState().setSelectedCommand("E:/other", build.id);
  const markup = renderToStaticMarkup(createElement(QuickCommandsButton));
  const [trigger, ...items] = markup.split("data-qc-item=");
  expect(trigger).toContain(preview.label);
  expect(trigger).not.toContain(build.label);
  expect(items[0]).toContain(preview.label);
});
