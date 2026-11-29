import {
  FileSearchOutlined,
  FilterOutlined,
  LoadingOutlined,
  SearchOutlined,
} from "@ant-design/icons";
import { Button, Input, Modal, Spin, Tooltip } from "antd";
import type { TextAreaRef } from "antd/es/input/TextArea";
import {
  lazy,
  Suspense,
  startTransition,
  useCallback,
  useDeferredValue,
  useEffect,
  useMemo,
  useRef,
  useState,
} from "react";
import { useTranslation } from "react-i18next";
import { listen } from "@tauri-apps/api/event";
import { cancelContentSearch, getSearchIndexStatus, openInAssociatedApplication, readProjectFile, resumeProjectIndex, searchProjectText, setProjectIndexEnabled } from "@/lib/api";
import { requestFileNavigation } from "@/lib/fileNavigation";
import { getFilePreviewErrorMessage, isFilePreviewSizeLimitError } from "@/lib/filePreviewError";
import { message } from "@/lib/toast";
import {
  adjustSearchWindow,
  contentSearchHighlightRange,
  type SearchWindowBounds,
  DEFAULT_GLOBAL_SEARCH_SPLIT_RATIO,
  MAX_GLOBAL_SEARCH_SPLIT_RATIO,
  MIN_GLOBAL_SEARCH_SPLIT_RATIO,
  globalSearchSplitRatioFromPointer,
} from "@/lib/globalSearchLayout";
import { useAppStore } from "@/store";
import type {
  ContentSearchBatch,
  ContentSearchMatch,
  ContentSearchSummary,
} from "@/types";

interface GlobalTextSearchDialogProps {
  open: boolean;
  initialScopePath?: string | null;
  onClose: () => void;
}

const RESULT_FLUSH_INTERVAL_MS = 100;
// 弹窗常驻以保留搜索状态；仅显示结果预览时加载编辑器。
const MonacoTextEditor = lazy(() => import("@/components/editors/MonacoTextEditor"));

function parsePatterns(value: string): string[] {
  return value
    .split(/[,;\n]/)
    .map((pattern) => pattern.trim())
    .filter(Boolean);
}

function matchKey(match: ContentSearchMatch): string {
  return `${match.path}:${match.lineNumber}:${match.startColumn}:${match.endLineNumber}:${match.endColumn}`;
}

function splitRelativePath(path: string): { fileName: string; directory: string } {
  const separator = Math.max(path.lastIndexOf("/"), path.lastIndexOf("\\"));
  if (separator < 0) {
    return { fileName: path, directory: "" };
  }
  return {
    fileName: path.slice(separator + 1),
    directory: path.slice(0, separator),
  };
}

function HighlightedLine({ match }: { match: ContentSearchMatch }) {
  const { start, end } = contentSearchHighlightRange(match);
  return (
    <span className="app-global-search-line-text">
      {(match.lineTextStartColumn ?? 1) > 1 && "…"}
      {match.lineText.slice(0, start)}
      <mark>{match.lineText.slice(start, end)}</mark>
      {match.lineText.slice(end)}
      {match.lineTextTruncated && "…"}
    </span>
  );
}

function SearchFileLabel({ path }: { path: string }) {
  const { fileName, directory } = splitRelativePath(path);
  return (
    <span className="app-global-search-file-label" title={path}>
      <span className="sr-only">{path}</span>
      <span className="app-global-search-file-name" aria-hidden="true">{fileName}</span>
      {directory && (
        <span className="app-global-search-file-directory" aria-hidden="true">{directory}</span>
      )}
    </span>
  );
}

function SearchMatchLocation({
  relativePath,
  lineNumber,
}: {
  relativePath: string;
  lineNumber: number;
}) {
  const { fileName, directory } = splitRelativePath(relativePath);
  const fullLabel = `${relativePath}:${lineNumber}`;
  return (
    <span className="app-global-search-match-location" title={fullLabel}>
      <span className="sr-only">{fullLabel}</span>
      <span className="app-global-search-match-file" aria-hidden="true">{fileName}</span>
      {directory && (
        <span className="app-global-search-match-dir" aria-hidden="true">{directory}</span>
      )}
      <span className="app-global-search-line-number" aria-hidden="true">:{lineNumber}</span>
    </span>
  );
}

