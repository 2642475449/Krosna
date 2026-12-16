import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { Compartment, Text } from "@codemirror/state";
import { EditorView, highlightActiveLine } from "@codemirror/view";
import { diff, getChunks, getOriginalDoc, MergeView, unifiedMergeView, type Chunk } from "@codemirror/merge";
import { getAdjacentDiffIndex, type DiffNavigationDirection } from "@/lib/gitDiffNavigation";
import { canUseNativeEditor } from "@/lib/nativeEditor";
import { useGitDiffViewStore } from "@/store/slices/gitDiffView";
import { DEFAULT_DIFF_UNCHANGED_CONTEXT_LINES, DEFAULT_DIFF_UNCHANGED_MINIMUM_LINES } from "@/lib/gitDiffStats";
import type { DiffNavigation } from "@/lib/nativeDiff";
import { useAppStore } from "@/store";
import { accessMode, codeExtensions, loadSyntax, matchLanguage, syntax, useSearchPhrases } from "./editorCore";
import { EditorContextMenu } from "./EditorContextMenu";
import { openSearchPanel } from "@codemirror/search";
import { DiffTools } from "./DiffTools";
import type { HunkHandler } from "@/lib/nativeDiff";
import { diffHunkControls } from "./diffHunkControls";
import NativeDiffHost from "./NativeDiffHost";

export interface DiffViewerProps {
  tabId?: string;
  isActive?: boolean;
  filePath?: string;
  original: string;
  modified: string;
  originalLabel: string;
  modifiedLabel: string;
  sideBySide?: boolean;
  hunkStaged?: boolean;
  onHunk?: HunkHandler;
  onUndo?: () => void;
  onRefresh?: () => Promise<void>;
  onOpenFile?: (line: number) => void;
}

const phrases = new Compartment();
const limits = { scanLimit: 1000, timeout: 60 };

// Keep offsets in both source documents intact for block actions and selection.
function ignoreEdgeSpaces(a: string, b: string) {
  function edge(text: string, from: number, to: number) {
    if (/[^ \t]/.test(text.slice(from, to))) return false;
    let left = from, right = to;
    while (left > 0 && /[ \t]/.test(text[left - 1])) left--;
    while (right < text.length && /[ \t]/.test(text[right])) right++;
    return !left || text[left - 1] === "\n" || right === text.length || text[right] === "\n";
  }
  return diff(a, b, limits).filter(c => !edge(a, c.fromA, c.toA) || !edge(b, c.fromB, c.toB));
}

