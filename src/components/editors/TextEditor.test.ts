// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { EditorView } from "@codemirror/view";
import { undo, redo } from "@codemirror/commands";
import { getChunks } from "@codemirror/merge";
import { closeSearchPanel, searchPanelOpen } from "@codemirror/search";
import { afterEach, expect, it, vi } from "vitest";
import TextEditor, { type EditorViewSnapshot } from "./TextEditor";
import { useGitDiffViewStore } from "@/store/slices/gitDiffView";
import { DiffViewer } from "./DiffViewer";
import { editorClipboard, selectedContext } from "./EditorContextMenu";
import { useFileEditorStatusStore } from "@/store/slices/fileEditorStatus";

vi.mock("@/store", () => ({
  useAppStore: (select: (state: { editorFontSize: number }) => unknown) => select({ editorFontSize: 14 }),
}));
vi.mock("react-i18next", () => {
  const t = (key: string) => key.replace("fileTabs.markdownSearch.", "译文-");
  return { useTranslation: () => ({ t }) };
});
(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;
const host = document.createElement("div");
document.body.append(host);
let root = createRoot(host);
afterEach(() => {
  act(() => root.unmount());
  root = createRoot(host);
});

it("saves dirty editable content and prevents saving a read-only version", () => {
  const onSave = vi.fn();
  for (const readOnly of [false, true]) {
    act(() =>
      root.render(
        createElement(TextEditor, {
          filePath: "file.ts",
          value: "content",
          readOnly,
          onChange: vi.fn(),
          saveEnabled: true,
          onSave,
        }),
      ),
    );
    const content = host.querySelector<HTMLElement>(".cm-content")!;
    const view = EditorView.findFromDOM(content)!;
    expect(view.state.doc.toString()).toBe("content");
    expect(view.state.readOnly).toBe(readOnly);
    act(() =>
      content.dispatchEvent(new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true })),
    );
  }
  expect(onSave).toHaveBeenCalledTimes(1);
});

it("publishes cursor and language telemetry to editor status store", () => {
  act(() =>
    root.render(
      createElement(TextEditor, {
        statusTabId: "tab-1",
        filePath: "src/app.ts",
        value: "const x = 1;\nconst y = 2;",
        readOnly: false,
        onChange: vi.fn(),
      }),
    ),
  );
  const status = useFileEditorStatusStore.getState().editors["tab-1"];
  expect(status).toBeDefined();
  expect(status.line).toBe(1);
  expect(status.column).toBe(1);
  expect(status.eol).toBe("LF");
  act(() => root.unmount());
  root = createRoot(host);
  expect(useFileEditorStatusStore.getState().editors["tab-1"]).toBeUndefined();
});

it("keeps both labeled versions available as read-only text", () => {
  act(() =>
    root.render(
      createElement(DiffViewer, {
        original: "before",
        modified: "after",
        originalLabel: "HEAD",
        modifiedLabel: "Working tree",
      }),
    ),
  );
  expect(host.textContent).toContain("HEAD");
  expect(host.textContent).toContain("Working tree");
  const views = [...host.querySelectorAll<HTMLElement>(".cm-content")].map((el) =>
    EditorView.findFromDOM(el)!,
  );
  expect(views.map((view) => [view.state.doc.toString(), view.state.readOnly])).toEqual([
    ["before", true],
    ["after", true],
  ]);
});

function getView(index = 0) {
  return EditorView.findFromDOM(host.querySelectorAll<HTMLElement>(".cm-content")[index])!;
}

function press(view: EditorView, key: string, modifiers: KeyboardEventInit = {}) {
  act(() => {
    view.contentDOM.dispatchEvent(new KeyboardEvent("keydown", {
      key, cancelable: true, bubbles: true, ...modifiers,
    }));
  });
}

