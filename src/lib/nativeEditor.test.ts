// @vitest-environment happy-dom
import { beforeEach, expect, it, vi } from "vitest";
import { invoke } from "@tauri-apps/api/core";
import { createNativeEditorSession, nativeEditorConfig } from "./nativeEditor";

vi.mock("@tauri-apps/api/core", () => ({ invoke: vi.fn() }));
const ipc = vi.mocked(invoke);
const bounds = { x: 20, y: 30, width: 600, height: 500, visible: true };
const frame = {
  active: true, bounds, focusOnReveal: true,
  config: { ...nativeEditorConfig(14, 1, { getPropertyValue: () => "" }), locale: "zh-CN", recovery: true },
};
const onReady = vi.fn();
const onError = vi.fn();
const session = () => createNativeEditorSession("D:/project", "test.ts", onReady, onError);
const settle = () => new Promise<void>((resolve) => setTimeout(resolve, 0));
beforeEach(() => {
  vi.clearAllMocks();
  ipc.mockReset().mockResolvedValue(undefined);
});

it("passes theme colors in renderer order and validates the initial position", () => {
  const settings = nativeEditorConfig(15, -3, { getPropertyValue: key =>
    key === "--cs-bg-card-solid" ? "#132030" : key === "--cs-code-comment" ? "#abcdef" : "" });
  expect(settings).toMatchObject({ dark: true, font_size: 15, line: 1 });
  expect(settings.colors).toHaveLength(12);
  expect(settings.colors[6]).toBe(0xabcdef);
  expect(settings.colors[7]).toBe(0x132030);
});

it("opens only active panes, sends no file content, and detaches once", async () => {
  const editor = session();
  editor.update({ ...frame, active: false });
  await settle();
  expect(ipc).not.toHaveBeenCalled();
  editor.update(frame);
  await settle();
  const viewId = (ipc.mock.calls[0][1] as { viewId: string }).viewId;
  expect(viewId).toBeTruthy();
  expect(ipc.mock.calls).toEqual([
    ["attach_native_editor", {
      viewId, projectPath: "D:/project", path: "test.ts", config: frame.config,
      bounds: { ...bounds, visible: false },
    }],
    ["update_native_editor", { viewId, bounds }],
  ]);
  expect(onReady).toHaveBeenCalledTimes(1);
  editor.update(frame);
  await settle();
  expect(ipc).toHaveBeenCalledTimes(2);
  editor.dispose();
  editor.dispose();
  await settle();
  expect(ipc).toHaveBeenLastCalledWith("detach_native_editor", { viewId });
  expect(ipc).toHaveBeenCalledTimes(3);
});

it("never flashes a stale window on late attachment, and defers reveals until visible", async () => {
  let finish!: () => void;
  ipc.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
  const editor = session();
  const target = { ...frame, reveal: { requestId: "jump", lineNumber: 1800 } };
  editor.update(target);
  await settle();
  editor.update({ ...target, active: false, bounds: { ...bounds, visible: false } });
  finish();
  await settle();
  expect(ipc).toHaveBeenCalledTimes(1);
  editor.update(target);
  await settle();
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds, line: 1800, focus: true,
  });
  editor.update({ ...target, bounds: { ...bounds, width: 950 } });
  await settle();
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), bounds: { ...bounds, width: 950 },
  });
  editor.dispose();
  await settle();
});

it("coalesces resize commands without losing configuration or navigation updates", async () => {
  const editor = session();
  editor.update(frame);
  await settle();
  let finish!: () => void;
  ipc.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
  editor.update({ ...frame, bounds: { ...bounds, width: 700 } });
  await settle();
  editor.update({ ...frame, bounds: { ...bounds, width: 800 } });
  editor.update({
    ...frame, bounds: { ...bounds, width: 900 }, config: { ...frame.config, font_size: 16 },
    focusOnReveal: false, reveal: { requestId: "target", lineNumber: 3 },
  });
  await settle();
  expect(ipc).toHaveBeenCalledTimes(3);
  finish();
  await settle();
  expect(ipc).toHaveBeenCalledTimes(4);
  expect(ipc).toHaveBeenLastCalledWith("update_native_editor", {
    viewId: expect.any(String), config: { ...frame.config, font_size: 16 }, line: 3,
    bounds: { ...bounds, width: 900 },
  });
  editor.dispose();
  await settle();
});

it("detaches after startup finishes when unmounted during initialization", async () => {
  let finish!: () => void;
  ipc.mockReturnValueOnce(new Promise<void>((resolve) => { finish = resolve; }));
  const editor = session();
  editor.update(frame);
  await settle();
  editor.dispose();
  expect(ipc).toHaveBeenCalledTimes(1);
  finish();
  await settle();
  expect(ipc).toHaveBeenCalledTimes(2);
  expect(ipc).toHaveBeenLastCalledWith("detach_native_editor", { viewId: expect.any(String) });
  expect(onReady).not.toHaveBeenCalled();
  expect(onError).not.toHaveBeenCalled();
});

it("reports an attachment failure, releases the attempted view and stops retrying", async () => {
  ipc.mockRejectedValueOnce(new Error("invalid UTF-8"));
  const editor = session();
  editor.update(frame);
  await settle();
  editor.update(frame);
  await settle();
  expect(onReady).not.toHaveBeenCalled();
  expect(onError).toHaveBeenCalledWith("invalid UTF-8");
  expect(ipc).toHaveBeenCalledTimes(2);
  expect(ipc).toHaveBeenLastCalledWith("detach_native_editor", { viewId: expect.any(String) });
});
