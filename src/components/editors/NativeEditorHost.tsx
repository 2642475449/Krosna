import { useLayoutEffect, useRef, useState } from "react";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { fileDocumentKey } from "@/lib/fileDocument";
import type { FileRevealTarget } from "@/lib/fileNavigation";
import { createNativeEditorSession, nativeEditorConfig, type NativeEditorBounds, type NativeEditorRect } from "@/lib/nativeEditor";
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

const hidden: NativeEditorBounds = { x: 0, y: 0, width: 0, height: 0, visible: false };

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

// A WebView overlay cannot cover a sibling HWND with z-index. Include pointer-
// transparent surfaces (tooltips and drag images) that hit testing cannot see.
const overlays = [
  "dialog[open]", "[aria-modal=true]", "[role=dialog]", "[role=menu]", "[role=listbox]", "[role=tooltip]",
  ".ant-modal-wrap", ".ant-modal-mask", ".ant-drawer-mask", ".ant-drawer-content-wrapper",
  ".ant-dropdown", ".ant-popover", ".ant-tooltip", ".ant-select-dropdown", ".ant-picker-dropdown",
  ".ant-notification-notice", ".ant-message-notice", ".ant-image-preview-wrap", ".ant-menu-submenu-popup",
  ".app-overlay-surface", ".app-file-drag-preview", ".fixed", "[style*='position: fixed']",
].join(",");

function withOcclusions(host: HTMLElement, bounds: NativeEditorBounds, dpr: number): NativeEditorBounds {
  if (document.querySelector('[data-dragging=true], .app-file-drag-preview')) return hidden;
  const { x, y, width, height } = bounds;
  const candidates = new Set(document.querySelectorAll<HTMLElement>(overlays));
  // Hit testing catches other custom overlays, including nested portals. Leave
  // room for the narrow split-pane resize handles at the edges.
  const dx = Math.min(width / 3, 6 * dpr);
  const dy = Math.min(height / 3, 6 * dpr);
  for (const offsetX of [dx, width / 2, width - dx]) {
    for (const offsetY of [dy, height / 2, height - dy]) {
      const hit = document.elementFromPoint?.((x + offsetX) / dpr, (y + offsetY) / dpr);
      if (!hit || host.contains(hit) || hit.contains(host)) continue;
      const overlay = hit.closest<HTMLElement>(overlays) ?? hit.closest<HTMLElement>(".absolute") ?? hit;
      if (overlay instanceof HTMLElement) candidates.add(overlay);
    }
  }

  const occlusions: NativeEditorRect[] = [];
  for (const element of candidates) {
    if (element.contains(host) || host.contains(element)) continue;
    const rect = element.getBoundingClientRect();
    const left = Math.max(0, Math.floor(rect.left * dpr) - x);
    const top = Math.max(0, Math.floor(rect.top * dpr) - y);
    const right = Math.min(width, Math.ceil(rect.right * dpr) - x);
    const bottom = Math.min(height, Math.ceil(rect.bottom * dpr) - y);
    if (!rect.width || !rect.height || right <= left || bottom <= top) continue;
    const style = getComputedStyle(element);
    if (style.visibility === "hidden" || style.display === "none" || style.opacity === "0" ||
        element.checkVisibility?.({ checkOpacity: true, checkVisibilityCSS: true }) === false) continue;
    // Fixed backdrops and idle portal roots can occupy the entire viewport
    // behind the workspace. Only punch holes for visible foreground surfaces.
    const hit = document.elementFromPoint?.((x + (left + right) / 2) / dpr, (y + (top + bottom) / 2) / dpr);
    if (hit && host.contains(hit) && style.pointerEvents !== "none") continue;
    if (left === 0 && top === 0 && right === width && bottom === height) {
      if (style.pointerEvents === "none" && element.matches(".fixed") && !element.matches("[role=dialog]")) continue;
      return hidden;
    }
    if (occlusions.some((r) => r.x <= left && r.y <= top && r.x + r.width >= right && r.y + r.height >= bottom)) continue;
    occlusions.push({ x: left, y: top, width: right - left, height: bottom - top });
    if (occlusions.length > 128) return hidden;
  }
  return occlusions.length ? { ...bounds, occlusions } : bounds;
}

