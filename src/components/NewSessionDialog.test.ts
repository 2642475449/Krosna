// @vitest-environment happy-dom
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";

const mocks = vi.hoisted(() => ({
  agent: { id: "grok", name: "Grok Build", command: "grok", installed: true, version: "1.0", checkedAt: 1 },
  store: { agentPermissionDefaults: { grok: { alwaysApprove: true, sandbox: "workspace", permissionMode: "inherit" } }, currentProject: null, sessions: [], defaultAgentId: "grok" },
  copy: vi.fn(), error: vi.fn(), success: vi.fn(), create: vi.fn(),
  cached: vi.fn(), inspect: vi.fn(), grokUsage: vi.fn(),
}));

vi.mock("@/store", () => ({ useAppStore: Object.assign(
  (selector: (state: typeof mocks.store) => unknown) => selector(mocks.store),
  { getState: () => mocks.store },
) }));
vi.mock("@/lib/api", () => ({
  getCachedAgentClis: mocks.cached,
  inspectAgentClis: mocks.inspect,
  getClaudeEffortInfo: async () => null,
  getGrokUsage: mocks.grokUsage,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: translate }) }));
function translate(key: string) { return key; }
vi.mock("@/lib/settingsNavigation", () => ({ openSettingsPage: vi.fn() }));
vi.mock("antd", () => ({
  Modal: ({ children, open }: { children: ReactNode; open: boolean }) => open ? createElement("div", null, children) : null,
  Tooltip: ({ children }: { children: ReactNode }) => children,
  Input: () => null,
  Spin: () => null,
  Select: ({ options }: { options: { value: string; label: ReactNode }[] }) => createElement("div", null,
    options.map(option => createElement("div", { key: option.value, "data-agent": option.value }, option.label))),
  Button: ({ children, onClick, disabled }: { children: ReactNode; onClick: () => void; disabled: boolean }) => createElement("button", { onClick, disabled }, children),
  message: { error: mocks.error, success: mocks.success },
}));

import { NewSessionDialog } from "./NewSessionDialog";

let host: HTMLDivElement;
let root: Root;
async function click(selector: string) {
  const button = host.querySelector<HTMLButtonElement>(selector);
  expect(button).not.toBeNull();
  await act(async () => button!.click());
}
async function selectMode(mode: string) {
  const button = Array.from(host.querySelectorAll<HTMLButtonElement>(".app-launcher-pills button"))
    .find(candidate => candidate.textContent === `newSession.grokPermissionMode${mode}`);
  expect(button).toBeDefined();
  await act(async () => button!.click());
}
beforeEach(async () => {
  (globalThis as Record<string, unknown>).IS_REACT_ACT_ENVIRONMENT = true;
  vi.clearAllMocks();
  mocks.cached.mockReturnValue([mocks.agent]);
  mocks.inspect.mockResolvedValue([mocks.agent]);
  mocks.grokUsage.mockResolvedValue({ status: "ok", quotaWindows: [{ usedPercent: 65 }, { usedPercent: 20 }] });
  vi.spyOn(console, "error").mockImplementation(() => {});
  Object.defineProperty(navigator, "clipboard", { configurable: true, value: { writeText: mocks.copy } });
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
  await act(async () => root.render(createElement(NewSessionDialog, { open: true, creating: false, onCancel: vi.fn(), onCreate: mocks.create })));
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.restoreAllMocks();
});

it("shows Grok's tightest remaining quota in the launcher", () => {
  expect(mocks.grokUsage).toHaveBeenCalled();
  expect(host.querySelector('[data-agent="grok"]')?.textContent).toContain("35%");
});

it.each([
  { status: "ok", quotaWindows: [{ usedPercent: 100 }], expected: "0%" },
  { status: "ok", quotaWindows: [], expected: null },
  { status: "unavailable", quotaWindows: [{ usedPercent: 65 }], expected: null },
  { status: "error", quotaWindows: [{ usedPercent: 65 }], expected: null },
])("handles Grok quota response $status / $expected without inventing a balance", async ({ expected, ...usage }) => {
  mocks.grokUsage.mockResolvedValue(usage);
  await act(async () => root.render(createElement(NewSessionDialog, { open: false, creating: false, onCancel: vi.fn(), onCreate: mocks.create })));
  await act(async () => root.render(createElement(NewSessionDialog, { open: true, creating: false, onCancel: vi.fn(), onCreate: mocks.create })));
  const text = host.querySelector('[data-agent="grok"]')?.textContent;
  if (expected) expect(text).toContain(expected);
  else expect(text).not.toContain("%");
});

it("updates Grok approval status and command for a per-session override without changing defaults", async () => {
  expect(host.querySelector(".app-launcher-permission")?.getAttribute("data-yolo")).toBe("true");
  await selectMode("Plan");
  expect(host.querySelector(".app-launcher-permission")?.getAttribute("data-yolo")).toBe("false");
  expect(host.querySelector("code")?.textContent).toContain("grok --permission-mode plan --sandbox workspace");
  expect(mocks.store.agentPermissionDefaults.grok.permissionMode).toBe("inherit");
  await selectMode("Bypass");
  expect(host.querySelector(".app-launcher-permission")?.getAttribute("data-yolo")).toBe("true");
  await selectMode("Inherit");
  expect(host.querySelector("code")?.textContent).toContain("--always-approve");
});

it("offers Grok deny-without-asking and submits the visible launch mode only once", async () => {
  await selectMode("DontAsk");
  expect(host.querySelector("code")?.textContent).toContain("--permission-mode dontAsk");
  const create = Array.from(host.querySelectorAll<HTMLButtonElement>("button")).find(button => button.textContent?.includes("newSession.create"))!;
  await act(async () => { create.click(); create.click(); });
  expect(mocks.create).toHaveBeenCalledTimes(1);
  expect(mocks.create.mock.calls[0][2]).toMatchObject({ permissionMode: "dontAsk", sandbox: "workspace" });
});

it("reports clipboard rejection and allows a later successful retry", async () => {
  mocks.copy.mockRejectedValueOnce(new Error("Clipboard unavailable"));
  await click(".app-launcher-command");
  expect(mocks.error).toHaveBeenCalledWith("newSession.commandCopyFailed");
  expect(mocks.success).not.toHaveBeenCalled();
  mocks.copy.mockResolvedValueOnce(undefined);
  await click(".app-launcher-command");
  expect(mocks.success).toHaveBeenCalledWith("newSession.commandCopied");
});

it("recovers from a CLI inspection failure with an empty cached inspection", async () => {
  mocks.cached.mockReturnValue([]);
  mocks.inspect.mockRejectedValueOnce(new Error("Inspection failed"));
  await act(async () => root.render(createElement(NewSessionDialog, { open: false, creating: false, onCancel: vi.fn(), onCreate: mocks.create })));
  await act(async () => root.render(createElement(NewSessionDialog, { open: true, creating: false, onCancel: vi.fn(), onCreate: mocks.create })));
  expect(host.querySelector('[role="status"]')?.textContent).toBe("newSession.detectionFailed");
  const retry = Array.from(host.querySelectorAll<HTMLButtonElement>("button")).find(button => button.textContent === "common.retry");
  expect(retry).toBeDefined();
  await act(async () => retry!.click());
  expect(mocks.inspect).toHaveBeenLastCalledWith({ forceRefresh: true });
  expect(host.querySelector('[role="status"]')).toBeNull();
  expect(host.querySelector("code")?.textContent).toContain("grok --always-approve");
});
