import { expect, it, vi } from "vitest";
import { gitWidgets } from "./workspaceGit";
import { collectScene } from "./workspaceScene";
import { sidebarSources, type SidebarCapture } from "./workspaceRows";

vi.mock("./workspaceIcon", () => ({
  sceneIcon: (el: Element) => el.localName === "svg" ? "<svg/>" : "data:image/png;base64,AAAA",
}));

const box = (x: number, y: number, w: number, h: number) => ({ left: x, top: y, right: x + w, bottom: y + h });
type Box = ReturnType<typeof box>;
type Style = Partial<CSSStyleDeclaration>;

// Node 测试只提供几何、计算样式和测量接口，避免依赖浏览器布局引擎。
function element(name: string, b: Box, css: Style = {}, children: unknown[] = [], before?: Style) {
  return {
    localName: name, nodeType: 1, getBoundingClientRect: () => b,
    css: { display: "block", color: "rgb(17, 34, 51)", opacity: "1", fontSize: "12px", ...css },
    childNodes: children, before, scrollLeft: 0, scrollTop: 0,
  };
}
function text(value: string, b: Box) {
  return { nodeType: 3, nodeValue: value, data: value, length: value.length, b };
}
function scene(el: ReturnType<typeof element>, scale = 1, native = false, sidebar?: SidebarCapture) {
  const ownerDocument = {
    defaultView: {
      innerWidth: 1024, innerHeight: 768,
      getComputedStyle: (node: typeof el, pseudo?: string) =>
        !pseudo ? node.css : pseudo === "::before" ? node.before || {} : {},
    },
    createRange: () => {
      let b: Box;
      return {
        selectNodeContents: (node: ReturnType<typeof text>) => { b = node.b; },
        getClientRects: () => [b],
      };
    },
    createElement: () => ({ getContext: () => ({ measureText: (s: string) => ({ width: Array.from(s).length * 8 }) }) }),
  };
  return collectScene({ ...el, ownerDocument } as unknown as HTMLElement, scale, native, sidebar);
}

it("reads only visible session data without measuring or serializing the row subtree", () => {
  const icon = { ...element("svg", box(0, 0, 16, 16)), getBoundingClientRect: vi.fn(() => box(0, 0, 16, 16)) };
  const group = {
    ...element("div", box(0, -960, 200, 48000), { getPropertyValue: () => "#123" }, [icon]),
    querySelectorAll: () => [], querySelector: () => null, matches: () => false,
  };
  const read = vi.fn((i: number) => ({
    kind: "session" as const, name: "task-" + i, active: false, agent: "codex", time: "5m",
  }));
  sidebarSources.set(group as unknown as Element, { id: "group", count: 1000, rowHeight: 48, read });
  const root = element("aside", box(0, 0, 200, 96), { overflowY: "auto" }, [group]);
  const capture: SidebarCapture = { ids: [], lists: [] };
  expect(scene(root, 1.25, false, capture)).toEqual([]);
  expect(capture.ids).toEqual(["group"]);
  expect(capture.lists[0].rows.map((row) => row?.name)).toEqual(["task-20", "task-21"]);
  expect(read).toHaveBeenCalledTimes(2);
  expect(icon.getBoundingClientRect).not.toHaveBeenCalled();
});

it("never reads button geometry or serializes icons once a native group takes over", () => {
  const child = {
    ...element("button", box(4, 48, 40, 40), { backgroundColor: "#112233" }),
    hasAttribute: (key: string) => key === "data-gpui-control",
    getBoundingClientRect: vi.fn(() => box(4, 48, 40, 40)),
  };
  const root = element("aside", box(0, 40, 48, 500), {}, [child]);
  expect(scene(root, 1, true)).toEqual([]);
  expect(child.getBoundingClientRect).not.toHaveBeenCalled();
  expect(scene(root)).toHaveLength(1);
  expect(child.getBoundingClientRect).toHaveBeenCalled();
});

