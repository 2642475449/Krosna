import { useShortcutStore } from "@/store/slices/shortcutSlice";
import { createDoubleShiftMatcher, getAppShortcut } from "@/lib/appShortcuts";
import { matchesShortcut, formatShortcutDisplay } from "@/lib/shortcut";
import { SearchOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useId, useMemo, useRef, useState } from "react";
import type { CSSProperties } from "react";
import { flushSync } from "react-dom";
import { Input, Modal, Spin } from "antd";
import type { InputRef } from "antd";
import { validateProjectRecentFiles } from "@/lib/api";
import { requestFileNavigation } from "@/lib/fileNavigation";
import { revealExplorerPath } from "@/lib/explorer";
import { getFileIcon } from "@/lib/fileIcon";
import { shouldIgnoreShortcut } from "@/hooks/useKeyboardShortcuts";
import { useAppStore } from "@/store";
import { useTranslation } from "react-i18next";
import { useProjectEntrySearch } from "./useProjectEntrySearch";
import { ProjectEntryHighlight } from "./ProjectEntryHighlight";
import {
  buildDefaultQuickSearchItems,
  getParentPath,
  loadRecentQuickSearchPaths,
  parseQuickSearchQuery,
  pathDedupeKey,
  recordRecentQuickSearchPaths,
  saveRecentQuickSearchPaths,
  type QuickSearchItem,
} from "./titleBarQuickSearchItems";

const NO_RECENT_PATHS: string[] = [];
const NO_ITEMS: QuickSearchItem[] = [];
const RESULT_SETTLE_MS = 140;

interface RecentFileCheck {
  projectPath: string;
  source: string[];
  files: string[];
  failed: boolean;
}

