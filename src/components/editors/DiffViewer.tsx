import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Compartment, Text } from "@codemirror/state";
import { EditorView, highlightActiveLine } from "@codemirror/view";
import { getChunks, MergeView, unifiedMergeView, type Chunk } from "@codemirror/merge";
import { getAdjacentDiffIndex, type DiffNavigationDirection } from "@/lib/gitDiffNavigation";
import { useAppStore } from "@/store";
import { accessMode, codeExtensions, loadSyntax, matchLanguage, syntax, useSearchPhrases } from "./editorCore";
import { EditorContextMenu } from "./EditorContextMenu";

export interface DiffViewerProps {
  isActive?: boolean;
  filePath?: string;
  original: string;
  modified: string;
  originalLabel: string;
  modifiedLabel: string;
  sideBySide?: boolean;
}

const phrases = new Compartment();
const diffConfig = { scanLimit: 1000, timeout: 60 };

const diffTheme = EditorView.theme({
  ".cm-mergeView & .cm-scroller": { overflow: "visible", overscrollBehavior: "auto" },
  ".cm-mergeView & .cm-panels": { position: "sticky", top: "0", zIndex: "5" },
  ".cm-mergeView &.cm-merge-a": { borderRight: "1px solid var(--cs-border-sidebar)" },
  ".cm-content": { paddingBottom: "12vh" },
  ".cm-line": { padding: "0 10px", overflowWrap: "anywhere" },
  ".cm-lineNumbers .cm-gutterElement": { minWidth: "34px", padding: "0 6px" },
  ".cm-changeGutter": { width: "1.3em", padding: "0", textAlign: "center" },
  ".cm-changedLine.cm-activeLine": {
    boxShadow: "inset 2px 0 var(--cs-primary)",
  },
  "&.cm-merge-a .cm-changedLine, .cm-deletedChunk": {
    backgroundColor: "color-mix(in srgb, var(--cs-danger) 9%, transparent)",
  },
  "&.cm-merge-b .cm-changedLine": {
    backgroundColor: "color-mix(in srgb, var(--cs-success) 11%, transparent)",
  },
  "&.cm-merge-a .cm-changedText, &.cm-merge-b .cm-deletedChunk .cm-deletedText": {
    background: "color-mix(in srgb, var(--cs-danger) 19%, transparent)",
    borderRadius: "2px",
  },
  "&.cm-merge-b .cm-changedText": {
    background: "color-mix(in srgb, var(--cs-success) 21%, transparent)",
    borderRadius: "2px",
  },
  "&.cm-merge-b .cm-changedLineGutter": {
    color: "var(--cs-text-primary)",
    background: "color-mix(in srgb, var(--cs-success) 18%, transparent)",
    "&:before": { content: '"+"' },
  },
  "&.cm-merge-a .cm-changedLineGutter, &.cm-merge-b .cm-deletedLineGutter": {
    color: "var(--cs-text-primary)",
    background: "color-mix(in srgb, var(--cs-danger) 15%, transparent)",
    "&:before": { content: '"−"' },
  },
  ".cm-mergeSpacer": {
    background: "repeating-linear-gradient(-45deg, transparent 0 4px, var(--cs-border-sidebar) 4px 5px)",
    opacity: "0.48",
  },
});

interface Comparison {
  a?: EditorView;
  b: EditorView;
  chunks: readonly Chunk[];
  index: number;
  revealed: boolean;
}

function reveal(comparison: Comparison, index: number) {
  const { a, b, chunks } = comparison;
  const chunk = chunks[index];
  if (!chunk) return;
  comparison.index = index;
  comparison.revealed = true;
  // Deletions may have no B-side line, and chunks can extend beyond EOF.
  const target = a && chunk.fromB === chunk.toB ? a : b;
  function position(view: EditorView, from: number) {
    const anchor = Math.min(from, view.state.doc.length);
    view.dispatch({
      selection: { anchor },
      effects: target === view ? EditorView.scrollIntoView(anchor, { y: "center" }) : [],
    });
  }
  if (a) position(a, chunk.fromA);
  position(b, chunk.fromB);
}

