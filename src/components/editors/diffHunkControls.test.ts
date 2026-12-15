// @vitest-environment happy-dom
import { EditorView, lineNumbers } from "@codemirror/view";
import { MergeView, unifiedMergeView } from "@codemirror/merge";
import { afterEach, expect, it, vi } from "vitest";
import { diffHunkControls } from "./diffHunkControls";

const parent = document.body.appendChild(document.createElement("div"));
const run = vi.fn();
let current: MergeView | EditorView;
function setup(a: string, b: string, side: "a" | "b" | "unified", staged = false) {
  const extensions = [lineNumbers(), diffHunkControls(staged, side, run, key => key)];
  if (side === "unified") {
    current = new EditorView({ doc: b, parent, extensions: [
      extensions, unifiedMergeView({ original: a, mergeControls: false }),
    ] });
    return current;
  }
  current = new MergeView({
    parent, a: { doc: a, extensions: side === "a" ? extensions : [] },
    b: { doc: b, extensions: side === "b" ? extensions : [] },
  });
  return current[side];
}

afterEach(() => {
  current.destroy();
  run.mockClear();
  vi.restoreAllMocks();
  parent.replaceChildren();
});

function mouse(element: Element, type: string) {
  const event = new MouseEvent(type, { clientX: 41, clientY: 75, bubbles: true, cancelable: true });
  element.dispatchEvent(event);
  return event;
}
const button = (view: EditorView, action: string) =>
  view.dom.querySelector<HTMLButtonElement>('.cm-hunk-controls button[data-action="' + action + '"]');

it.each(["a", "b", "unified"] as const)("hovers a %s changed line using the existing gutter", side => {
  const view = setup("1\nold\n2\n", "1\nnew\nsecond\n2\n", side);
  const line = view.dom.querySelector(".cm-changedLine")!;
  const width = view.dom.querySelectorAll(".cm-gutter").length;
  mouse(line, "mousemove");
  expect(view.dom.querySelectorAll(".cm-gutter")).toHaveLength(width);
  expect(button(view, "stage")?.title).toBe("diffTools.stage");
  mouse(button(view, "stage")!, "click");
  expect(run).toHaveBeenCalledWith("stage", [1, 1, 1, 2], 41, 75);
  expect(button(view, "stage")).toBeNull();
  mouse(line, "mousemove");
  mouse(button(view, "revert")!, "click");
  expect(run).toHaveBeenLastCalledWith("revert", [1, 1, 1, 2], 41, 75);
  mouse(line, "mousemove");
  (view.dom.closest(".cm-mergeView") ?? view.scrollDOM).dispatchEvent(new Event("scroll"));
  expect(button(view, "revert")).toBeNull();
});

it("uses the deleted widget's original chunk without hijacking unchanged context menus", () => {
  const view = setup("top\na\nb\ntail\n", "top\ntail\n", "unified");
  const event = mouse(view.dom.querySelector(".cm-deletedChunk del")!, "contextmenu");
  expect(event.defaultPrevented).toBe(true);
  expect(run).toHaveBeenCalledWith("menu", [1, 2, 1, 0], 41, 75);
  expect(mouse(view.dom.querySelectorAll(".cm-line")[1], "contextmenu").defaultPrevented).toBe(false);
  expect(run).toHaveBeenCalledTimes(1);
});

it.each([
  ["", "new", [0, 0, 0, 1]],
  ["before", "", [0, 1, 0, 0]],
  ["a\n", "a\nnew\n", [1, 0, 1, 1]],
  ["a\nb\n", "a\n", [1, 1, 1, 0]],
  ["a\r\nb", "a\r\nc\r\n", [1, 1, 1, 1]],
  ["a\n", "a\n\n", [1, 0, 1, 1]],
  ["a", "a\n", [0, 1, 0, 1]],
] as const)("maps EOF positions for %j to %j", (a, b, range) => {
  const view = setup(a, b, "unified");
  mouse(view.dom.querySelector(".cm-changedLine, .cm-deletedChunk")!, "contextmenu");
  expect(run).toHaveBeenCalledWith("menu", range, 41, 75);
});

function revert(view: EditorView, repeat = false) {
  const event = new KeyboardEvent("keydown", { repeat, key: "z", ctrlKey: true, altKey: true, bubbles: true, cancelable: true });
  view.contentDOM.dispatchEvent(event);
  return event.defaultPrevented;
}

it("reverts only the cursor's chunk, with independently shifted left and right line numbers", () => {
  const view = setup("first\na\nb\nc\nd\nold\n", "new\nextra\na\nb\nc\nd\nnew\n", "b");
  vi.spyOn(view, "coordsAtPos").mockReturnValue(new DOMRect(7, 20, 10, 22));
  view.dispatch({ selection: { anchor: view.state.doc.line(4).from } });
  expect(revert(view)).toBe(false);
  view.dispatch({ selection: { anchor: view.state.doc.line(7).from } });
  expect(revert(view)).toBe(true);
  expect(revert(view, true)).toBe(true);
  expect(run).toHaveBeenCalledExactlyOnceWith("revert", [5, 1, 6, 1], 7, 42);
});

it("permits only unstage and menu on staged changes", () => {
  const view = setup("old", "new", "a", true);
  mouse(view.dom.querySelector(".cm-changedLine")!, "mousemove");
  expect(button(view, "revert")).toBeNull();
  expect(button(view, "stage")).toBeNull();
  expect(revert(view)).toBe(false);
  mouse(button(view, "unstage")!, "click");
  expect(run).toHaveBeenCalledExactlyOnceWith("unstage", [0, 1, 0, 1], 41, 75);
});