it("keeps cursor motion independent of full document serialization in a large read-only file", () => {
  const onChange = vi.fn();
  const source = "const answer = 42;\r\n".repeat(100_000);
  act(() => root.render(createElement(TextEditor, {
    statusTabId: "big",
    filePath: "big.log",
    value: source,
    readOnly: true,
    onChange,
  })));
  const view = getView();
  const stringify = vi.spyOn(view.state.doc, "toString");
  const slice = vi.spyOn(view.state.doc, "sliceString");
  try {
    for (const line of [10_000, 50_000, 95_000]) {
      act(() => view.dispatch({ selection: { anchor: view.state.doc.line(line).from + 4 } }));
    }
    expect(stringify).not.toHaveBeenCalled();
    expect(slice.mock.calls.some(([from, to]) => from === 0 && to === view.state.doc.length)).toBe(false);
    expect(useFileEditorStatusStore.getState().editors.big).toMatchObject({
      line: 95_000, column: 5, eol: "CRLF",
    });
    expect(view.contentDOM.tabIndex).toBe(0);
    expect(view.contentDOM.getAttribute("aria-readonly")).toBe("true");
    expect(onChange).not.toHaveBeenCalled();
  } finally {
    stringify.mockRestore();
    slice.mockRestore();
  }
});

it.each(["\r\n", "\n", "\r"])("preserves uniform %j line breaks on typing and undo", (eol) => {
  const value = ["\uFEFF中文", "🧭", ""].join(eol);
  const onChange = vi.fn();
  act(() => root.render(createElement(TextEditor, { filePath: "file.txt", value, readOnly: false, onChange })));
  const view = getView();
  act(() => view.dispatch({ changes: { from: view.state.doc.line(2).from, insert: "line\n" } }));
  expect(onChange).toHaveBeenLastCalledWith(["\uFEFF中文", "line", "🧭", ""].join(eol));
  act(() => { undo(view); });
  expect(onChange).toHaveBeenLastCalledWith(value);
});

it("preserves mixed line breaks through editing and undo, including after an external reload", () => {
  const onChange = vi.fn();
  const render = (value: string) => act(() => root.render(createElement(TextEditor, {
    filePath: "sample.txt", value, readOnly: false, onChange,
  })));
  render("old\n");
  const mixed = "a\r\nb\nc\rd";
  render(mixed);
  const view = getView();
  expect(onChange).not.toHaveBeenCalled();
  expect(undo(view)).toBe(false);
  act(() => view.dispatch({ changes: { from: 1, to: 4, insert: "!" } }));
  expect(onChange).toHaveBeenLastCalledWith("a!c\rd");
  act(() => { undo(view); });
  expect(onChange).toHaveBeenLastCalledWith(mixed);
  act(() => { redo(view); });
  expect(onChange).toHaveBeenLastCalledWith("a!c\rd");
});

it("maps cursors through external changes and never echoes a changed source", () => {
  const onChange = vi.fn();
  const render = (value: string) => act(() => root.render(createElement(TextEditor, {
    filePath: "sample.txt", value, readOnly: false, onChange, statusTabId: "shared",
  })));
  render("a\nb\nc");
  const view = getView();
  act(() => view.dispatch({ selection: { anchor: 3 } }));
  render("start\r\na\r\nb\r\nc");
  expect(view.state.selection.main.head).toBe(9);
  expect(useFileEditorStatusStore.getState().editors.shared.eol).toBe("CRLF");
  expect(onChange).not.toHaveBeenCalled();
  act(() => view.dispatch({ changes: { from: 0, insert: "x" } }));
  expect(onChange).toHaveBeenLastCalledWith("xstart\r\na\r\nb\r\nc");
});

it("defers a hidden navigation request once and keeps the user's next selection after reactivation", () => {
  const render = (isActive: boolean, requestId: string) => act(() => root.render(createElement(TextEditor, {
    filePath: "file.log", readOnly: true, onChange: vi.fn(), isActive,
    value: "line one\nline two", focusOnReveal: false,
    revealTarget: { requestId, lineNumber: 2, startColumn: 6, endColumn: 9 },
  })));
  render(false, "first");
  const view = getView();
  expect(view.state.selection.main.head).toBe(0);
  render(true, "first");
  expect(view.state.selection.main).toMatchObject({ anchor: 14, head: 17 });
  act(() => view.dispatch({ selection: { anchor: 2 } }));
  render(false, "first");
  render(true, "first");
  expect(view.state.selection.main.head).toBe(2);
  render(true, "second");
  expect(view.state.selection.main.head).toBe(17);
});