function GlobalTextSearchDialog({
  open,
  initialScopePath = null,
  onClose,
}: GlobalTextSearchDialogProps) {
  const { t } = useTranslation();
  const currentProject = useAppStore((state) => state.currentProject);
  const openFileTab = useAppStore((state) => state.openFileTab);
  const [query, setQuery] = useState("");
  const [caseSensitive, setCaseSensitive] = useState(false);
  const [wholeWord, setWholeWord] = useState(false);
  const [useRegex, setUseRegex] = useState(false);
  const [scopeMode, setScopeMode] = useState<"project" | "directory">("project");
  const [includePatterns, setIncludePatterns] = useState("");
  const [matches, setMatches] = useState<ContentSearchMatch[]>([]);
  const [selectedMatch, setSelectedMatch] = useState<ContentSearchMatch | null>(null);
  const [summary, setSummary] = useState<ContentSearchSummary | null>(null);
  const [searching, setSearching] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [shortQueryState, setShortQueryState] = useState<"disabled" | "paused" | "waiting" | null>(null);
  const [retrySearch, setRetrySearch] = useState(0);
  const [splitRatio, setSplitRatio] = useState(DEFAULT_GLOBAL_SEARCH_SPLIT_RATIO);
  const [splitDragging, setSplitDragging] = useState(false);
  const inputRef = useRef<TextAreaRef | null>(null);
  const searchContentRef = useRef<HTMLDivElement | null>(null);
  const splitDraggingRef = useRef(false);
  const activeSearchIdRef = useRef<string | null>(null);
  const searchInFlightRef = useRef(false);
  const pendingMatchesRef = useRef<ContentSearchMatch[]>([]);
  const resultFlushTimerRef = useRef<number | null>(null);

  const [windowBounds, setWindowBounds] = useState<SearchWindowBounds | null>(null);
  const windowGesture = useRef<{ x: number; y: number; direction: string; bounds: SearchWindowBounds } | null>(null);
  const windowSurface = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    const fit = () => setWindowBounds((bounds) => bounds
      ? adjustSearchWindow(bounds, "move", 0, 0, window.innerWidth, window.innerHeight) : null);
    window.addEventListener("resize", fit);
    return () => window.removeEventListener("resize", fit);
  }, []);

  const startWindowGesture = (event: React.PointerEvent<HTMLDivElement>, direction: string) => {
    if (event.button !== 0 || !windowSurface.current) return;
    event.preventDefault();
    const rect = windowSurface.current.getBoundingClientRect();
    const bounds = { left: rect.left, top: rect.top, width: rect.width, height: rect.height };
    setWindowBounds(bounds);
    windowGesture.current = { x: event.clientX, y: event.clientY, direction, bounds };
    event.currentTarget.setPointerCapture(event.pointerId);
  };
  const moveWindowGesture = (event: React.PointerEvent<HTMLDivElement>) => {
    const gesture = windowGesture.current;
    if (!gesture) return;
    setWindowBounds(adjustSearchWindow(gesture.bounds, gesture.direction,
      event.clientX - gesture.x, event.clientY - gesture.y, window.innerWidth, window.innerHeight));
  };
  const stopWindowGesture = (event: React.PointerEvent<HTMLDivElement>) => {
    windowGesture.current = null;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
  };

  const deferredMatches = useDeferredValue(matches);

  const selectedIndex = useMemo(() => {
    if (!selectedMatch) return -1;
    const key = matchKey(selectedMatch);
    return matches.findIndex((match) => matchKey(match) === key);
  }, [matches, selectedMatch]);
  const directoryScopeLabel = useMemo(() => {
    if (!currentProject || !initialScopePath) return null;
    const normalizedRoot = currentProject.path.replace(/\\/g, "/").replace(/\/+$/, "");
    const normalizedScope = initialScopePath.replace(/\\/g, "/").replace(/\/+$/, "");
    const relativePath = normalizedScope.startsWith(`${normalizedRoot}/`)
      ? normalizedScope.slice(normalizedRoot.length + 1)
      : normalizedScope;
    return relativePath || currentProject.name;
  }, [currentProject, initialScopePath]);

  useEffect(() => {
    const flushPendingMatches = () => {
      resultFlushTimerRef.current = null;
      const pending = pendingMatchesRef.current;
      if (pending.length === 0) return;
      pendingMatchesRef.current = [];
      startTransition(() => {
        setMatches((previous) => [...previous, ...pending]);
        setSelectedMatch((selected) => selected ?? pending[0] ?? null);
      });
    };

    const unlistenPromise = listen<ContentSearchBatch>("content-search-batch", (event) => {
      if (event.payload.searchId !== activeSearchIdRef.current) return;
      pendingMatchesRef.current.push(...event.payload.matches);
      if (resultFlushTimerRef.current === null) {
        resultFlushTimerRef.current = window.setTimeout(
          flushPendingMatches,
          RESULT_FLUSH_INTERVAL_MS
        );
      }
    });
    return () => {
      if (resultFlushTimerRef.current !== null) {
        window.clearTimeout(resultFlushTimerRef.current);
        resultFlushTimerRef.current = null;
      }
      pendingMatchesRef.current = [];
      void unlistenPromise.then((unlisten) => unlisten());
    };
  }, []);

  useEffect(() => {
    if (!open) {
      splitDraggingRef.current = false;
      setSplitDragging(false);
      return;
    }
    setScopeMode(initialScopePath ? "directory" : "project");
    const timer = window.setTimeout(() => inputRef.current?.focus({ cursor: "all" }), 30);
    return () => window.clearTimeout(timer);
  }, [initialScopePath, open]);

  useEffect(() => {
    const trimmedQuery = query.trim();
    setShortQueryState(null);
    const previousSearchId = activeSearchIdRef.current;
    activeSearchIdRef.current = null;
    if (previousSearchId && searchInFlightRef.current) {
      void cancelContentSearch(previousSearchId);
    }
    searchInFlightRef.current = false;
    if (resultFlushTimerRef.current !== null) {
      window.clearTimeout(resultFlushTimerRef.current);
      resultFlushTimerRef.current = null;
    }
    pendingMatchesRef.current = [];

    if (!open || !currentProject || !trimmedQuery) {
      setSearching(false);
      setMatches([]);
      setSelectedMatch(null);
      setSummary(null);
      setError(null);
      return;
    }

    let disposed = false;
    let settled = false;
    setSearching(false);
    setMatches([]);
    setSelectedMatch(null);
    setSummary(null);
    setError(null);
    let timer: number;
    const search = () => {
      settled = false;
      const searchId = crypto.randomUUID();
      activeSearchIdRef.current = searchId;
      searchInFlightRef.current = true;
      setSearching(true);

      void searchProjectText({
        searchId,
        projectPath: currentProject.path,
        scopePath: scopeMode === "directory" ? initialScopePath : null,
        query: trimmedQuery,
        caseSensitive,
        wholeWord,
        useRegex,
        includePatterns: parsePatterns(includePatterns),
        excludePatterns: [],
      })
        .then((nextSummary) => {
          settled = true;
          if (disposed || activeSearchIdRef.current !== searchId) return;
          setShortQueryState(null);
          setSummary(nextSummary);
        })
        .catch((nextError: unknown) => {
          settled = true;
          if (disposed || activeSearchIdRef.current !== searchId) return;
          const errorMessage = nextError instanceof Error ? nextError.message : String(nextError);
          if (errorMessage === "short-query-index-disabled") {
            setShortQueryState("disabled");
            return;
          }
          if (errorMessage === "short-query-index-paused") {
            setShortQueryState("paused");
            return;
          }
          if (errorMessage === "short-query-index-waiting") {
            setShortQueryState("waiting");
            timer = window.setTimeout(search, 1500);
            return;
          }
          setShortQueryState(null);
          setError(errorMessage === "short-query-index-unavailable"
            ? t("globalSearch.shortQueryIndexUnavailable") : errorMessage);
        })
        .finally(() => {
          if (activeSearchIdRef.current === searchId) {
            searchInFlightRef.current = false;
          }
          if (!disposed && activeSearchIdRef.current === searchId) {
            setSearching(false);
          }
        });
    };
    timer = window.setTimeout(search, 280);

    return () => {
      disposed = true;
      window.clearTimeout(timer);
      const searchId = activeSearchIdRef.current;
      activeSearchIdRef.current = null;
      if (!settled && searchId && searchInFlightRef.current) {
        void cancelContentSearch(searchId);
      }
    };
  }, [
    caseSensitive,
    currentProject,
    includePatterns,
    open,
    query,
    scopeMode,
    initialScopePath,
    useRegex,
    wholeWord,
    t,
    retrySearch,
  ]);

  const continueShortQuery = async () => {
    if (!currentProject || (shortQueryState !== "disabled" && shortQueryState !== "paused")) return;
    const searchId = activeSearchIdRef.current;
    setError(null);
    setShortQueryState("waiting");
    try {
      if (shortQueryState === "paused") await resumeProjectIndex(currentProject.path);
      else await setProjectIndexEnabled(currentProject.path, true);
      if (activeSearchIdRef.current === searchId) setRetrySearch((revision) => revision + 1);
    } catch (cause) {
      if (activeSearchIdRef.current !== searchId) return;
      if (shortQueryState === "paused") {
        // Another view may already have resumed the build.
        const status = await getSearchIndexStatus(currentProject.path).catch(() => null);
        if (activeSearchIdRef.current !== searchId) return;
        if (status && status.state !== "paused") {
          setRetrySearch((revision) => revision + 1);
          return;
        }
      }
      setShortQueryState(shortQueryState);
      setError(t(shortQueryState === "paused" ? "settings.searchIndex.pauseFailed" : "settings.searchIndex.saveFailed", { error: String(cause) }));
    }
  };

  const handleOpenMatch = useCallback(
    (match: ContentSearchMatch, keepOpen: boolean) => {
      openFileTab(match.path, { preview: false });
      requestFileNavigation({
        path: match.path,
        lineNumber: match.lineNumber,
        startColumn: match.startColumn,
        endLineNumber: match.endLineNumber,
        endColumn: match.endColumn,
        requestId: crypto.randomUUID(),
      });
      if (!keepOpen) onClose();
    },
    [onClose, openFileTab]
  );

  const moveSelection = useCallback(
    (offset: number) => {
      if (matches.length === 0) return;
      const nextIndex = selectedIndex < 0
        ? 0
        : (selectedIndex + offset + matches.length) % matches.length;
      setSelectedMatch(matches[nextIndex]);
      window.requestAnimationFrame(() => {
        document.querySelector<HTMLElement>(`[data-search-result-index="${nextIndex}"]`)
          ?.scrollIntoView({ block: "nearest" });
      });
    },
    [matches, selectedIndex]
  );

  const updateSplitFromPointer = useCallback((clientY: number) => {
    const content = searchContentRef.current;
    if (!content) return;
    const bounds = content.getBoundingClientRect();
    setSplitRatio(globalSearchSplitRatioFromPointer(clientY, bounds.top, bounds.height));
  }, []);

  const finishSplitDrag = useCallback((event: React.PointerEvent<HTMLDivElement>) => {
    splitDraggingRef.current = false;
    setSplitDragging(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  }, []);

  const handleSearchKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLTextAreaElement>) => {
      if (event.key === "Enter" && event.shiftKey) return;
      if (event.altKey && ["c", "w", "r"].includes(event.key.toLowerCase())) {
        event.preventDefault();
        if (event.key.toLowerCase() === "c") setCaseSensitive((value) => !value);
        if (event.key.toLowerCase() === "w") setWholeWord((value) => !value);
        if (event.key.toLowerCase() === "r") setUseRegex((value) => !value);
      } else if (event.key === "ArrowDown") {
        event.preventDefault();
        moveSelection(1);
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        moveSelection(-1);
      } else if (event.key === "Enter" && selectedMatch) {
        event.preventDefault();
        handleOpenMatch(selectedMatch, event.ctrlKey || event.metaKey);
      }
    },
    [handleOpenMatch, moveSelection, selectedMatch]
  );

  const previewPath = selectedMatch?.path;
  const [preview, setPreview] = useState<{ path: string; content: string; error: string | null; sizeLimited: boolean } | null>(null);
  useEffect(() => {
    if (!open || !previewPath || !currentProject) {
      setPreview(null);
      return;
    }
    let disposed = false;
    setPreview(null);
    void readProjectFile(currentProject.path, previewPath).then((file) => {
      if (disposed) return;
      setPreview({ path: previewPath, content: file.content,
        error: file.kind === "text" ? null : t("globalSearch.previewUnavailable"), sizeLimited: false });
    }).catch((reason: unknown) => {
      if (disposed) return;
      setPreview({ path: previewPath, content: "", error: getFilePreviewErrorMessage(reason), sizeLimited: isFilePreviewSizeLimitError(reason) });
    });
    return () => { disposed = true; };
  }, [open, previewPath, currentProject?.path, t]);
  const openExternalPreview = useCallback(async () => {
    if (!previewPath) return;
    try { await openInAssociatedApplication(previewPath); }
    catch (reason) { message.error(reason instanceof Error ? reason.message : t("fileTabs.openFailed")); }
  }, [previewPath, t]);
  const previewSizeLimited = preview?.path === previewPath && preview?.sizeLimited;
  const previewTarget = useMemo(() => selectedMatch ? {
    lineNumber: selectedMatch.lineNumber,
    startColumn: selectedMatch.startColumn,
    endLineNumber: selectedMatch.endLineNumber,
    endColumn: selectedMatch.endColumn,
    requestId: matchKey(selectedMatch),
  } : null, [selectedMatch]);

  const statusText = searching
    ? t("globalSearch.searching")
    : error
      ? error
      : summary
        ? t("globalSearch.summary", {
            matches: summary.matchCount,
            files: summary.matchedFiles,
          })
        : "";
  const footerText = error
    ? error
    : summary?.truncated
      ? t("globalSearch.truncated")
      : selectedMatch
        ? `${selectedMatch.relativePath}:${selectedMatch.lineNumber}:${selectedMatch.startColumn}`
        : statusText;

  return (
    <Modal
      className="app-global-search-modal"
      open={open}
      width={windowBounds?.width ?? "min(1280px, 92vw)"}
      style={windowBounds ? { position: "fixed", left: windowBounds.left, top: windowBounds.top, margin: 0, paddingBottom: 0 } : undefined}
      styles={{ body: windowBounds ? { height: windowBounds.height, minHeight: 0 } : undefined }}
      footer={null}
      onCancel={onClose}
      keyboard
      centered={!windowBounds}
      closable={false}
    >
      <div ref={windowSurface} className="app-global-search-shell" aria-label={t("globalSearch.title")}>
        {["n", "s", "e", "w", "ne", "nw", "se", "sw"].map((direction) => (
          <div key={direction} className={`app-global-search-resize app-global-search-resize-${direction}`}
            title={t("globalSearch.resizeWindow")}
            onPointerDown={(event) => startWindowGesture(event, direction)}
            onPointerMove={moveWindowGesture} onPointerUp={stopWindowGesture}
            onPointerCancel={stopWindowGesture} onLostPointerCapture={() => { windowGesture.current = null; }} />
        ))}
        <div
          className="app-global-search-header"
          title={t("globalSearch.moveWindow")}
          onPointerDown={(event) => startWindowGesture(event, "move")}
          onPointerMove={moveWindowGesture}
          onPointerUp={stopWindowGesture}
          onPointerCancel={stopWindowGesture}
          onLostPointerCapture={() => { windowGesture.current = null; }}
        >
          <div className="app-global-search-header-lead">
            <span className="app-global-search-title">{t("globalSearch.title")}</span>
            {initialScopePath && directoryScopeLabel ? (
              <div
                className="app-global-search-scope-tabs"
                role="group"
                aria-label={t("globalSearch.title")}
                onPointerDown={(event) => event.stopPropagation()}
              >
                <button
                  type="button"
                  className="app-global-search-scope-tab"
                  aria-pressed={scopeMode === "project"}
                  title={t("globalSearch.entireProject", { name: currentProject?.name ?? "" })}
                  onClick={() => setScopeMode("project")}
                >
                  {t("globalSearch.entireProject", { name: currentProject?.name ?? "" })}
                </button>
                <button
                  type="button"
                  className="app-global-search-scope-tab"
                  aria-pressed={scopeMode === "directory"}
                  title={t("globalSearch.directoryScope", { path: directoryScopeLabel })}
                  onClick={() => setScopeMode("directory")}
                >
                  {t("globalSearch.directoryScope", { path: directoryScopeLabel })}
                </button>
              </div>
            ) : currentProject?.name ? (
              <span
                className="app-global-search-scope-pill"
                title={t("globalSearch.entireProject", { name: currentProject.name })}
              >
                {t("globalSearch.entireProject", { name: currentProject.name })}
              </span>
            ) : null}
            {statusText && (
              <span
                className="app-global-search-summary"
                data-error={error ? "true" : "false"}
                role="status"
                title={summary?.truncated ? t("globalSearch.truncated") : statusText}
              >
                {statusText}
              </span>
            )}
            {searching ? <Spin indicator={<LoadingOutlined spin />} size="small" /> : null}
          </div>
          <div
            className="app-global-search-header-tools"
            onPointerDown={(event) => event.stopPropagation()}
          >
            <Input
              className="app-global-search-filter"
              size="small"
              prefix={<FilterOutlined />}
              value={includePatterns}
              allowClear
              aria-label={t("globalSearch.fileFilter")}
              onChange={(event) => setIncludePatterns(event.target.value)}
              placeholder={t("globalSearch.includePlaceholder")}
            />
          </div>
        </div>

        <div className="app-global-search-controls">
          <div className="app-global-search-query">
            <SearchOutlined />
            <Input.TextArea
              className="app-global-search-query-input"
              variant="borderless"
              aria-label={t("globalSearch.title")}
              ref={inputRef}
              value={query}
              onChange={(event) => setQuery(event.target.value)}
              onKeyDown={handleSearchKeyDown}
              placeholder={t("globalSearch.placeholder")}
              allowClear
              autoSize={{ minRows: 1, maxRows: 4 }}
            />
            <div className="app-global-search-toggles">
              <Tooltip title={<>{t("globalSearch.caseSensitive")} <kbd>Alt+C</kbd></>}>
                <button
                  type="button"
                  aria-label={t("globalSearch.caseSensitive")}
                  aria-pressed={caseSensitive}
                  onClick={() => setCaseSensitive((value) => !value)}
                >
                  Aa
                </button>
              </Tooltip>
              <Tooltip title={<>{t("globalSearch.wholeWord")} <kbd>Alt+W</kbd></>}>
                <button
                  type="button"
                  aria-label={t("globalSearch.wholeWord")}
                  aria-pressed={wholeWord}
                  onClick={() => setWholeWord((value) => !value)}
                >
                  W
                </button>
              </Tooltip>
              <Tooltip title={<>{t("globalSearch.regex")} <kbd>Alt+R</kbd></>}>
                <button
                  type="button"
                  aria-label={t("globalSearch.regex")}
                  aria-pressed={useRegex}
                  onClick={() => setUseRegex((value) => !value)}
                >
                  .*
                </button>
              </Tooltip>
            </div>
          </div>
        </div>

        {matches.length === 0 ? (
          <div className="app-global-search-empty">
            {shortQueryState ? <>
              <p role="status">{t({
                disabled: "globalSearch.shortQueryIndexDisabled",
                paused: "globalSearch.shortQueryIndexPaused",
                waiting: "globalSearch.shortQueryIndexWaiting",
              }[shortQueryState])}</p>
              {shortQueryState !== "waiting" && <Button onClick={() => void continueShortQuery()}>
                {t(shortQueryState === "paused" ? "globalSearch.resumeIndexAndSearch" : "globalSearch.enableIndexAndSearch")}
              </Button>}
              {error && <p role="alert">{error}</p>}
            </> : error ? <p role="alert">{error}</p> : searching ? <Spin /> : query.trim() && summary ? (
              <><SearchOutlined /><strong>{t("globalSearch.noResults")}</strong><p>{t("globalSearch.noResultsHint")}</p></>
            ) : <div className="app-global-search-guide">
              <span><kbd>*.ts</kbd> {t("globalSearch.fileFilter")}</span>
              <span><kbd>Alt+C</kbd> {t("globalSearch.caseSensitive")}</span>
              <span><kbd>Alt+R</kbd> {t("globalSearch.regex")}</span>
            </div>}
          </div>
        ) : (
        <div
          ref={searchContentRef}
          className="app-global-search-content"
          data-resizing={splitDragging ? "true" : "false"}
          style={{
            gridTemplateRows: `minmax(0, ${splitRatio}fr) 8px minmax(0, ${100 - splitRatio}fr)`,
          }}
        >
          <div className="app-global-search-results" role="listbox" aria-label={t("globalSearch.title")}>
            {deferredMatches.map((match, resultIndex) => {
              const selected = selectedMatch ? matchKey(selectedMatch) === matchKey(match) : false;
              const isFileBoundary = resultIndex > 0 && deferredMatches[resultIndex - 1].path !== match.path;
              return (
                <button
                  key={`${matchKey(match)}:${resultIndex}`}
                  type="button"
                  role="option"
                  aria-selected={selected}
                  data-search-result-index={resultIndex}
                  data-selected={selected ? "true" : "false"}
                  data-file-boundary={isFileBoundary ? "true" : "false"}
                  className="app-global-search-result"
                  onClick={() => setSelectedMatch(match)}
                  onDoubleClick={() => handleOpenMatch(match, false)}
                >
                  <HighlightedLine match={match} />
                  <SearchMatchLocation relativePath={match.relativePath} lineNumber={match.lineNumber} />
                </button>
              );
            })}
          </div>

          <div
            className="app-global-search-splitter"
            data-dragging={splitDragging ? "true" : "false"}
            role="separator"
            aria-orientation="horizontal"
            tabIndex={0}
            onKeyDown={(event) => {
              if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
              event.preventDefault();
              setSplitRatio((value) => Math.max(MIN_GLOBAL_SEARCH_SPLIT_RATIO, Math.min(MAX_GLOBAL_SEARCH_SPLIT_RATIO, value + (event.key === "ArrowDown" ? 2 : -2))));
            }}
            aria-label={t("globalSearch.splitterLabel")}
            aria-valuemin={MIN_GLOBAL_SEARCH_SPLIT_RATIO}
            aria-valuemax={MAX_GLOBAL_SEARCH_SPLIT_RATIO}
            aria-valuenow={Math.round(splitRatio)}
            title={t("globalSearch.splitterHint")}
            onPointerDown={(event) => {
              if (event.button !== 0) return;
              event.preventDefault();
              splitDraggingRef.current = true;
              setSplitDragging(true);
              event.currentTarget.setPointerCapture(event.pointerId);
              updateSplitFromPointer(event.clientY);
            }}
            onPointerMove={(event) => {
              if (!splitDraggingRef.current) return;
              event.preventDefault();
              updateSplitFromPointer(event.clientY);
            }}
            onPointerUp={finishSplitDrag}
            onPointerCancel={finishSplitDrag}
            onLostPointerCapture={() => {
              splitDraggingRef.current = false;
              setSplitDragging(false);
            }}
            onDoubleClick={() => setSplitRatio(DEFAULT_GLOBAL_SEARCH_SPLIT_RATIO)}
          />

          <div className="app-global-search-preview">
            {selectedMatch ? (
              <>
                <div className="app-global-search-preview-title">
                  <div className="app-global-search-preview-file">
                    <FileSearchOutlined />
                    <SearchFileLabel path={selectedMatch.relativePath} />
                  </div>
                  <div className="app-global-search-preview-actions">
                    <span className="app-global-search-position">
                      {t("globalSearch.position", { line: selectedMatch.lineNumber, column: selectedMatch.startColumn })}
                    </span>
                    <Button
                      type="primary"
                      size="small"
                      onClick={() => { if (previewSizeLimited) void openExternalPreview(); else handleOpenMatch(selectedMatch, false); }}
                    >
                      {t(previewSizeLimited ? "common.openInAssociatedApp" : "globalSearch.open")}
                    </Button>
                  </div>
                </div>
                <div className="flex min-h-0 flex-1 flex-col">
                  {!preview || preview.path !== selectedMatch.path ? (
                    <div className="app-global-search-empty"><Spin /></div>
                  ) : preview.error ? (
                    <div className="app-global-search-empty flex-col gap-3" role="alert">
                      <p>{preview.error}</p>
                      {preview.sizeLimited && <Button onClick={() => { void openExternalPreview(); }}>{t("common.openInAssociatedApp")}</Button>}
                    </div>
                  ) : (
                    <Suspense fallback={<div className="app-global-search-empty"><Spin /></div>}>
                      <MonacoTextEditor
                        key={selectedMatch.path}
                        filePath={`search-preview:///${selectedMatch.path.replace(/\\/g, "/")}`}
                        value={preview.content}
                        readOnly
                        onChange={() => {}}
                        revealTarget={previewTarget}
                        focusOnReveal={false}
                      />
                    </Suspense>
                  )}
                </div>

              </>
            ) : null}
          </div>
        </div>
        )}
        <div className="app-global-search-footer">
          <span className="app-global-search-status" data-error={error ? "true" : "false"} title={footerText}>{footerText}</span>
          <div className="app-global-search-keys">
            <span><kbd>↑</kbd><kbd>↓</kbd> {t("globalSearch.navigate")}</span>
            <span><kbd>↵</kbd> {t("globalSearch.open")}</span>
            <span><kbd>Shift</kbd><kbd>↵</kbd> {t("globalSearch.newLine")}</span>
            <span><kbd>Ctrl+↵</kbd> {t("globalSearch.keepOpen")}</span>
            <span><kbd>Esc</kbd> {t("globalSearch.close")}</span>
          </div>
        </div>
      </div>
    </Modal>
  );
}

export default GlobalTextSearchDialog;
