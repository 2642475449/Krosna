// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { useAppStore } from "@/store";
import { useBottomRunnerStore } from "@/store/slices/bottomRunner";
import type { BottomRunnerTab } from "@/store/types";

vi.mock("antd", () => ({
  Tooltip: ({ children }: { children?: React.ReactNode }) => children ?? null,
  message: { error: vi.fn() },
}));
vi.mock("@/lib/api", () => ({
  setRuntimeRunnerContext: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@/store/slices/bottomRunnerRuntime", () => ({
  closeRunnerTab: vi.fn().mockResolvedValue(undefined),
  rerunRunner: vi.fn().mockResolvedValue(undefined),
  stopRunner: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("./RunnerTerminalView", () => ({
  RunnerTerminalView: ({ tab, visible }: { tab: BottomRunnerTab; visible: boolean }) =>
    createElement("div", { "data-runner-terminal": tab.sessionId, "data-visible": String(visible) }),
}));

import { BottomRunnerPanel } from "./BottomRunnerPanel";

const projectPath = "E:/workspace/runner-layout";
const runnerTab: BottomRunnerTab = {
  id: "tab-preview",
  projectPath,
  commandId: "cmd-preview",
  commandLabel: "预览",
  commandText: "pnpm tauri dev",
  shell: "powershell",
  sessionId: "runner-session-1",
  status: "running",
  exitCode: null,
  startTime: 1000,
  endTime: null,
};

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  useAppStore.setState({
    ...useAppStore.getInitialState(),
    currentProject: { name: "runner-layout", path: projectPath },
  }, true);
  useBottomRunnerStore.getState().reset();
  useBottomRunnerStore.getState().addRunTab(projectPath, runnerTab);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  useBottomRunnerStore.getState().reset();
  useAppStore.setState(useAppStore.getInitialState(), true);
  vi.unstubAllGlobals();
});

it("keeps runner mounted while hiding panel and terminal visibility when workspace is obscured", async () => {
  await act(async () => root.render(createElement(BottomRunnerPanel, { hidden: false })));
  const section = host.querySelector<HTMLElement>(".app-bottom-runner-panel")!;
  const terminal = host.querySelector<HTMLElement>('[data-runner-terminal="runner-session-1"]')!;
  expect(section.dataset.open).toBe("true");
  expect(terminal.dataset.visible).toBe("true");

  await act(async () => root.render(createElement(BottomRunnerPanel, { hidden: true })));
  expect(section.dataset.open).toBe("false");
  expect(host.querySelector<HTMLElement>('[data-runner-terminal="runner-session-1"]')).toBe(terminal);
  expect(terminal.dataset.visible).toBe("false");

  await act(async () => root.render(createElement(BottomRunnerPanel, { hidden: false })));
  expect(section.dataset.open).toBe("true");
  expect(terminal.dataset.visible).toBe("true");
});