it("localizes search, hides replacement in read-only mode and reconfigures without losing selection", () => {
  const render = (readOnly: boolean) => act(() => root.render(createElement(TextEditor, {
    filePath: "sample.txt", value: "foo and bar", readOnly, onChange: vi.fn(),
  })));
  render(true);
  const view = getView();
  act(() => view.dispatch({ selection: { anchor: 1 } }));
  press(view, "f", { ctrlKey: true });
  expect(searchPanelOpen(view.state)).toBe(true);
  expect(view.dom.querySelector("input[name=search]")?.getAttribute("placeholder")).toBe("译文-Find");
  expect(view.dom.querySelector("input[name=replace]")).toBeNull();
  render(false);
  expect(getView()).toBe(view);
  expect(view.state.selection.main.head).toBe(1);
  press(view, "h", { ctrlKey: true });
  expect(view.dom.querySelector("input[name=replace]")).not.toBeNull();
  expect(document.activeElement).toBe(view.dom.querySelector("input[name=replace]"));
  act(() => { closeSearchPanel(view); });
  press(view, "g", { ctrlKey: true });
  expect(view.dom.textContent).toContain("译文-Go to line");
});

it("restores source selection and wrapping across preview remounts, clamping after edits", () => {
  const viewStateRef: { current: EditorViewSnapshot | null } = { current: null };
  const render = (value: string, filePath = "sample.md") => act(() => root.render(createElement(TextEditor, {
    filePath, value, readOnly: false, onChange: vi.fn(), viewStateRef, focusOnReveal: false,
    revealTarget: { requestId: "jump", lineNumber: 1, startColumn: 1, endColumn: 2 },
  })));
  render("abcdef");
  act(() => getView().dispatch({ selection: { anchor: 3, head: 6 } }));
  press(getView(), "z", { altKey: true });
  act(() => root.render(null));
  expect(viewStateRef.current?.wrapped).toBe(true);
  render("abcd");
  expect(getView().state.selection.main).toMatchObject({ anchor: 3, head: 4 });
  expect(getView().contentDOM.classList.contains("cm-lineWrapping")).toBe(true);
  render("another", "different.md");
  expect(getView().state.selection.main).toMatchObject({ anchor: 0, head: 1 });
  expect(getView().contentDOM.classList.contains("cm-lineWrapping")).toBe(false);
});

it("highlights Git changes and navigates both sides without wrapping or losing position on tab switches", () => {
  const props = {
    original: "same\nleft\none\ntwo\nthree\nold\n",
    modified: "same\nright\none\ntwo\nthree\nnew\n",
    originalLabel: "HEAD", modifiedLabel: "Worktree",
  };
  const render = (isActive: boolean) => act(() => root.render(createElement(DiffViewer, { ...props, isActive })));
  render(true);
  const a = getView();
  const b = getView(1);
  expect(getChunks(b.state)?.chunks).toHaveLength(2);
  expect(a.dom.querySelector(".cm-changedLine")?.textContent).toContain("left");
  expect(b.dom.querySelector(".cm-changedText")?.textContent).toContain("right");
  expect(a.state.selection.main.head).toBe(a.state.doc.line(2).from);
  const previous = host.querySelector<HTMLButtonElement>('[aria-keyshortcuts="Shift+F7"]')!;
  const next = host.querySelector<HTMLButtonElement>('[aria-keyshortcuts="F7"]')!;
  expect(previous.disabled).toBe(true);
  act(() => next.click());
  expect(a.state.selection.main.head).toBe(a.state.doc.line(6).from);
  expect(b.state.selection.main.head).toBe(b.state.doc.line(6).from);
  expect(b.dom.querySelector(".cm-changedLine.cm-activeLine")?.textContent).toBe("new");
  expect(next.disabled).toBe(true);
  render(false);
  render(true);
  expect(getView(1)).toBe(b);
  expect(b.state.selection.main.head).toBe(b.state.doc.line(6).from);
  press(a, "F7", { shiftKey: true });
  expect(b.state.selection.main.head).toBe(b.state.doc.line(2).from);
  press(b, "F7");
  expect(b.state.selection.main.head).toBe(b.state.doc.line(6).from);
});

