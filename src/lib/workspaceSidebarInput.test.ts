import { expect, it, vi } from "vitest";
import { sidebarSources, type SidebarList } from "./workspaceRows";
import { SidebarRouter, type SidebarEvent, type SidebarDrag } from "./workspaceSidebarInput";

function setup() {
  const router = new SidebarRouter();
  const viewport = { scrollTop: 10, scrollHeight: 2500, clientHeight: 500 };
  const element = { isConnected: true, closest: () => viewport } as unknown as HTMLElement;
  const keys = ["A", "B", "C", "D"];
  const action = vi.fn<() => void | SidebarDrag>();
  const setHover = vi.fn();
  sidebarSources.set(element, {
    id: "files", count: keys.length, rowHeight: 24, keyAt: i => keys[i], action, setHover, read: vi.fn(),
  });
  const collect = (first: number) => {
    const list = { rows: [null, null] } as SidebarList;
    router.bind(element, list, first, 1.5);
    expect(router.publish([list])).toEqual(["files"]);
    return list.input!;
  };
  const input = collect(1);
  const send = (phase: SidebarEvent["phase"], extra?: Partial<SidebarEvent>) => router.receive({
    phase, route: input.route, view: input.view, slot: 1, part: "file", x: 45, y: 150,
    ctrl: false, shift: false, double: false, serial: 1, top: 0, ...extra,
  });
  return { router, action, setHover, viewport, keys, collect, input, send };
}

it("maps the original physical hit to a stable row and rejects stale indices after sorting or scroll", () => {
  const { action, setHover, keys, collect, input, send } = setup();
  send("hover");
  expect(setHover).toHaveBeenCalledWith({ key: "C", index: 2, part: "file" });
  send("click", { ctrl: true });
  expect(action).toHaveBeenCalledWith(2, expect.objectContaining({ clientX: 30, clientY: 100, ctrl: true }));
  expect(collect(1).route).toBe(input.route);
  keys[2] = "changed";
  send("click");
  expect(collect(1).route).not.toBe(input.route);
  send("click");
  const next = collect(2);
  send("click", { route: next.route, slot: 2 });
  expect(action).toHaveBeenCalledTimes(1);
  send("click", { route: next.route, double: true });
  expect(action).toHaveBeenLastCalledWith(3, expect.objectContaining({ double: true }));
});

it("mirrors native scroll once and ignores out of order messages and released targets", () => {
  const { collect, input, router, viewport, send } = setup();
  expect(input).toMatchObject({ top: 15, limit: 3000, ack: 0 });
  send("scroll", { top: 135, serial: 2 });
  send("scroll", { top: 18, serial: 1 });
  expect(viewport.scrollTop).toBe(90);
  expect(collect(2)).toMatchObject({ top: 135, ack: 2, view: input.view });
  router.publish([]);
  send("scroll", { top: 180, serial: 3 });
  expect(viewport.scrollTop).toBe(90);
});

it("delivers a captured drag through the temporary browser fallback and drops once", () => {
  const { router, send, action } = setup();
  const drag = { move: vi.fn(), drop: vi.fn(), cancel: vi.fn() };
  action.mockReturnValue(drag);
  send("drag");
  router.publish([]);
  send("move", { x: 300 });
  expect(drag.move).toHaveBeenCalledWith({ clientX: 200, clientY: 100 });
  send("drop");
  send("drop");
  router.cancel();
  expect(drag.drop).toHaveBeenCalledTimes(1);
  expect(drag.cancel).not.toHaveBeenCalled();
});

it("cancels captured gestures when the application loses focus", () => {
  const { router, send, action } = setup();
  const drag = { move: vi.fn(), drop: vi.fn(), cancel: vi.fn() };
  action.mockReturnValue(drag);
  send("drag");
  router.cancel();
  send("drop");
  expect(drag.drop).not.toHaveBeenCalled();
  expect(drag.cancel).toHaveBeenCalledOnce();
});
