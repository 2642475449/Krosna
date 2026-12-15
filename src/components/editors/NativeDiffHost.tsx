import { useLayoutEffect, useRef, useState, type RefObject } from "react";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import type { DiffNavigationDirection } from "@/lib/gitDiffNavigation";
import { createNativeDiffSession, type HunkHandler, type DiffNavigation, type NativeDiffInput } from "@/lib/nativeDiff";
import { observeNativeSurface } from "@/lib/nativeSurface";
import { useAppStore } from "@/store";

interface NativeDiffHostProps extends NativeDiffInput {
  onHunk?: HunkHandler;
  isActive: boolean;
  tabId?: string;
  fontSize: number;
  resume: RefObject<number>;
  find: RefObject<(() => void) | null>;
  move: RefObject<((direction: DiffNavigationDirection) => void) | null>;
  onNavigation: (navigation: DiffNavigation) => void;
  onError: (error: unknown) => void;
}

function handleShortcut(tabId: string | undefined, action: "close" | "nextTab" | "previousTab") {
  if (!tabId) return;
  const state = useAppStore.getState();
  const tab = state.tabsById[tabId];
  if (tab?.kind !== "diff" && tab?.kind !== "file-history") return;
  const pane = Object.values(state.panesById).find(p => p.activeTabId === tabId);
  if (!pane) return;
  if (pane.id !== state.activePaneId) state.setActiveSession(tabId, pane.id);
  if (action === "close") {
    if (tab.closable) state.closeTab(tabId, pane.id);
    return;
  }
  const step = action === "nextTab" ? 1 : -1;
  const i = pane.tabIds.indexOf(tabId);
  state.openTab(pane.tabIds[(i + step + pane.tabIds.length) % pane.tabIds.length]);
}

export default function NativeDiffHost({
  path, original, modified, sideBySide, ignoreTrim, hunkStaged, onHunk, isActive, fontSize, tabId, resume, find, move, onNavigation, onError,
}: NativeDiffHostProps) {
  const { t } = useTranslation();
  const locale = useAppStore(s => s.language ?? "en");
  const ligatures = useAppStore(s => s.nativeEditorLigatures ?? false);
  const element = useRef<HTMLDivElement>(null);
  const session = useRef<ReturnType<typeof createNativeDiffSession> | null>(null);
  const [loading, setLoading] = useState(true);
  const showLoading = useDelayedLoading(isActive && loading);
  const callbacks = useRef({ tabId, onNavigation, onError, onHunk });
  useLayoutEffect(() => { callbacks.current = { tabId, onNavigation, onError, onHunk }; });

  useLayoutEffect(() => {
    setLoading(true);
    callbacks.current.onNavigation({ count: 0, index: -1, added: 0, removed: 0 });
    const current = createNativeDiffSession({ path, original, modified, sideBySide, hunkStaged, ...(ignoreTrim && { ignoreTrim }) },
      navigation => { setLoading(false); callbacks.current.onNavigation(navigation); },
      key => handleShortcut(callbacks.current.tabId, key),
      error => callbacks.current.onError(error), resume.current,
      (...args) => callbacks.current.onHunk?.(...args));
    session.current = current;
    find.current = current.find;
    move.current = current.move;
    return () => {
      find.current = null;
      move.current = null;
      session.current = null;
      current.dispose();
    };
  }, [path, original, modified, sideBySide, ignoreTrim, hunkStaged, resume, find, move]);

  useLayoutEffect(() => {
    if (!element.current || !session.current) return;
    return observeNativeSurface(element.current, isActive, { fontSize, locale, ligatures, recovery: false }, session.current.update);
  }, [path, original, modified, sideBySide, ignoreTrim, hunkStaged, isActive, fontSize, locale, ligatures]);

  return (
    <div ref={element} data-native-diff-host role="group" aria-label={path} aria-busy={loading}
      className="grid min-h-0 min-w-0 flex-1 place-items-center overflow-hidden">
      {showLoading && <span role="status" className="text-xs text-[var(--cs-text-secondary)]">{t("gitFileHistory.loadingDiff")}</span>}
    </div>
  );
}
