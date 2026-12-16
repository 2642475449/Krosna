import { expect, it, vi } from "vitest";
import { sidebarList, sidebarPalette, visibleRows, type RowSource } from "./workspaceRows";
import { getFileVisual } from "./fileIcon";

const box = { left: 12, top: -465, right: 260, bottom: 12000 };
const clip = { left: 16, right: 249, top: 40, bottom: 193 };
const theme = sidebarPalette({ getPropertyValue: (key: string) =>
  key.endsWith("radius-overlay") ? "8px" : "#abc" } as CSSStyleDeclaration);
const session: RowSource = {
  count: 10_000, rowHeight: 48,
  read: (index) => ({ kind: "session", name: "会话 " + index, active: false, agent: "codex", time: "刚刚" }),
};

it("computes a bounded virtual window for partially visible, hidden and overscanned groups", () => {
  expect(visibleRows(500, 48, 144, 48)).toEqual({ start: 1, end: 3 });
  expect(visibleRows(500, 49, 145, 48, 1)).toEqual({ start: 0, end: 5 });
  expect(visibleRows(10, 800, 900, 48)).toEqual({ start: 10, end: 10 });
  expect(visibleRows(10, -100, 0, 48)).toEqual({ start: 0, end: 0 });
});

it("reads only on-screen session records and leaves the hovered action row in place", () => {
  const read = vi.fn(session.read);
  const list = sidebarList({ ...session, read }, box, clip, 1.25, 1, theme, false, 11, new Set([11]));
  expect(read.mock.calls.map(([i]) => i)).toEqual([10, 12, 13]);
  expect(list?.origin).toEqual([15, 19]);
  expect(list?.clip).toEqual([20, 50, 291, 191]);
  expect(list?.hovered).toBe(1);
  expect(list?.rows[1]).toBeNull();
  expect(list?.rows[3]?.name).toBe("会话 13");
});

it("skips an invisible list and rejects oversize payloads before reading any rows", () => {
  const read = vi.fn(session.read);
  const source = { ...session, read };
  expect(sidebarList(source, box, { ...clip, bottom: 40 }, 1, 1, theme, false, 1, new Set())).toBeUndefined();
  expect(() => sidebarList(source, { ...box, bottom: 50000 }, { ...clip, bottom: 50000 }, 1, 1, theme, false, 1, new Set())).toThrow(RangeError);
  expect(read).not.toHaveBeenCalled();
});

it("uses the same file visual resolver for collapsed folders, open folders, and inherited exclusions", () => {
  const closed = getFileVisual("src", true);
  expect(closed.svg).not.toEqual(getFileVisual("src", true, true).svg);
  expect(getFileVisual("target", true).tone).toBe("excluded");
  expect(getFileVisual("main.rs", false, false, "excluded").tone).toBe("excluded");
  expect(getFileVisual("main.rs").svg).not.toContain("main.rs");
  expect(theme.radius).toBe(8);
  expect(() => sidebarPalette({ getPropertyValue: () => "" } as unknown as CSSStyleDeclaration)).toThrow();
});

it("keeps variable-width tab edges shared at fractional DPI and skips hidden tabs", () => {
  const edges = [-412, -222, -34, 145.25, 258.75, 360, 520];
  const read = vi.fn((i: number) => ({
    kind: "tab" as const, name: String(i), active: false, file: false, dirty: false,
    preview: false, close: false, hot: false,
  }));
  const strip: RowSource = {
    count: edges.length - 1, rowHeight: 36, read,
    column: i => ({ left: edges[i], right: edges[i+1], top: 40, bottom: 76 }),
  };
  const rect = { left: 16, right: 264, top: 40, bottom: 76 };
  const list = sidebarList(strip, rect, rect, 1.25, 1, theme, false, 4, new Set());
  expect(list?.origin).toEqual([20, 50]);
  expect(list?.columns).toEqual([-42, 182, 323, 450]);
  expect(list?.clip).toEqual([20, 50, 310, 45]);
  expect(list?.hovered).toBe(2);
  expect(read.mock.calls.map(([i]) => i)).toEqual([2, 3, 4]);
  expect(() => sidebarList({ ...strip, column: () => undefined }, rect, rect, 1, 1, theme, false, 0, new Set())).toThrow();
});

it("does not walk the entire overflow strip or include a tab ending on the left edge", () => {
  const column = vi.fn((i: number) => ({ left: (i - 9970) * 100, right: (i - 9969) * 100, top: 40, bottom: 76 }));
  const rect = { left: 0, right: 200, top: 40, bottom: 76 };
  const list = sidebarList({ ...session, rowHeight: 36, column }, rect, rect, 1, 1, theme, false, 9969, new Set());
  expect(list?.columns).toEqual([0, 100, 200]);
  expect(list?.hovered).toBeUndefined();
  expect(column.mock.calls.length).toBeLessThan(20);
});