it("uses viewport coordinates and rounds common edges once at fractional DPI", () => {
  const root = element("header", box(11, 5, 120, 40), { backgroundColor: "rgb(250, 240, 210)" }, [
    element("button", box(11, 5, 21, 40), { backgroundColor: "color(srgb 1 0.5 0 / 0.8)", opacity: "0.5", borderTopLeftRadius: "50%" }),
    element("button", box(32, 5, 99, 40), { backgroundColor: "#fffa", borderRightWidth: "1px", borderRightColor: "#ff0000" }),
  ]);
  const items = scene(root, 1.25);
  expect(items).toHaveLength(4);
  expect(items[0]).toMatchObject({ rect: [14, 6, 150, 50], color: 0xfaf0d2ff });
  expect(items[1]).toMatchObject({ rect: [14, 6, 26, 50], color: 0xff800066, radius: 13 });
  expect(items[2]).toMatchObject({ rect: [40, 6, 124, 50], color: 0xffffffaa });
  expect(items[3]).toMatchObject({ rect: [163, 6, 1, 50], color: 0xff0000ff });
  expect(scene(root, NaN)).toEqual([]);
});

it("clips scrolled content without shifting the original text or icon", () => {
  const bounds = box(24, 40, 70, 40);
  const items = scene(element("aside", bounds, { opacity: "0.5", overflowY: "auto" }, [
    element("div", box(24, 34, 70, 20), { fontStyle: "italic", fontWeight: "500", color: "rgba(10, 20, 30, 0.5)" }, [
      text("开发🙂", box(33, 34, 40, 18)),
    ]),
    element("svg", box(60, 72, 16, 16)),
    element("img", box(43, 72, 16, 16)),
    element("span", bounds, { visibility: "hidden" }, [text("hidden", bounds)]),
    element("div", bounds, { opacity: "0" }, [element("img", bounds)]),
    element("svg", box(24, 110, 20, 16)),
  ]), 2);
  expect(items).toHaveLength(3);
  expect(items[0]).toMatchObject({
    text: "开发🙂", rect: [66, 68, 80, 36], clip: [48, 80, 140, 80],
    font: 24, italic: true, weight: 500, color: 0x0a141e40,
  });
  expect(items[1]).toMatchObject({ icon: "<svg/>", rect: [120, 144, 32, 32], color: 0x11223380 });
  expect(items[2].icon).toMatch(/^data:image\/png/);
});

it("orders the selected tab background, clipped title and positive z-index marker", () => {
  const b = box(80, 44, 80, 36);
  const items = scene(element("div", b, { backgroundColor: "#333" }, [
    element("span", box(84, 50, 32, 20), { overflowX: "hidden", textOverflow: "ellipsis" },
      [text("A🙂B.long.txt", Object.create(box(84, 52, 92, 16)) as Box)]),
  ], {
    content: '""', position: "absolute", zIndex: "1", left: "0px", top: "0px", right: "0px",
    width: "auto", height: "2px", backgroundColor: "rgb(0 170 255 / 92%)",
  }));
  expect(items).toHaveLength(3);
  expect(items[0].color).toBe(0x333333ff);
  expect(items[1]).toMatchObject({ text: "A🙂B…", rect: [84, 52, 32, 16] });
  expect(items[2]).toMatchObject({ color: 0x00aaffeb, rect: [80, 44, 80, 2] });
});

it("never serializes password content, hidden inputs or option lists", () => {
  const b = box(8, 8, 160, 28);
  const password = { ...element("input", b), type: "password", value: "安全🙂" };
  const select = { ...element("select", b, {}, [text("other", b)]), selectedOptions: [{ text: "选中项" }] };
  const items = scene(element("div", b, {}, [password, select]));
  expect(items.map(item => item.text)).toEqual(["•••", "选中项"]);
});

