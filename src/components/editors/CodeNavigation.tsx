import { useEffect, useRef, useState } from "react";
import { Modal, Spin } from "antd";
import { invoke } from "@tauri-apps/api/core";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store";
import { requestFileNavigation } from "@/lib/fileNavigation";
import { fileDocumentKey } from "@/lib/fileDocument";
import { normalizeRepoRelativePath } from "@/lib/gitFileHistory";
import type { NativeDocumentEvent } from "@/lib/nativeDocument";
import { navigationPath, SYMBOL_REQUEST, type SymbolQuery } from "./symbolNavigation";

type Hit = { path: string; line: number; column: number; preview: string };
type Result = { mode: "references" | "definition"; matches: Hit[]; truncated: boolean };
type Search = {
  project: string;
  source: string;
  tab: string;
  symbol: string;
  mode: Result["mode"];
  result?: Result;
  error?: "tooLarge" | "failed";
};

function current(search: Search) {
  const state = useAppStore.getState();
  return !!state.activePaneId && state.currentProject?.path === search.project &&
    state.panesById[state.activePaneId]?.activeTabId === search.tab;
}

export default function CodeNavigation() {
  const { t } = useTranslation();
  const [search, setSearch] = useState<Search>();
  const [index, setIndex] = useState(0);
  const serial = useRef(0);
  const list = useRef<HTMLDivElement>(null);
  function close() {
    serial.current++;
    setSearch(undefined);
  }
  function jump(from: Search, hit: Hit) {
    close();
    if (!current(from)) return;
    const path = navigationPath(from.project, from.source, hit.path);
    if (!path) return;
    useAppStore.getState().openFileTab(path, { preview: false });
    requestFileNavigation({
      path, lineNumber: hit.line, startColumn: hit.column,
      endColumn: hit.column + from.symbol.length, requestId: crypto.randomUUID(),
    });
  }
  useEffect(() => {
    let timer: number | undefined;
    async function run(source: string, query: SymbolQuery, root?: string) {
      const state = useAppStore.getState();
      const project = state.currentProject?.path;
      if (!project) return;
      const key = fileDocumentKey(root ?? project, source);
      const pane = Object.values(state.panesById).find(p => {
        const tab = p.activeTabId && state.tabsById[p.activeTabId];
        return tab && tab.kind === "file" && fileDocumentKey(project, tab.resourceId) === key;
      });
      if (!pane?.activeTabId) return;
      if (state.activePaneId !== pane.id) state.setActiveSession(pane.activeTabId, pane.id);
      const id = ++serial.current;
      window.clearTimeout(timer);
      setSearch(undefined);
      setIndex(0);
      const { symbol, references, line, column, content } = query;
      const from: Search = { source, project, tab: pane.activeTabId, symbol, mode: references ? "references" : "definition" };
      if (query.tooLarge) {
        setSearch({ ...from, error: "tooLarge" });
        return;
      }
      timer = window.setTimeout(() => {
        if (id === serial.current && current(from)) setSearch(from);
      }, 180);
      try {
        const result = await invoke<Result>("code_navigation", {
          projectPath: project, path: normalizeRepoRelativePath(project, source),
          symbol, line, column, references, content,
        });
        if (id !== serial.current) return;
        if (!current(from)) return close();
        if (result.mode === "definition" && result.matches.length === 1 && !result.truncated) {
          jump(from, result.matches[0]);
        } else setSearch({ ...from, mode: result.mode, result });
      } catch {
        if (id === serial.current) setSearch(current(from) ? { ...from, error: "failed" } : undefined);
      } finally {
        if (id === serial.current) window.clearTimeout(timer);
      }
    }
    function native(event: Event) {
      const data = (event as CustomEvent<NativeDocumentEvent>).detail;
      if (data.kind === "navigate" && data.message) void run(data.path, JSON.parse(data.message), data.projectPath);
    }
    function web(event: Event) {
      const { path, query } = (event as CustomEvent<{path: string; query: SymbolQuery}>).detail;
      void run(path, query);
    }
    window.addEventListener("krosna:native-document", native);
    window.addEventListener(SYMBOL_REQUEST, web);
    return () => {
      serial.current++;
      window.clearTimeout(timer);
      window.removeEventListener("krosna:native-document", native);
      window.removeEventListener(SYMBOL_REQUEST, web);
    };
  }, []);

  const result = search?.result;
  useEffect(() => {
    if (result) list.current?.focus();
  }, [result]);
  useEffect(() => {
    list.current?.children[index]?.scrollIntoView({ block: "nearest" });
  }, [index]);
  if (!search) return null;
  return (
    <Modal open width={740} footer={null} onCancel={close} focusable={{ focusTriggerAfterClose: false }}
      title={<span>{t(`codeNavigation.${search.mode}`)} <code>{search.symbol}</code> {result && <small>· {result.matches.length}</small>}</span>}>
      {search.error ? t(`codeNavigation.${search.error}`) : !result ? <Spin size="small" /> : <>
        {result.truncated && <p className="text-[var(--cs-text-secondary)]">{t("codeNavigation.partial")}</p>}
        {!result.matches.length ? t("codeNavigation.empty") :
          <div ref={list} tabIndex={0} role="listbox" aria-label={search.symbol} aria-activedescendant={`code-hit-${index}`}
            className="max-h-[55vh] overflow-auto outline-none" onKeyDown={event => {
              if (event.key === "Enter") jump(search, result.matches[index]);
              else if (event.key === "ArrowDown" || event.key === "ArrowUp") {
                const count = result.matches.length;
                setIndex(i => (i + (event.key === "ArrowDown" ? 1 : -1) + count) % count);
              } else return;
              event.preventDefault();
            }}>
            {result.matches.map((hit, i) => (
              <div role="option" aria-selected={i === index} id={`code-hit-${i}`} key={i}
                onClick={() => jump(search, hit)}
                className="cursor-pointer rounded-md px-3 py-1.5 hover:bg-[var(--cs-bg-hover)] aria-selected:bg-[var(--cs-bg-active)]">
                <div className="truncate text-xs text-[var(--cs-text-secondary)]" title={hit.path}>{hit.path} · {hit.line}:{hit.column}</div>
                <div className="truncate font-mono text-[13px]">{hit.preview}</div>
              </div>
            ))}
          </div>}
      </>}
    </Modal>
  );
}