export function DiffViewer({
  isActive = true, original, modified, originalLabel, modifiedLabel, filePath, sideBySide = true,
}: DiffViewerProps) {
  const { t } = useTranslation();
  const fontSize = useAppStore((s) => s.editorFontSize ?? 13);
  const labels = useSearchPhrases();
  const initialLabels = useRef(labels);
  const host = useRef<HTMLDivElement>(null);
  const comparison = useRef<Comparison | null>(null);
  const [navigation, setNavigation] = useState({ count: 0, index: -1 });

  useLayoutEffect(() => { initialLabels.current = labels; }, [labels]);

  useLayoutEffect(() => {
    const parent = host.current;
    if (!parent) return;
    const language = matchLanguage(filePath ?? modifiedLabel);
    const extensions = (label: string) => [
      diffTheme, codeExtensions, accessMode(true), EditorView.lineWrapping, highlightActiveLine(),
      syntax.of(language?.support ?? []), phrases.of(initialLabels.current),
      EditorView.contentAttributes.of({ "aria-label": label, spellcheck: "false" }),
    ];

    const merge = sideBySide ? new MergeView({
      parent,
      a: { doc: original, extensions: extensions(originalLabel) },
      b: { doc: modified, extensions: extensions(modifiedLabel) },
      diffConfig,
    }) : null;
    if (merge) merge.dom.style.height = "100%";
    const b = merge?.b ?? new EditorView({
      parent,
      doc: modified,
      extensions: [
        ...extensions(modifiedLabel),
        unifiedMergeView({
          original: Text.of(original.split(/\r\n?|\n/)),
          mergeControls: false,
          diffConfig,
        }),
      ],
    });
    const chunks = getChunks(b.state)?.chunks ?? [];
    const index = chunks.length ? 0 : -1;
    comparison.current = { a: merge?.a, b, chunks, index, revealed: false };
    setNavigation({ count: chunks.length, index });
    const unload = loadSyntax(language, merge ? [merge.a, merge.b] : [b]);
    return () => {
      comparison.current = null;
      unload();
      if (merge) merge.destroy();
      else b.destroy();
    };
  }, [filePath, originalLabel, modifiedLabel, original, modified, sideBySide]);

  useLayoutEffect(() => {
    const current = comparison.current;
    if (!current) return;
    for (const view of [current.a, current.b]) {
      if (!view) continue;
      if (phrases.get(view.state) !== labels) view.dispatch({ effects: phrases.reconfigure(labels) });
      if (isActive) view.requestMeasure();
    }
    if (isActive && !current.revealed) reveal(current, current.index);
  }, [isActive, fontSize, labels, filePath, originalLabel, modifiedLabel, original, modified, sideBySide]);

  function move(direction: DiffNavigationDirection) {
    const current = comparison.current;
    if (!current || !isActive) return;
    const index = getAdjacentDiffIndex(current.index, current.chunks.length, direction);
    reveal(current, index);
    setNavigation({ count: current.chunks.length, index });
  }

  return (
    <div
      className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-[var(--cs-bg-card-solid)]"
      onKeyDown={(event) => {
        if (event.key !== "F7" || event.altKey || event.metaKey || event.ctrlKey ||
            event.defaultPrevented || event.nativeEvent.isComposing) return;
        event.preventDefault();
        move(event.shiftKey ? "previous" : "next");
      }}
    >
      <div className="grid shrink-0 grid-cols-2 border-b border-[var(--cs-border-sidebar)] text-xs text-[var(--cs-text-secondary)]">
        <span title={originalLabel} className="flex min-w-0 items-center gap-2 border-r border-[var(--cs-border-sidebar)] px-3 py-1">
          <span aria-hidden className="font-mono text-[var(--cs-danger)]">−</span>
          <span className="truncate">{originalLabel}</span>
        </span>
        <div className="flex min-w-0 items-center gap-1 py-1 pr-1 pl-3">
          <span aria-hidden className="mr-1 font-mono text-[var(--cs-success)]">+</span>
          <span title={modifiedLabel} className="min-w-0 flex-1 truncate">{modifiedLabel}</span>
          <span aria-live="polite" className="shrink-0 px-1 font-mono text-[11px] tabular-nums">
            {navigation.index + 1} / {navigation.count}
          </span>
          {(["previous", "next"] as const).map((direction) => {
            const prev = direction === "previous";
            const label = prev ? t("fileTabs.previousChange") : t("fileTabs.nextChange");
            const keys = prev ? "Shift+F7" : "F7";
            return (
              <button
                key={direction}
                type="button"
                aria-label={label}
                aria-keyshortcuts={keys}
                title={label + " (" + keys + ")"}
                disabled={prev ? navigation.index <= 0 : navigation.index >= navigation.count - 1}
                className="grid size-6 shrink-0 cursor-pointer place-items-center rounded-[var(--cs-radius-control)] hover:bg-[var(--cs-bg-hover)] focus-visible:outline-2 focus-visible:outline-[var(--cs-focus-ring)] disabled:cursor-default disabled:opacity-35"
                onClick={() => move(direction)}
              >
                <svg aria-hidden width="14" height="14" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.6" strokeLinecap="round" strokeLinejoin="round">
                  <path d={prev ? "M3 10 8 5 13 10" : "M3 6 8 11 13 6"} />
                </svg>
              </button>
            );
          })}
        </div>
      </div>
      <EditorContextMenu filePath={filePath}>
        <div ref={host} style={{ fontSize }} className="app-text-editor app-thin-scrollbar min-h-0 min-w-0 flex-1 overflow-hidden" />
      </EditorContextMenu>
    </div>
  );
}
