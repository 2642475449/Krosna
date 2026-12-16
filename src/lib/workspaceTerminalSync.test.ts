import { afterEach, expect, it, vi } from "vitest";
import { onWorkspaceTerminalsPresented, syncWorkspaceTerminals } from "./api";
import { TERMINAL_FRAME, workspaceTerminals, type TerminalGrid } from "./workspaceTerminal";
import { connectWorkspaceTerminals } from "./workspaceTerminalSync";

vi.mock("./api", () => ({
  syncWorkspaceTerminals: vi.fn(),
  onWorkspaceTerminalsPresented: vi.fn(),
}));

let abort: AbortController;
afterEach(() => {
  abort?.abort();
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.resetAllMocks();
});

async function setup(measure?: Parameters<typeof connectWorkspaceTerminals>[2]) {
  vi.useFakeTimers();
  const events = Object.assign(new EventTarget(), { setTimeout });
  vi.stubGlobal("window", events);
  vi.stubGlobal("document", new EventTarget());
  vi.stubGlobal("devicePixelRatio", 1);
  vi.stubGlobal("innerWidth", 800);
  vi.stubGlobal("innerHeight", 600);
  vi.stubGlobal("ResizeObserver", class { observe() {} unobserve() {} disconnect() {} });
  vi.stubGlobal("requestAnimationFrame", (fn: () => void) => setTimeout(fn, 16));
  vi.stubGlobal("cancelAnimationFrame", clearTimeout);
  const grid: TerminalGrid = {
    rect: [0, 0, 800, 600], rows: [[]], cols: 80, font: 14, foreground: 255, background: 0xffffffff,
    alternate: false, selected: false, scrolled: false,
  };
  const host = { matches: () => true, isConnected: true,
    getBoundingClientRect: () => ({ width: 800, height: 600, left: 0, top: 0, right: 800, bottom: 600 }),
  } as unknown as HTMLElement;
  const source = { read: () => grid, present: vi.fn() };
  workspaceTerminals.set(host, source);
  const shell = { querySelectorAll: () => [host], querySelector: () => null } as unknown as HTMLElement;
  const sync = vi.mocked(syncWorkspaceTerminals).mockResolvedValue(true);
  vi.mocked(onWorkspaceTerminalsPresented).mockResolvedValue(vi.fn());
  abort = new AbortController();
  const layout = connectWorkspaceTerminals(shell, abort.signal, measure);
  const ack = vi.mocked(onWorkspaceTerminalsPresented).mock.calls[0][0];
  const flush = () => vi.advanceTimersByTimeAsync(20);
  layout(false, []);
  await flush();
  return { events, grid, host, source, layout, sync, ack, flush };
}

it("uses the same physical client as the workspace chrome after maximizing at 150%", async () => {
  const { sync } = await setup(() => ({ width: 3120, height: 2008, right: 2080, bottom: 2008 / 1.5, synced: true }));
  expect(sync.mock.calls.at(-1)?.[0]).toMatchObject({ width: 3120, height: 2008 });
});

it("accepts an earlier presented frame while newer text streams in the same layout", async () => {
  const { events, grid, source, sync, ack, flush } = await setup();
  expect(source.present).not.toHaveBeenCalled();
  grid.selected = true;
  events.dispatchEvent(new Event(TERMINAL_FRAME));
  events.dispatchEvent(new Event(TERMINAL_FRAME));
  await flush();
  expect(sync).toHaveBeenCalledTimes(2);
  ack(1);
  expect(source.present).toHaveBeenCalledWith(true);
  grid.rect = [0, 0, 600, 400];
  events.dispatchEvent(new Event(TERMINAL_FRAME));
  await flush();
  ack(2);
  expect(source.present).toHaveBeenLastCalledWith(false);
  ack(3);
  expect(source.present).toHaveBeenLastCalledWith(true);
});

it("returns drawing to xterm when occluded and ignores stale acknowledgements on tab replacement", async () => {
  const { host, source, layout, sync, ack, flush } = await setup();
  ack(1);
  const replacement = { ...source, present: vi.fn() };
  workspaceTerminals.set(host, replacement);
  layout(false, []);
  await flush();
  ack(1);
  expect(source.present).toHaveBeenLastCalledWith(false);
  expect(replacement.present).not.toHaveBeenCalled();
  ack(2);
  expect(replacement.present).toHaveBeenCalledWith(true);
  layout(false, [host.getBoundingClientRect()]);
  await flush();
  expect(sync.mock.calls.at(-1)?.[0].grids).toHaveLength(0);
  expect(replacement.present).toHaveBeenLastCalledWith(false);
});

it("releases the native surface on timeout and teardown", async () => {
  const { source, sync, ack } = await setup();
  await vi.advanceTimersByTimeAsync(1900);
  ack(1);
  expect(source.present).toHaveBeenLastCalledWith(false);
  expect(sync.mock.calls.at(-1)?.[0].grids).toHaveLength(0);
  abort.abort();
  await vi.advanceTimersByTimeAsync(1500);
  expect(sync).toHaveBeenCalledTimes(2);
});
