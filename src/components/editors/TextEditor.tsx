import { symbolNavigation } from "./symbolNavigation";
import { useEffect, useLayoutEffect, useRef, type RefObject } from "react";
import { Compartment, Facet, EditorSelection, EditorState, Text, Transaction } from "@codemirror/state";
import { EditorView, highlightActiveLine, highlightActiveLineGutter, keymap } from "@codemirror/view";
import { history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { foldGutter, foldKeymap, indentOnInput } from "@codemirror/language";
import { closeSearchPanel, searchPanelOpen } from "@codemirror/search";
import type { FileRevealTarget } from "@/lib/fileNavigation";
import { useAppStore } from "@/store";
import { useFileEditorStatusStore } from "@/store/slices/fileEditorStatus";
import {
  externalSyncAnnotation, fileSource, sourceExtensions, syncFileSource,
} from "../markdown/livePreview/markdownLiveSource";
import { accessMode, codeExtensions, loadSyntax, matchLanguage, syntax, useSearchPhrases } from "./editorCore";
import { EditorContextMenu } from "./EditorContextMenu";

// Held by a single document host. Do not retain the editor, its document, or
// event closures while preview mode has the source view unmounted.
export interface EditorViewSnapshot {
  filePath: string;
  selection: EditorSelection;
  scrollTo: ReturnType<EditorView["scrollSnapshot"]>;
  revealId: string | null;
  wrapped: boolean;
}

export interface TextEditorProps {
  isActive?: boolean;
  statusTabId?: string;
  filePath: string;
  value: string;
  readOnly: boolean;
  onChange: (value: string) => void;
  onSave?: () => void;
  saveEnabled?: boolean;
  onScroll?: (ratio: number) => void;
  revealTarget?: FileRevealTarget | null;
  focusOnReveal?: boolean;
  viewStateRef?: RefObject<EditorViewSnapshot | null>;
}

const languageLabel = Facet.define<string, string>({ combine: (labels) => labels[0] });
const access = new Compartment();
const phrases = new Compartment();
const lineBreaks = new Compartment();
const wrap = new Compartment();

function toggleWrap(view: EditorView) {
  const wrapped = wrap.get(view.state) === EditorView.lineWrapping;
  view.dispatch({ effects: wrap.reconfigure(wrapped ? [] : EditorView.lineWrapping) });
  return true;
}

function editMode(readOnly: boolean) {
  return [
    accessMode(readOnly),
    readOnly ? [] : [history(), indentOnInput(), keymap.of([...historyKeymap, indentWithTab])],
  ];
}

// CodeMirror positions always count a line break as one character. Keep the file's
// separator outside the normalized document and only track per-line data for mixed files.
function sourceFormat(source: string, readOnly: boolean) {
  const separator = /\r\n?|\n/.exec(source)?.[0] ?? "\n";
  const mixed = !readOnly && (separator === "\r\n"
    ? /\r(?!\n)|(?<!\r)\n/.test(source)
    : source.includes(separator === "\n" ? "\r" : "\n"));
  return { separator, mixed };
}

function offsetForPosition(doc: EditorState["doc"], lineNumber: number, column: number): number {
  const line = doc.line(Math.max(1, Math.min(doc.lines, lineNumber)));
  return line.from + Math.max(0, Math.min(line.length, column - 1));
}

export default function TextEditor(props: TextEditorProps) {
  const { filePath, value, readOnly, statusTabId, isActive = true, revealTarget, focusOnReveal = true, viewStateRef } = props;
  const fontSize = useAppStore((s) => s.editorFontSize ?? 13);
  const labels = useSearchPhrases();
  const hostRef = useRef<HTMLDivElement>(null);
  const viewRef = useRef<EditorView | null>(null);
  const latest = useRef({ props, labels });
  const lastValue = useRef(value);
  const lastReveal = useRef<string | null>(null);
  const format = useRef<ReturnType<typeof sourceFormat> | null>(null);

  useLayoutEffect(() => { latest.current = { props, labels }; });

  function publishStatus(state: EditorState) {
    const { statusTabId: id } = latest.current.props;
    if (!id) return;
    const head = state.selection.main.head;
    const line = state.doc.lineAt(head);
    const column = head - line.from + 1;
    const eol = format.current?.separator === "\r\n" ? "CRLF" : "LF";
    const language = state.facet(languageLabel);
    const store = useFileEditorStatusStore.getState();
    const previous = store.editors[id];
    if (previous?.line === line.number && previous.column === column &&
        previous.eol === eol && previous.language === language) return;
    store.setEditorStatus(id, {
      line: line.number, column, eol, language, tabSize: state.tabSize, insertSpaces: true,
    });
  }

  useLayoutEffect(() => {
    const host = hostRef.current;
    if (!host) return;
    const { value: source, readOnly: locked } = latest.current.props;
    const language = matchLanguage(filePath);
    const extension = filePath.split(/[\\/]/).pop()?.match(/\.([^.]+)$/)?.[1];
    const saved = viewStateRef?.current?.filePath === filePath ? viewStateRef.current : null;
    const doc = Text.of(source.split(/\r\n?|\n/));
    const selection = saved && EditorSelection.create(saved.selection.ranges.map(({ anchor, head }) =>
      EditorSelection.range(Math.min(anchor, doc.length), Math.min(head, doc.length)),
    ), saved.selection.mainIndex);
    lastValue.current = source;
    lastReveal.current = saved?.revealId ?? null;
    format.current = sourceFormat(source, locked);

    const editor = new EditorView({
      parent: host,
      doc,
      selection: selection ?? undefined,
      scrollTo: saved?.scrollTo,
      extensions: [
        languageLabel.of(language?.name ?? extension?.toUpperCase() ?? "Plain Text"),
        access.of(editMode(locked)),
        phrases.of(latest.current.labels),
        lineBreaks.of(format.current.mixed ? sourceExtensions(source) : []),
        wrap.of(saved?.wrapped ? EditorView.lineWrapping : []),
        syntax.of(language?.support ?? []),
        highlightActiveLineGutter(),
        highlightActiveLine(),
        foldGutter(),
        statusTabId ? symbolNavigation(filePath) : [],
        keymap.of([
          ...foldKeymap,
          {
            key: "Mod-s",
            run() {
              const current = latest.current.props;
              if (!current.readOnly && current.saveEnabled) current.onSave?.();
              return true;
            },
          },
          { key: "Alt-z", run: toggleWrap },
        ]),
        codeExtensions,
        EditorView.contentAttributes.of({ "aria-label": filePath, spellcheck: "false" }),
        EditorView.updateListener.of((update) => {
          if (update.docChanged && !update.state.readOnly &&
              !update.transactions.some((tr) => tr.annotation(externalSyncAnnotation) !== undefined)) {
            const { separator, mixed } = format.current!;
            const next = mixed ? fileSource(update.state)
              : update.state.doc.sliceString(0, update.state.doc.length, separator);
            lastValue.current = next;
            latest.current.props.onChange(next);
          }
          if (update.selectionSet || update.docChanged) publishStatus(update.state);
        }),
      ],
    });

    viewRef.current = editor;
    const unload = loadSyntax(language, [editor]);
    const scroller = editor.scrollDOM;
    const handleScroll = () => {
      const { onScroll } = latest.current.props;
      if (!onScroll) return;
      const range = scroller.scrollHeight - scroller.clientHeight;
      onScroll(range > 0 ? scroller.scrollTop / range : 0);
    };
    scroller.addEventListener("scroll", handleScroll, { passive: true });
    return () => {
      if (viewStateRef) {
        viewStateRef.current = {
          filePath, selection: editor.state.selection, scrollTo: editor.scrollSnapshot(),
          revealId: lastReveal.current, wrapped: wrap.get(editor.state) === EditorView.lineWrapping,
        };
      }
      unload();
      scroller.removeEventListener("scroll", handleScroll);
      editor.destroy();
      viewRef.current = null;
    };
  }, [filePath, viewStateRef]);

  useLayoutEffect(() => {
    const view = viewRef.current;
    if (!view) return;
    const newMode = view.state.readOnly !== readOnly;
    const newLabels = phrases.get(view.state) !== labels;
    const changed = lastValue.current !== value;
    if (!newMode && !newLabels && !changed) return;
    if ((newMode || newLabels) && searchPanelOpen(view.state)) closeSearchPanel(view);
    const effects = [];
    if (newMode) effects.push(access.reconfigure(editMode(readOnly)));
    if (newLabels) effects.push(phrases.reconfigure(labels));
    if (changed || newMode) {
      const next = sourceFormat(value, readOnly);
      if (next.mixed !== format.current?.mixed) {
        effects.push(lineBreaks.reconfigure(next.mixed ? sourceExtensions(value) : []));
      }
      format.current = next;
      lastValue.current = value;
    }
    // Shared editable views receive only the changed span so selections and local
    // history stay mapped. A large read-only refresh needs no full-text comparison.
    const sync = !changed ? {} : readOnly ? {
      changes: { from: 0, to: view.state.doc.length, insert: value },
      annotations: [externalSyncAnnotation.of(value), Transaction.addToHistory.of(false)],
    } : syncFileSource(view.state, value);
    view.dispatch({ ...sync, effects });
    if (changed) publishStatus(view.state);
  }, [labels, readOnly, value]);

  useLayoutEffect(() => {
    if (!statusTabId) return;
    if (viewRef.current) publishStatus(viewRef.current.state);
    return () => useFileEditorStatusStore.getState().removeEditorStatus(statusTabId);
  }, [filePath, statusTabId, viewStateRef]);

  useLayoutEffect(() => {
    if (isActive) viewRef.current?.requestMeasure();
  }, [fontSize, isActive]);

  useEffect(() => {
    const view = viewRef.current;
    if (!view || !isActive || !revealTarget || lastReveal.current === revealTarget.requestId) return;
    lastReveal.current = revealTarget.requestId;
    const anchor = offsetForPosition(view.state.doc, revealTarget.lineNumber, revealTarget.startColumn);
    const head = offsetForPosition(
      view.state.doc,
      revealTarget.endLineNumber ?? revealTarget.lineNumber,
      revealTarget.endColumn,
    );
    view.dispatch({
      selection: EditorSelection.range(anchor, head),
      effects: EditorView.scrollIntoView(anchor, { y: "center" }),
    });
    if (focusOnReveal) view.focus();
  }, [filePath, focusOnReveal, isActive, revealTarget, viewStateRef]);

  return (
    <EditorContextMenu filePath={filePath} onWrap={toggleWrap} onSave={props.saveEnabled ? props.onSave : undefined}>
      <div
        ref={hostRef}
        data-text-editor
        data-readonly={readOnly ? "true" : "false"}
        className="app-text-editor app-thin-scrollbar h-full min-h-0 w-full flex-1 overflow-hidden bg-[var(--cs-bg-card-solid)]"
        style={{ fontSize }}
        onKeyDown={(event) => {
          if (event.defaultPrevented || event.nativeEvent.isComposing) return;
          if (event.target instanceof Element && event.target.closest(".cm-content")) return;
          if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
            event.preventDefault();
            if (!readOnly && props.saveEnabled) props.onSave?.();
          }
        }}
      />
    </EditorContextMenu>
  );
}