function TitleBarQuickSearch() {
  const searchShortcut = useShortcutStore((s) => getAppShortcut(s.overrides, "searchEverywhere"));
  const { t } = useTranslation();
  const currentProject = useAppStore((s) => s.currentProject);
  const tabsById = useAppStore((s) => s.tabsById);
  const openFileTab = useAppStore((s) => s.openFileTab);
  const projectPath = currentProject?.path;
  const [dialogState, setDialogState] = useState<"closed" | "open" | "closing">("closed");
  const open = dialogState === "open";
  const [query, setQuery] = useState("");
  const { keyword, line } = parseQuickSearchQuery(query);
  const searchKey = open && projectPath && keyword
    ? JSON.stringify([projectPath, keyword, line !== undefined])
    : "";
  const [settledKey, setSettledKey] = useState("");
  const search = useProjectEntrySearch(
    open ? projectPath : undefined,
    keyword,
    line !== undefined,
  );
  const [selectedPath, setSelectedPath] = useState<string | null>(null);
  const [history, setHistory] = useState<{ projectPath: string; paths: string[] } | null>(null);
  const [recentCheck, setRecentCheck] = useState<RecentFileCheck | null>(null);
  const [shown, setShown] = useState<{ projectPath: string; items: QuickSearchItem[]; total: number } | null>(null);
  const tabHistory = useRef<{ projectPath: string; activations: Map<string, number> } | null>(null);
  const inputRef = useRef<InputRef | null>(null);
  const resultListRef = useRef<HTMLDivElement | null>(null);
  const pointerPosition = useRef<{ x: number; y: number } | null>(null);
  const queuedNavigation = useRef(0);
  const listId = useId();

  useEffect(() => {
    if (!projectPath) {
      tabHistory.current = null;
      return;
    }
    const previous = tabHistory.current?.projectPath === projectPath ? tabHistory.current.activations : null;
    const tabs = Object.values(tabsById).filter((tab) => tab.kind === "file");
    const activations = new Map(tabs.map((tab) => [pathDedupeKey(tab.resourceId), tab.lastActivatedAt]));
    tabHistory.current = { projectPath, activations };
    const paths = tabs
      .filter((tab) => previous?.get(pathDedupeKey(tab.resourceId)) !== tab.lastActivatedAt)
      .sort((left, right) => right.lastActivatedAt - left.lastActivatedAt)
      .map((tab) => tab.resourceId);
    if (!previous) {
      const savedPaths = loadRecentQuickSearchPaths(projectPath);
      setHistory({ projectPath, paths: recordRecentQuickSearchPaths(projectPath, savedPaths, paths) });
    } else if (paths.length) {
      setHistory({ projectPath, paths: recordRecentQuickSearchPaths(projectPath, paths) });
    }
  }, [projectPath, tabsById]);

  const recentPaths = history?.projectPath === projectPath ? history?.paths ?? NO_RECENT_PATHS : NO_RECENT_PATHS;
  useEffect(() => {
    if (!open || !projectPath || recentPaths.length === 0) return;
    let active = true;
    void validateProjectRecentFiles(projectPath, recentPaths).then(
      (files) => {
        if (!active) return;
        const retained = new Set(files);
        const rejected = new Set(recentPaths.filter((path) => !retained.has(path)).map(pathDedupeKey));
        if (rejected.size) {
          const stored = loadRecentQuickSearchPaths(projectPath);
          saveRecentQuickSearchPaths(projectPath, stored.filter((path) => !rejected.has(pathDedupeKey(path))));
          setHistory((current) => current?.paths === recentPaths ? { projectPath, paths: files } : current);
        }
        setRecentCheck({ projectPath, source: rejected.size ? files : recentPaths, files, failed: false });
      },
      () => {
        if (active) setRecentCheck({ projectPath, source: recentPaths, files: NO_RECENT_PATHS, failed: true });
      },
    );
    return () => { active = false; };
  }, [open, projectPath, recentPaths]);

  const checkedRecent = recentCheck?.projectPath === projectPath && recentCheck?.source === recentPaths
    ? recentCheck : null;
  const pending = keyword ? search.pending : Boolean(open && recentPaths.length && !checkedRecent);
  const updating = pending || searchKey !== settledKey;

  const currentItems = useMemo<QuickSearchItem[]>(() => {
    if (!projectPath) return NO_ITEMS;
    if (!keyword) {
      return buildDefaultQuickSearchItems(projectPath, checkedRecent?.files ?? NO_RECENT_PATHS);
    }
    return search.entries.map((entry) => ({
      ...entry,
      key: entry.path,
      parentPath: getParentPath(entry.relativePath),
    }));
  }, [projectPath, keyword, checkedRecent, search.entries]);
  const currentTotal = keyword ? search.total : currentItems.length;
  const previous = shown?.projectPath === projectPath ? shown : null;
  const visibleItems = updating ? previous?.items ?? NO_ITEMS : currentItems;
  const total = updating ? previous?.total ?? 0 : currentTotal;
  const activeIndex = Math.max(0, visibleItems.findIndex((item) => item.path === selectedPath));

  useEffect(() => {
    if (!searchKey) {
      setSettledKey("");
      return;
    }
    const timer = window.setTimeout(() => setSettledKey(searchKey), RESULT_SETTLE_MS);
    return () => window.clearTimeout(timer);
  }, [searchKey]);

  useEffect(() => {
    if (open && projectPath && !updating) {
      setShown({ projectPath, items: currentItems, total: currentTotal });
    }
  }, [open, projectPath, updating, currentItems, currentTotal]);

  const openSearch = useCallback(() => {
    // Commit the shortcut before the next native key can reach the editor or terminal.
    flushSync(() => setDialogState("open"));
  }, []);

  const closeSearch = useCallback(() => {
    pointerPosition.current = null;
    queuedNavigation.current = 0;
    setDialogState((current) => current === "open" ? "closing" : current);
    setRecentCheck(null);
    setShown(null);
    setSettledKey("");
    setQuery("");
    setSelectedPath(null);
  }, []);

  const handleOpenItem = useCallback(
    (item: QuickSearchItem) => {
      if (item.kind === "directory") {
        revealExplorerPath(item.path, "directory");
      } else {
        if (projectPath && openFileTab(item.path, { preview: false })) {
          setHistory({ projectPath, paths: recordRecentQuickSearchPaths(projectPath, [item.path]) });
          if (line !== undefined) {
            requestFileNavigation({
              path: item.path,
              lineNumber: line,
              startColumn: 1,
              endColumn: 1,
              requestId: crypto.randomUUID(),
            });
          }
        }
      }
      closeSearch();
    },
    [closeSearch, line, openFileTab, projectPath]
  );

  const focusSearchInput = useCallback(() => {
    const input = inputRef.current;
    if (input?.input && input.input !== document.activeElement) {
      input.focus({ preventScroll: true });
    }
  }, []);

  useEffect(() => {
    if (open) focusSearchInput();
  }, [open, focusSearchInput]);

  useEffect(() => {
    if (updating || !visibleItems.length || !queuedNavigation.current) return;
    const offset = queuedNavigation.current;
    queuedNavigation.current = 0;
    const length = visibleItems.length;
    setSelectedPath(visibleItems[((offset % length) + length) % length].path);
  }, [updating, visibleItems]);

  useEffect(() => {
    const activeRow = resultListRef.current?.querySelector<HTMLElement>(
      `[data-quick-search-index="${activeIndex}"]`
    );
    activeRow?.scrollIntoView({ block: "nearest" });
  }, [activeIndex, visibleItems]);

  useEffect(() => {
    const doubleShift = createDoubleShiftMatcher();
    function handleKey(event: KeyboardEvent) {
      if (event.isComposing || useShortcutStore.getState().recordingAction) return;
      const target = event.target;
      const isEditorOrTerminal = target instanceof HTMLElement && !!target.closest(".monaco-editor, .xterm");
      const isEditableTarget = !isEditorOrTerminal && shouldIgnoreShortcut(event);
      const matches = searchShortcut === "Double Shift"
        ? doubleShift(event, Date.now())
        : event.type === "keydown" && !event.repeat && matchesShortcut(event, searchShortcut);
      if (!open && !isEditableTarget && matches) {
        event.preventDefault();
        event.stopPropagation();
        openSearch();
        return;
      }
      if (event.type === "keydown" && open && !shouldIgnoreShortcut(event) && event.key === "Escape") {
        event.preventDefault();
        event.stopPropagation();
        closeSearch();
      }
    }
    function handleMouse(event: MouseEvent) {
      if (open || useShortcutStore.getState().recordingAction || !matchesShortcut(event, searchShortcut)) return;
      event.preventDefault();
      event.stopPropagation();
      openSearch();
    }
    document.addEventListener("mousedown", handleMouse, true);
    document.addEventListener("keydown", handleKey, true);
    document.addEventListener("keyup", handleKey, true);
    return () => {
      document.removeEventListener("mousedown", handleMouse, true);
      document.removeEventListener("keydown", handleKey, true);
      document.removeEventListener("keyup", handleKey, true);
    };
  }, [closeSearch, open, openSearch, searchShortcut]);

  const handleInputKeyDown = useCallback(
    (event: React.KeyboardEvent<HTMLInputElement>) => {
      if (event.nativeEvent.isComposing) return;
      if (event.key === "Enter") {
        event.preventDefault();
        const item = visibleItems[activeIndex];
        if (item && !updating) handleOpenItem(item);
        return;
      }
      if (event.key === "ArrowDown" || event.key === "ArrowUp") {
        event.preventDefault();
        const offset = event.key === "ArrowUp" ? -1 : 1;
        if (updating) {
          queuedNavigation.current += offset;
          return;
        }
        if (!visibleItems.length) return;
        setSelectedPath((current) => {
          const index = Math.max(0, visibleItems.findIndex((item) => item.path === current));
          const next = (index + offset + visibleItems.length) % visibleItems.length;
          return visibleItems[next].path;
        });
      }
    },
    [activeIndex, handleOpenItem, updating, visibleItems]
  );

  const count = visibleItems.length;
  const truncated = total > count;
  const viewportStyle = {
    "--app-quick-search-visible-rows": Math.min(count, 10),
  } as CSSProperties;
  const position = visibleItems.length ? activeIndex + 1 : 0;
  const status = !projectPath ? "titleBar.quickSearchNoProject"
    : search.failed ? "titleBar.quickSearchIndexUnavailable"
    : keyword ? "titleBar.quickSearchEmpty"
    : checkedRecent?.failed ? "titleBar.quickSearchRecentUnavailable" : "titleBar.quickSearchRecentEmpty";

  return (
    <>
      <button
        type="button"
        className="app-titlebar-search"
        data-active={open ? "true" : "false"}
        onClick={openSearch}
        title={`${t("titleBar.quickSearch")}${searchShortcut ? ` (${searchShortcut === "Double Shift" ? t("settings.shortcuts.doubleShift") : formatShortcutDisplay(searchShortcut)})` : ""}`}
      >
        <SearchOutlined className="text-[11px]" />
        <span className="text-[12px]">{t("titleBar.quickSearch")}</span>
      </button>

      {dialogState !== "closed" && <Modal
        open={open}
        getContainer={document.body}
        afterOpenChange={(opened) => {
          if (opened && open) focusSearchInput();
        }}
        afterClose={() => setDialogState((current) => current === "closing" ? "closed" : current)}
        footer={null}
        onCancel={closeSearch}
        closeIcon={null}
        width={760}
        className="app-quick-search"
        title={<span className="sr-only">{t("titleBar.quickSearch")}</span>}
      >
        <Input
          ref={inputRef}
          role="combobox"
          aria-label={t("titleBar.quickSearchPlaceholder")}
          aria-autocomplete="list"
          aria-expanded={visibleItems.length > 0}
          aria-controls={listId}
          aria-activedescendant={visibleItems.length && !updating ? `${listId}-${activeIndex}` : undefined}
          className="app-quick-search-input"
          variant="borderless"
          value={query}
          onChange={(event) => {
            queuedNavigation.current = 0;
            setSelectedPath(null);
            setQuery(event.target.value);
          }}
          onKeyDown={handleInputKeyDown}
          placeholder={t(projectPath ? "titleBar.quickSearchPlaceholder" : "titleBar.quickSearchNoProjectPlaceholder")}
          prefix={<span className="app-quick-search-prefix" aria-hidden="true">
            {(search.showLoading || (!keyword && pending)) ? <Spin size="small" /> : <SearchOutlined />}
          </span>}
          suffix={
            <span className="app-quick-search-count">
              {(!updating || count > 0) && (
                <>
                  <span aria-hidden="true">{`${position} / ${count}`}</span>
                  <span className="sr-only">{t("titleBar.quickSearchCount", { position, total: count })}</span>
                </>
              )}
            </span>
          }
        />
        <div className="app-quick-search-viewport" data-empty={count === 0} style={viewportStyle}>
          <div
            id={listId}
            role="listbox"
            aria-label={t("titleBar.quickSearch")}
            aria-busy={updating}
            ref={resultListRef}
            onPointerLeave={() => { pointerPosition.current = null; }}
            className="app-quick-search-results app-thin-scrollbar"
          >
            {visibleItems.map((item, index) => {
              const visual = getFileIcon(item.name, item.kind === "directory");
              return (
                <div
                  key={item.key}
                  id={`${listId}-${index}`}
                  role="option"
                  aria-selected={index === activeIndex}
                  aria-disabled={updating || undefined}
                  data-quick-search-index={index}
                  className="app-quick-search-row"
                  onPointerMove={(event) => {
                    if (updating || event.pointerType === "touch") return;
                    const { clientX: x, clientY: y } = event;
                    const previous = pointerPosition.current;
                    if (previous?.x === x && previous.y === y) return;
                    pointerPosition.current = { x, y };
                    setSelectedPath(item.path);
                  }}
                  onMouseDown={(event) => event.preventDefault()}
                  onClick={() => {
                    if (!updating) handleOpenItem(item);
                  }}
                >
                  <span className="app-quick-search-icon">{visual.icon}</span>
                  <span className="app-quick-search-name" title={item.name}>
                    <ProjectEntryHighlight text={item.name} indices={item.matchIndices?.name} />
                  </span>
                  {item.parentPath !== "." && (
                    <span className="app-quick-search-path" title={item.parentPath}>
                      <ProjectEntryHighlight text={item.parentPath} indices={item.matchIndices?.path} />
                    </span>
                  )}
                </div>
              );
            })}
          </div>
          {visibleItems.length === 0 && !updating && (
            <div className="app-quick-search-status" role="status">{t(status)}</div>
          )}
        </div>
        {truncated && (
          <div className="app-quick-search-limit" role="status">
            {t("titleBar.quickSearchLimit", { shown: count, total })}
          </div>
        )}
      </Modal>}
    </>
  );
}

export default TitleBarQuickSearch;