const diffTheme = EditorView.theme({
  ".cm-mergeView & .cm-scroller": { overflowX: "auto", overscrollBehavior: "auto" },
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
    backgroundColor: "var(--cs-diff-delete-line)",
  },
  "&.cm-merge-b .cm-changedLine": {
    backgroundColor: "var(--cs-diff-insert-line)",
  },
  "&.cm-merge-a .cm-changedText, &.cm-merge-b .cm-deletedChunk .cm-deletedText": {
    background: "var(--cs-diff-delete-word)",
    borderRadius: "2px",
  },
  "&.cm-merge-b .cm-changedText": {
    background: "var(--cs-diff-insert-word)",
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
    background: "repeating-linear-gradient(-45deg, transparent 0 4px, var(--cs-diff-diagonal-fill) 4px 5px)",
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

function changedLines(doc: Text, from: number, to: number) {
  // A chunk can end one past EOF. Don't count the empty trailing line
  // introduced by a final newline as an added or removed line.
  if (from >= to || from >= doc.length) return 0;
  return doc.lineAt(Math.min(to - 1, doc.length - 1)).number - doc.lineAt(from).number + 1;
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
  tabId, isActive = true, original, modified, originalLabel, modifiedLabel, filePath, sideBySide: initialSplit = true, hunkStaged, onHunk, onUndo, onRefresh, onOpenFile,
}: DiffViewerProps) {
  const { t } = useTranslation();
  const fontSize = useAppStore((s) => s.editorFontSize ?? 13);
  const labels = useSearchPhrases();
  const hunk = useRef({ onHunk, t });
  useLayoutEffect(() => { hunk.current = { onHunk, t }; });
  const initialLabels = useRef(labels);
  const host = useRef<HTMLDivElement>(null);
  const comparison = useRef<Comparison | null>(null);
  const [navigation, setNavigation] = useState<DiffNavigation>({ count: 0, index: -1, added: 0, removed: 0 });
  const [fallback, setFallback] = useState(false);
  const resume = useRef(0);
  useLayoutEffect(() => { resume.current = 0; }, [filePath, original, modified]);
  function changeDisplay(action: () => void) {
    resume.current = Math.max(0, navigation.index);
    action();
  }
  const [layout, setLayout] = useState<boolean>();
  const prefs = useGitDiffViewStore();
  const sideBySide = layout ?? (initialSplit && prefs.viewMode === "side-by-side");
  const { wordWrap: wrap, hideUnchangedRegions: collapse, ignoreTrimWhitespace: ignoreTrim } = prefs;
  // Use visual line wrapping and fold decorations without altering the source text.
  const native = !fallback && !wrap && !collapse && canUseNativeEditor();
  const nativeFind = useRef<(() => void) | null>(null);
  const nativeMove = useRef<((direction: DiffNavigationDirection) => void) | null>(null);

  useLayoutEffect(() => { initialLabels.current = labels; }, [labels]);

  useLayoutEffect(() => {
    const parent = host.current;
    if (native || !parent) return;
    const language = matchLanguage(filePath ?? modifiedLabel);
    const diffConfig = ignoreTrim ? { ...limits, override: ignoreEdgeSpaces } : limits;
    const collapseUnchanged = collapse ? {
      margin: DEFAULT_DIFF_UNCHANGED_CONTEXT_LINES, minSize: DEFAULT_DIFF_UNCHANGED_MINIMUM_LINES,
    } : undefined;
    const extensions = (label: string, side: "a" | "b" | "unified") => [
      hunkStaged == null ? [] : diffHunkControls(hunkStaged, side,
        (...args) => hunk.current.onHunk?.(...args), key => hunk.current.t(key)),
      diffTheme, codeExtensions, accessMode(true), wrap ? EditorView.lineWrapping : [], highlightActiveLine(),
      syntax.of(language?.support ?? []), phrases.of(initialLabels.current),
      EditorView.contentAttributes.of({ "aria-label": label, spellcheck: "false" }),
    ];

    const merge = sideBySide ? new MergeView({
      parent,
      a: { doc: original, extensions: extensions(originalLabel, "a") },
      b: { doc: modified, extensions: extensions(modifiedLabel, "b") },
      diffConfig, collapseUnchanged,
    }) : null;
    if (merge) merge.dom.style.height = "100%";
    const b = merge?.b ?? new EditorView({
      parent,
      doc: modified,
      extensions: [
        ...extensions(modifiedLabel, "unified"),
        unifiedMergeView({
          original: Text.of(original.split(/\r\n?|\n/)),
          mergeControls: false,
          diffConfig, collapseUnchanged,
        }),
      ],
    });
    const chunks = getChunks(b.state)?.chunks ?? [];
    const index = Math.min(resume.current, chunks.length - 1);
    comparison.current = { a: merge?.a, b, chunks, index, revealed: false };
    const before = merge?.a.state.doc ?? getOriginalDoc(b.state);
    let added = 0, removed = 0;
    for (const chunk of chunks) {
      removed += changedLines(before, chunk.fromA, chunk.toA);
      added += changedLines(b.state.doc, chunk.fromB, chunk.toB);
    }
    setNavigation({ count: chunks.length, index, added, removed });
    const unload = loadSyntax(language, merge ? [merge.a, merge.b] : [b]);
    return () => {
      comparison.current = null;
      unload();
      if (merge) merge.destroy();
      else b.destroy();
    };
  }, [native, filePath, originalLabel, modifiedLabel, original, modified, sideBySide, wrap, collapse, ignoreTrim, hunkStaged]);

  useLayoutEffect(() => {
    const current = comparison.current;
    if (!current) return;
    for (const view of [current.a, current.b]) {
      if (!view) continue;
      if (phrases.get(view.state) !== labels) view.dispatch({ effects: phrases.reconfigure(labels) });
      if (isActive) view.requestMeasure();
    }
    if (isActive && !current.revealed) reveal(current, current.index);
  }, [native, isActive, fontSize, labels, filePath, originalLabel, modifiedLabel, original, modified, sideBySide, wrap, collapse, ignoreTrim, hunkStaged]);

  function move(direction: DiffNavigationDirection) {
    if (native) return nativeMove.current?.(direction);
    const current = comparison.current;
    if (!current || !isActive) return;
    const index = getAdjacentDiffIndex(current.index, current.chunks.length, direction);
    reveal(current, index);
    setNavigation(previous => ({ ...previous, index }));
  }

  return (
    <div
      className="flex h-full min-h-0 min-w-0 flex-1 flex-col overflow-hidden bg-[var(--cs-bg-card-solid)]"
      onKeyDown={(event) => {
        if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey && !event.defaultPrevented &&
            !event.nativeEvent.isComposing && (event.key === "ArrowDown" || event.key === "ArrowUp")) {
          event.preventDefault();
          move(event.key === "ArrowDown" ? "next" : "previous");
          return;
        }
        if (event.key !== "F7" || event.altKey || event.metaKey || event.ctrlKey ||
            event.defaultPrevented || event.nativeEvent.isComposing) return;
        event.preventDefault();
        move(event.shiftKey ? "previous" : "next");
      }}
    >
      <div data-diff-toolbar className="@container shrink-0 border-b border-[var(--cs-border-sidebar)]">
        <div role="group" aria-label={originalLabel + " → " + modifiedLabel}
          className="grid h-[31px] grid-cols-[minmax(0,1fr)_minmax(0,1fr)_auto] items-center overflow-hidden whitespace-nowrap text-xs text-[var(--cs-text-secondary)] @[420px]:grid-cols-[36%_minmax(0,1fr)_auto] @[620px]:grid-cols-[50%_minmax(0,1fr)_auto]">
          <div className="flex min-w-0 items-center gap-2 pl-2 pr-1 @[420px]:px-3" title={filePath}>
            <span title={t("fileTabs.readOnly")} className="hidden shrink-0 text-[var(--cs-text-tertiary)] @[420px]:inline-flex">
              <svg aria-hidden width="13" height="13" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35">
                <rect x="3" y="7" width="10" height="7" rx="1.5" />
                <path d="M5 7V5a3 3 0 0 1 6 0v2M8 10v1.5" />
              </svg>
            </span>
            <span title={originalLabel} className="max-w-full shrink-0 truncate font-medium text-[var(--cs-text-primary)] @[420px]:max-w-[65%]">{originalLabel}</span>
            {filePath && (
              <span dir="rtl" className="hidden min-w-0 truncate text-left text-[11px] text-[var(--cs-text-tertiary)] @[420px]:block">
                <bdi dir="ltr">{filePath}</bdi>
              </span>
            )}
          </div>
          <span title={modifiedLabel} className="min-w-0 truncate border-l border-[var(--cs-border-sidebar)] px-2 font-medium text-[var(--cs-text-primary)] @[420px]:px-3">{modifiedLabel}</span>
          <div className="flex items-center gap-0.5 pr-1">
            <span aria-live="polite" className="px-1.5 font-mono text-[11px] tabular-nums">
              {navigation.index + 1} / {navigation.count}
            </span>
            <span className="mx-1 hidden items-center gap-2 border-r border-[var(--cs-border-sidebar)] pr-2 font-mono text-[11px] tabular-nums @[460px]:flex">
              <span className="text-[var(--cs-diff-stat-add)]" title={t("sidebar.gitGraphTooltipInsertions", { count: navigation.added })}>+{navigation.added}</span>
              <span className="text-[var(--cs-diff-stat-del)]" title={t("sidebar.gitGraphTooltipDeletions", { count: navigation.removed })}>−{navigation.removed}</span>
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
            {onUndo && (
              <button type="button" title={t("diffTools.undo")} aria-label={t("diffTools.undo")}
                className="size-6 cursor-pointer rounded text-[var(--cs-primary)] hover:bg-[var(--cs-bg-hover)]"
                onClick={onUndo}>
                <svg aria-hidden className="mx-auto" width="15" height="15" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.5" strokeLinecap="round" strokeLinejoin="round">
                  <path d="M6 2 2 6l4 4M2 6h7a4 4 0 0 1 0 8H6" />
                </svg>
              </button>
            )}
            <DiffTools path={filePath} split={sideBySide} wrap={wrap} collapse={collapse}
              onRefresh={onRefresh} onOpenFile={onOpenFile && (() => {
                const { index, lines } = navigation;
                const current = comparison.current;
                const doc = current?.b.state.doc;
                const from = current?.chunks[index]?.fromB ?? 0;
                onOpenFile(doc ? doc.lineAt(Math.min(from, doc.length)).number : lines?.[index] ?? 1);
              })}
              ignoreTrim={ignoreTrim} onIgnoreTrim={() => changeDisplay(prefs.toggleIgnoreTrimWhitespace)}
              onSplit={() => changeDisplay(() => {
                if (initialSplit) prefs.toggleViewMode();
                else setLayout(!sideBySide);
              })}
              onWrap={() => changeDisplay(prefs.toggleWordWrap)}
              onCollapse={() => changeDisplay(prefs.toggleHideUnchangedRegions)}
              onFind={() => {
                if (native) return nativeFind.current?.();
                const views = comparison.current;
                if (views) openSearchPanel(!modified && views.a ? views.a : views.b);
              }}
            />
          </div>
        </div>
      </div>
      {native ? (
        <NativeDiffHost
          tabId={tabId}
          path={filePath ?? modifiedLabel}
          original={original}
          modified={modified}
          sideBySide={sideBySide}
          fontSize={fontSize}
          isActive={isActive}
          ignoreTrim={ignoreTrim}
          hunkStaged={hunkStaged}
          onHunk={onHunk}
          resume={resume}
          find={nativeFind}
          move={nativeMove}
          onNavigation={setNavigation}
          onError={error => {
            console.warn("Native diff unavailable, switching to CodeMirror", error);
            setFallback(true);
          }}
        />
      ) : (
        <EditorContextMenu filePath={filePath}>
          <div ref={host} style={{ fontSize }} className="app-text-editor app-thin-scrollbar min-h-0 min-w-0 flex-1 overflow-hidden" />
        </EditorContextMenu>
      )}
    </div>
  );
}