it("renders added files in a single full-width read-only pane without merge actions", () => {
  act(() => root.render(createElement(DiffViewer, {
    original: "", modified: "hello\nworld",
    originalLabel: "HEAD", modifiedLabel: "Added", sideBySide: false,
  })));
  expect(host.querySelectorAll(".cm-content")).toHaveLength(1);
  expect(getView().state.readOnly).toBe(true);
  expect(getView().state.doc.toString()).toBe("hello\nworld");
  expect(host.querySelector(".cm-changedLine")).not.toBeNull();
  expect(host.querySelector(".cm-chunkButtons")).toBeNull();
});

it("handles a deletion at EOF and disables navigation after receiving identical versions", () => {
  const render = (modified: string) => act(() => root.render(createElement(DiffViewer, {
    original: "line\nlast", modified, originalLabel: "HEAD", modifiedLabel: "Worktree",
  })));
  render("line");
  expect(getChunks(getView().state)?.chunks.length).toBe(1);
  expect(getView(1).state.selection.main.head).toBeLessThanOrEqual(getView(1).state.doc.length);
  render("line\nlast");
  expect(getChunks(getView().state)?.chunks.length).toBe(0);
  expect(host.querySelectorAll("button[aria-keyshortcuts]:disabled")).toHaveLength(2);
});

it("copies file context with exact line boundaries and protects edits while waiting for clipboard access", async () => {
  const onChange = vi.fn();
  act(() => root.render(createElement(TextEditor, {
    filePath: "test.ts", value: "first\nsecond\nthird", readOnly: false, onChange,
  })));
  const view = getView();
  act(() => view.dispatch({ selection: { anchor: 6, head: 13 } }));
  expect(selectedContext(view, "test.ts")).toMatchObject({
    filePath: "test.ts", startLine: 2, endLine: 2, selection: { text: "second" },
  });
  const write = vi.spyOn(navigator.clipboard, "writeText").mockResolvedValue(undefined);
  const read = vi.spyOn(navigator.clipboard, "readText").mockResolvedValue("replacement\n");
  try {
    const pending = editorClipboard(view, "cut");
    act(() => view.dispatch({ selection: { anchor: 0 } }));
    await pending;
    expect(write).toHaveBeenCalledWith("second\n");
    expect(onChange).not.toHaveBeenCalled();
    act(() => view.dispatch({ selection: { anchor: 6, head: 13 } }));
    await act(async () => editorClipboard(view, "paste"));
    expect(onChange).toHaveBeenLastCalledWith("first\nreplacement\nthird");
  } finally {
    read.mockRestore();
    write.mockRestore();
  }
});

it("opens the read-only context menu on the intended diff pane", async () => {
  act(() => root.render(createElement(DiffViewer, {
    original: "before", modified: "after", originalLabel: "HEAD", modifiedLabel: "Worktree",
  })));
  const view = getView(1);
  await act(async () => {
    view.contentDOM.dispatchEvent(new MouseEvent("contextmenu", { bubbles: true, cancelable: true }));
  });
  const menu = document.querySelector('[role="menu"]')!;
  expect(menu.textContent).toContain("editorContextMenu.copy");
  expect(menu.textContent).not.toContain("editorContextMenu.paste");
  const select = [...menu.querySelectorAll<HTMLElement>('[role="menuitem"]')]
    .find((element) => element.textContent?.includes("editorContextMenu.selectAll"));
  await act(async () => { select!.click(); });
  expect(view.state.selection.main.to).toBe(5);
  expect(getView().state.selection.main.empty).toBe(true);
});

it("applies the mainline whitespace preference without replacing source lines", () => {
  const props = {
    original: "  same\na\nb\nc\nd\nold text\n",
    modified: "same  \na\nb\nc\nd\nnew text\n",
    originalLabel: "HEAD", modifiedLabel: "Worktree",
  };
  act(() => root.render(createElement(DiffViewer, props)));
  expect(getChunks(getView(1).state)?.chunks).toHaveLength(2);
  try {
    act(() => useGitDiffViewStore.getState().setIgnoreTrimWhitespace(true));
    const b = getView(1);
    expect(getChunks(b.state)?.chunks).toHaveLength(1);
    expect(b.state.doc.toString()).toBe(props.modified);
    expect(b.state.selection.main.head).toBe(b.state.doc.line(6).from);
  } finally {
    act(() => useGitDiffViewStore.getState().resetPreferences());
  }
});