export function nativeEditorBounds(host: HTMLElement): NativeEditorBounds {
  if (!host.isConnected || document.hidden || host.closest("[hidden], [inert], [aria-hidden=true]")) return hidden;
  const rect = host.getBoundingClientRect();
  let left = Math.max(0, rect.left);
  let top = Math.max(0, rect.top);
  let right = Math.min(window.innerWidth, rect.right);
  let bottom = Math.min(window.innerHeight, rect.bottom);
  for (let node: HTMLElement | null = host; node; node = node.parentElement) {
    const style = getComputedStyle(node);
    if (style.display === "none" || style.visibility === "hidden" || style.opacity === "0") return hidden;
    if (node === host) continue;
    const clipX = /^(hidden|clip|auto|scroll)$/.test(style.overflowX || style.overflow);
    const clipY = /^(hidden|clip|auto|scroll)$/.test(style.overflowY || style.overflow);
    if (!clipX && !clipY) continue;
    const clip = node.getBoundingClientRect();
    if (clipX) {
      left = Math.max(left, clip.left + node.clientLeft);
      right = Math.min(right, clip.left + node.clientLeft + node.clientWidth);
    }
    if (clipY) {
      top = Math.max(top, clip.top + node.clientTop);
      bottom = Math.min(bottom, clip.top + node.clientTop + node.clientHeight);
    }
  }
  if (right <= left || bottom <= top) return hidden;
  const dpr = window.devicePixelRatio || 1;
  const x = Math.round(left * dpr);
  const y = Math.round(top * dpr);
  const width = Math.round(right * dpr) - x;
  const height = Math.round(bottom * dpr) - y;
  return width && height ? withOcclusions(host, { x, y, width, height, visible: true }, dpr) : hidden;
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
    const readConfig = () => ({
      ...nativeEditorConfig(fontSize, 1, getComputedStyle(element)),
      locale: locale.replace("_", "-"), recovery, ligatures,
    });
    let config = readConfig();
    let dragging = false;
    let raf = 0;
    const measure = (requestFocus = false) => {
      const bounds = isActive && !dragging ? nativeEditorBounds(element) : hidden;
      current.update({ active: isActive, bounds, config, reveal: revealTarget, focusOnReveal }, requestFocus);
    };
    measure();
    if (!isActive) return;
    focus.current = () => measure(true);
    const motion = new Set<Element>();
    const schedule = () => {
      if (!raf) raf = requestAnimationFrame(() => {
        raf = 0;
        measure();
        for (const node of motion) {
          if (!node.isConnected || !node.getAnimations?.().some((animation) =>
            animation.playState === "running" && animation.effect?.getTiming().iterations !== Infinity)) motion.delete(node);
        }
        if (motion.size) schedule();
      });
    };
    const size = new ResizeObserver(schedule);
    for (let node: HTMLElement | null = element; node; node = node.parentElement) size.observe(node);
    const observer = new MutationObserver((records) => {
      let changed = false;
      for (const record of records) {
        const node = record.target;
        if (!(node instanceof Element) || node.closest(".xterm, .app-terminal-surface, .cm-content, .app-statusbar")) continue;
        if (record.attributeName === "data-theme") config = readConfig();
        changed = true;
      }
      if (changed) schedule();
    });
    observer.observe(document.documentElement, {
      attributes: true, childList: true, subtree: true,
      attributeFilter: ["style", "class", "hidden", "inert", "aria-hidden", "open", "data-theme", "data-dragging", "data-active"],
    });

    const events = new AbortController();
    const options = { capture: true, passive: true, signal: events.signal };
    const watchDpr = () => {
      window.matchMedia("(resolution: " + window.devicePixelRatio + "dppx)")
        .addEventListener("change", () => { watchDpr(); schedule(); }, { ...options, once: true });
    };
    watchDpr();
    window.addEventListener("resize", schedule, options);
    window.addEventListener("scroll", (event) => {
      if (!(event.target instanceof Element) || event.target.contains(element) || event.target.closest(overlays)) schedule();
    }, options);
    for (const name of ["transitionstart", "animationstart"]) {
      window.addEventListener(name, (event) => {
        const node = event.target;
        if (!(node instanceof Element) || (!node.contains(element) && !node.closest(overlays))) return;
        motion.add(node);
        schedule();
      }, options);
    }
    document.addEventListener("visibilitychange", () => measure(), options);
    const startDrag = () => { dragging = true; measure(); };
    window.addEventListener("dragstart", startDrag, options);
    window.addEventListener("dragenter", startDrag, options);
    const endDrag = () => { dragging = false; schedule(); };
    window.addEventListener("dragleave", (event) => { if (!event.relatedTarget) endDrag(); }, options);
    window.addEventListener("drop", endDrag, options);
    window.addEventListener("dragend", endDrag, options);
    return () => {
      focus.current = null;
      events.abort();
      observer.disconnect();
      size.disconnect();
      if (raf) cancelAnimationFrame(raf);
    };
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