it("keeps concentric rounded rail badges and scroll thumb positions", () => {
  const b = box(12, 8, 28, 96);
  const root = {
    ...element("nav", b, { overflowY: "auto", scrollbarWidth: "thin", scrollbarColor: "rgba(40, 50, 60, 0.4) transparent" }, [
      element("button", box(12, 8, 18, 18), {
        backgroundColor: "#2244aa", borderTopLeftRadius: "50%",
        borderLeftWidth: "2px", borderRightWidth: "2px", borderBottomWidth: "2px", borderTopWidth: "2px",
        borderLeftColor: "#eee", borderRightColor: "#eee", borderTopColor: "#eee", borderBottomColor: "#eee",
      }),
    ]),
    clientHeight: 96, scrollHeight: 192, scrollTop: 48,
  };
  const items = scene(root);
  expect(items[1]).toMatchObject({ color: 0xeeeeeeff, radius: 9 });
  expect(items[2]).toMatchObject({ rect: [14, 10, 14, 14], radius: 7 });
  expect(items[3]).toMatchObject({ color: 0x28323c66, rect: [34, 32, 5, 48] });
});

it("applies SVG root opacity only once and retains explicitly colored graphics", () => {
  const b = box(7, 9, 24, 24);
  const items = scene(element("span", b, { opacity: "0.5" }, [
    element("svg", b, { color: "transparent", opacity: "0.5" }),
    element("img", b, { color: "transparent", opacity: "0.5" }),
  ]));
  expect(items.map(i => i.color & 255)).toEqual([128, 64]);
});

it("skips the individual Git glyphs and stats even for partially clipped rows", () => {
  const child = { ...element("span", box(0, 0, 16, 16)), getBoundingClientRect: vi.fn() };
  const group = {
    ...element("div", box(6, -65, 240, 2800), { getPropertyValue: () => "#123" }, [child]),
    querySelector: () => ({ dataset: { gpuiIndex: "3" } }), matches: () => false,
  };
  const read = vi.fn((index: number) => ({
    kind: "git" as const, name: "change-" + index, parent: "src", icon: "", tint: 1,
    selected: false, change: "M", added: "+3", disabled: false, staged: false,
  }));
  sidebarSources.set(group as unknown as Element, { id: "git", count: 100, rowHeight: 28, read });
  const capture: SidebarCapture = { ids: [], lists: [] };
  expect(scene(element("aside", box(0, 0, 252, 52), { overflowY: "auto" }, [group]), 1.5, false, capture)).toEqual([]);
  expect(child.getBoundingClientRect).not.toHaveBeenCalled();
  expect(read.mock.calls.map(([index]) => index)).toEqual([2, 3, 4]);
  expect(capture.lists[0]).toMatchObject({ rowHeight: 28, hovered: 1, origin: [9, -13], clip: [9, 0, 360, 78] });
});

it("reports Git widgets with one clipped box and skips the full action subtree", () => {
  const icon = { ...element("svg", box(0, 0, 16, 16)), getBoundingClientRect: vi.fn() };
  const widget = {
    ...element("div", box(0, 6, 240, 32), { getPropertyValue: () => "#123" }, [icon]),
    matches: (selector: string) => selector === ":hover",
  };
  gitWidgets.set(widget as unknown as Element, {
    id: "actions", read: () => ({
      kind: "actions", name: "commit", action: "commit", ready: true, menu: true, loading: false,
    }),
  });
  const capture: SidebarCapture = { ids: [], lists: [] };
  expect(scene(element("aside", box(10, 0, 220, 80), { overflowX: "hidden" }, [widget]), 1.5, false, capture)).toEqual([]);
  expect(icon.getBoundingClientRect).not.toHaveBeenCalled();
  expect(capture.ids).toEqual(["actions"]);
  expect(capture.widgets).toMatchObject([{
    rect: [0, 9, 360, 48], clip: [15, 9, 330, 48], scaleMilli: 1500, hovered: true,
    widget: { kind: "actions", ready: true },
  }]);
});
