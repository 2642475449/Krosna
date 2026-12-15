import { EditorState } from "@codemirror/state";
import { ensureSyntaxTree } from "@codemirror/language";
import { markdown } from "@codemirror/lang-markdown";
import { history, isolateHistory, undo } from "@codemirror/commands";
import { expect, it, vi } from "vitest";
import { applyLiveMarkdownFormat, focusLivePreview, livePreviewBlockField, livePreviewExtensions } from "./markdownLiveExtensions";
import { livePreviewConfigFacet } from "./markdownLiveWidgets";
import { fileSource, sourceExtensions, syncFileSource } from "./markdownLiveSource";

it("replaces tables and diagrams only while their source is outside the active selection", () => {
  const doc = "# Notes\n\n| A | B |\n|---|---|\n| **x** | [![b](img)](url) |\n\n```mermaid\ngraph TD\nA-->B\n```";
  let state = EditorState.create({ doc, extensions: [livePreviewConfigFacet.of({
    projectPath: "/docs", filePath: "/docs/a.md", t: key => key, dark: false, save: vi.fn(),
    openExternal: vi.fn(), openProject: vi.fn(), previewImage: vi.fn(),
  }), livePreviewExtensions] });
  // A headless state has no background parser. Finish this tiny fixture and
  // publish its tree, even when the initial 20 ms parse slice was interrupted.
  expect(ensureSyntaxTree(state, doc.length, Infinity)).not.toBeNull();
  state = state.update({}).state;
  expect(state.field(livePreviewBlockField).size).toBe(2);
  state = state.update({ effects: focusLivePreview.of(true), selection: { anchor: doc.indexOf("**x**") } }).state;
  expect(state.field(livePreviewBlockField).size).toBe(1);
  state = state.update({ selection: { anchor: 0, head: doc.length } }).state;
  expect(state.field(livePreviewBlockField).size).toBe(0);
});

it("retains mixed line endings through editing, deletion, undo and external updates", () => {
  const source = "alpha\r\nbeta\ngamma\rdelta\r\n";
  let state = EditorState.create({ doc: source, extensions: [sourceExtensions(source), history()] });
  state = state.update({ changes: { from: 6, to: 10, insert: "B" }, selection: { anchor: 6 } }).state;
  expect(fileSource(state)).toBe("alpha\r\nB\ngamma\rdelta\r\n");
  const initial = state;
  state = state.update({ changes: { from: 0, to: state.doc.length }, annotations: isolateHistory.of("full") }).state;
  undo({ state, dispatch: tr => { state = tr.state; } });
  expect(fileSource(state)).toBe(fileSource(initial));
  state = state.update(syncFileSource(state, "prefix\n" + fileSource(state))).state;
  expect(fileSource(state)).toBe("prefix\n" + fileSource(initial));
  expect(state.selection.main.head).toBe(initial.selection.main.head + 7);
});

it("keeps the caret inside a replacement received from another pane", () => {
  const state = EditorState.create({ doc: "before", selection: { anchor: 3 } });
  expect(state.update(syncFileSource(state, "after")).state.selection.main.head).toBe(3);
});

it("formats a real editor transaction and leaves the inner text selected for a second toggle", () => {
  let state = EditorState.create({ doc: "word", selection: { anchor: 0, head: 4 }, extensions: [markdown()] });
  for (const expected of ["**word**", "word"]) {
    applyLiveMarkdownFormat("bold")({ state, dispatch: tr => { state = tr.state; } });
    expect(state.doc.toString()).toBe(expected);
  }
});

it("adds italic inside an existing strong span and toggles an empty inline-code pair", () => {
  let state = EditorState.create({ doc: "**word**", selection: { anchor: 2, head: 6 }, extensions: [markdown()] });
  applyLiveMarkdownFormat("italic")({ state, dispatch: tr => { state = tr.state; } });
  expect(state.doc.toString()).toBe("***word***");
  state = EditorState.create({ extensions: [markdown()] });
  for (const expected of ["``", ""]) {
    applyLiveMarkdownFormat("code")({ state, dispatch: tr => { state = tr.state; } });
    expect(state.doc.toString()).toBe(expected);
  }
});
