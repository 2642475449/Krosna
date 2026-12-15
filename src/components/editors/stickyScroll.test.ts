// @vitest-environment happy-dom
import { EditorState, Text } from "@codemirror/state";
import { EditorView } from "@codemirror/view";
import { MergeView, unifiedMergeView } from "@codemirror/merge";
import { expect, it, vi } from "vitest";
import { codeExtensions, matchLanguage } from "./editorCore";
import { stickyHeaders } from "./stickyScroll";

const text = [
  "class Widget {",
  "  @Override",
  "  public void run() {",
  "    first();",
  "    second();",
  "    third();",
  "  }",
  "  void next() {}",
  "}",
  "",
].join("\n");

async function geometry(source: string, file = "Widget.java") {
  const language = await matchLanguage(file)!.load();
  const state = EditorState.create({ doc: source, extensions: [language] });
  const block = (number: number) => ({
    ...state.doc.line(number), top: (number - 1) * 20, bottom: number * 20,
  });
  return {
    state,
    lineBlockAtHeight: (y: number) => block(Math.floor(y / 20) + 1),
    lineBlockAt: (pos: number) => block(state.doc.lineAt(pos).number),
  } as unknown as EditorView;
}

it("uses measured syntax scopes, skips decorators, and pushes the last header off at its closing line", async () => {
  const view = await geometry(text);
  const rows = (top: number) => stickyHeaders(view, top, 20, 3).map(r => [r.number, r.shift]);
  expect(rows(0)).toEqual([]);
  expect(rows(15)).toEqual([[1, 0]]);
  expect(rows(30)).toEqual([[1, 0], [3, 0]]);
  expect(rows(90)).toEqual([[1, 0], [3, 0]]);
  expect(rows(110)).toEqual([[1, 0], [3, -10]]);
  expect(rows(125)).toEqual([[1, 0]]);
  expect(rows(170)).toEqual([[1, -10]]);
  expect(rows(180)).toEqual([]);
  expect(stickyHeaders(view, 90, 20, 1)).toHaveLength(1);
});

it("limits nested XML scopes and avoids scanning arbitrary document text", async () => {
  const xml = await geometry("<a>\n <b>\n  <c>\n   <d>\n    text\n    text\n    text\n    text\n   </d>\n  </c>\n </b>\n</a>", "pom.xml");
  expect(stickyHeaders(xml, 70, 20, 6).map(row => row.number)).toEqual([1, 2, 3]);
  const plain = EditorState.create({ doc: text });
  expect(stickyHeaders({ state: plain } as EditorView, 40, 20, 3)).toEqual([]);
});

it("listens to the merge container, navigates to the original header and removes listeners on destroy", async () => {
  const language = await matchLanguage("Widget.java")!.load();
  const parent = document.body.appendChild(document.createElement("div"));
  const config = { doc: text, extensions: [codeExtensions, language] };
  const merge = new MergeView({ parent, a: config, b: config });
  const unified = new EditorView({ ...config, parent, extensions: [
    ...config.extensions, unifiedMergeView({ original: Text.of(text.split("\n")) }),
  ] });
  try {
    for (const [scroller, views] of [[merge.dom, [merge.a, merge.b]], [unified.scrollDOM, [unified]]] as const) {
      Object.defineProperty(scroller, "clientHeight", { value: 360, configurable: true });
      scroller.scrollTop = 80;
      for (const view of views) {
        const measured = await geometry(text);
        vi.spyOn(view, "documentTop", "get").mockReturnValue(-80);
        vi.spyOn(view, "defaultLineHeight", "get").mockReturnValue(20);
        vi.spyOn(view, "lineBlockAtHeight").mockImplementation(measured.lineBlockAtHeight);
        vi.spyOn(view, "lineBlockAt").mockImplementation(measured.lineBlockAt);
        vi.spyOn(view, "requestMeasure").mockImplementation(request => {
          if (request?.write) request.write(request.read(view), view);
        });
      }
      scroller.dispatchEvent(new Event("scroll"));
      for (const view of views) {
        const buttons = view.dom.querySelectorAll<HTMLButtonElement>(".cm-scope-headers button");
        expect(buttons).toHaveLength(2);
        expect(buttons[1].textContent).toContain("public void run()");
        buttons[1].click();
        expect(view.state.selection.main.head).toBe(view.state.doc.line(3).from);
      }
    }
  } finally {
    vi.restoreAllMocks();
    merge.destroy();
    unified.destroy();
    expect(parent.querySelector(".cm-scope-headers")).toBeNull();
    parent.remove();
  }
});
