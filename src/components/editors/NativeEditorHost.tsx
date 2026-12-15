import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { fileDocumentKey } from "@/lib/fileDocument";
import type { FileRevealTarget } from "@/lib/fileNavigation";
import { createNativeEditorSession } from "@/lib/nativeEditor";
import { observeNativeSurface } from "@/lib/nativeSurface";
import { useAppStore } from "@/store";

interface NativeEditorHostProps {
  projectPath: string;
  path: string;
  isActive: boolean;
  statusTabId?: string;
  revealTarget?: FileRevealTarget | null;
  focusOnReveal?: boolean;
  onReady?: () => void;
  onError: (error: string) => void;
}

export { nativeEditorBounds } from "@/lib/nativeSurface";

// A shared document has one native editing surface. The inactive copy of the
// host stays clickable underneath it so either pane can take that surface.
const activeHosts = new Map<string, Set<(shared: boolean) => void>>();

function useSharedHost(projectPath: string, path: string, active: boolean) {
  const [shared, setShared] = useState(false);
  useLayoutEffect(() => {
    if (!active) return;
    const key = fileDocumentKey(projectPath, path);
    const hosts = activeHosts.get(key) ?? new Set<(shared: boolean) => void>();
    activeHosts.set(key, hosts);
    hosts.add(setShared);
    hosts.forEach((update) => update(hosts.size > 1));
    return () => {
      hosts.delete(setShared);
      if (!hosts.size) activeHosts.delete(key);
      else hosts.forEach((update) => update(hosts.size > 1));
    };
  }, [projectPath, path, active]);
  return active && shared;
}

export default function NativeEditorHost({
  projectPath, path, isActive, statusTabId, revealTarget, focusOnReveal = true, onError, onReady,
}: NativeEditorHostProps) {
  const { t } = useTranslation();
  const shared = useSharedHost(projectPath, path, isActive);
  const [opening, setOpening] = useState(true);
  const showLoading = useDelayedLoading(isActive && opening);
  const host = useRef<HTMLDivElement>(null);
  const session = useRef<ReturnType<typeof createNativeEditorSession> | null>(null);
  const callbacks = useRef({ onError, onReady });
  const focus = useRef<(() => void) | null>(null);
  const fontSize = useAppStore((s) => s.editorFontSize ?? 13);
  const locale = useAppStore((s) => s.language ?? "en");
  const recovery = useAppStore((s) => s.nativeEditorRecovery ?? false);
  const ligatures = useAppStore((s) => s.nativeEditorLigatures ?? false);
  useLayoutEffect(() => { callbacks.current = { onError, onReady }; });

  useLayoutEffect(() => {
    setOpening(true);
    const current = createNativeEditorSession(projectPath, path,
      () => { setOpening(false); callbacks.current.onReady?.(); },
      (error) => { setOpening(false); callbacks.current.onError(error); });
    session.current = current;
    return () => {
      session.current = null;
      current.dispose();
    };
  }, [projectPath, path]);

  useLayoutEffect(() => {
    const element = host.current;
    const current = session.current;
    if (!element || !current) return;
    return observeNativeSurface(element, isActive, { fontSize, locale, recovery, ligatures },
      (frame, requestFocus) => current.update({ ...frame, reveal: revealTarget, focusOnReveal }, requestFocus), focus);
  }, [projectPath, path, isActive, fontSize, locale, recovery, ligatures, revealTarget, focusOnReveal]);

  return (
    <div
      ref={host}
      data-native-editor-host
      data-tab-id={statusTabId}
      className="grid h-full min-h-0 min-w-0 flex-1 place-items-center overflow-hidden bg-[var(--cs-bg-card-solid)]"
      role="group"
      aria-label={path}
      tabIndex={isActive && !shared ? 0 : -1}
      onFocus={() => focus.current?.()}
      onPointerDown={() => focus.current?.()}
    >
      {showLoading && <span role="status" className="text-xs text-[var(--cs-text-secondary)]">{t("fileTabs.nativeOpening")}</span>}
      {shared && !opening && (
        <button
          type="button"
          onClick={() => focus.current?.()}
          className="rounded-[var(--cs-radius-control)] border border-[var(--cs-border)] px-3 py-1.5 text-xs text-[var(--cs-text-secondary)] hover:bg-[var(--cs-bg-hover)] hover:text-[var(--cs-text-primary)]"
        >
          {t("fileTabs.nativeShowHere")}
        </button>
      )}
    </div>
  );
}
