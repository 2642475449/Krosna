import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { getAdjacentDiffIndex, type DiffNavigationDirection } from "./gitDiffNavigation";
import type { SurfaceFrame } from "./nativeSurface";

export type HunkRange = [number, number, number, number];
export type HunkAction = "revert" | "stage" | "unstage" | "menu";
export type HunkHandler = (action: HunkAction, range: HunkRange, x: number, y: number) => void;

export interface NativeDiffInput {
  hunkStaged?: boolean;
  ignoreTrim?: boolean;
  path: string;
  original: string;
  modified: string;
  sideBySide: boolean;
}

interface Summary {
  lines?: number[];
  count: number;
  added: number;
  removed: number;
}

export interface DiffNavigation extends Summary {
  index: number;
}

interface DiffStatus {
  hunk?: { action: HunkAction; range: HunkRange; x: number; y: number };
  viewId: string;
  index?: number;
  error?: string;
  shortcut?: "close" | "nextTab" | "previousTab";
}

// Serialise creation, geometry, navigation and teardown. Opening is deferred
// to a microtask so a discarded StrictMode mount never copies the documents.
export function createNativeDiffSession(
  input: NativeDiffInput,
  publish: (navigation: DiffNavigation) => void,
  shortcut: (key: NonNullable<DiffStatus["shortcut"]>) => void,
  fallback: (error: unknown) => void,
  initialIndex = 0,
  onHunk?: HunkHandler,
) {
  const viewId = crypto.randomUUID();
  let frame: SurfaceFrame;
  let stop: UnlistenFn | undefined;
  let attempted = false;
  let disposed = false;
  let busy = false;
  let sentBounds = "";
  let sentConfig = "";
  let summary: Summary | undefined;
  let index = -1;
  let findPending = false;
  let pending: number | undefined;

  function schedule() {
    if (busy) return;
    busy = true;
    queueMicrotask(() => void flush());
  }

  function dispose() {
    if (disposed) return;
    disposed = true;
    schedule();
  }

  function fail(error: unknown) {
    if (disposed) return;
    dispose();
    fallback(error);
  }

  function status(event: DiffStatus) {
    if (disposed || event.viewId !== viewId) return;
    if (event.error) return fail(event.error);
    if (event.hunk && frame.active && frame.bounds.visible && input.hunkStaged != null) {
      const { action, range, x, y } = event.hunk;
      onHunk?.(action, range, x / window.devicePixelRatio, y / window.devicePixelRatio);
    }
    if (event.shortcut && frame.active && frame.bounds.visible) shortcut(event.shortcut);
    if (event.index == null || pending != null || !Number.isInteger(event.index)) return;
    if (event.index !== index && event.index >= 0 && (!summary || event.index < summary.count)) {
      index = event.index;
      if (summary) publish({ ...summary, index });
    }
  }

  async function flush() {
    try {
      if (!disposed && frame.active && !attempted) {
        stop ??= await listen<DiffStatus>("native-diff-status", ({ payload }) => status(payload),
          { target: getCurrentWindow().label });
        if (disposed || !frame.active) return;
        const { config } = frame;
        attempted = true;
        summary = await invoke<Summary>("open_native_diff", { viewId, ...input, config });
        if (disposed) return;
        sentConfig = JSON.stringify(config);
        index = summary.count ? Math.min(summary.count - 1, Math.max(index, initialIndex)) : -1;
        if (index > 0) pending = index;
        publish({ ...summary, index });
      }
      while (!disposed && summary) {
        const { bounds, config } = frame;
        const boundsKey = JSON.stringify(bounds);
        const configKey = JSON.stringify(config);
        const jump = bounds.visible ? pending : undefined;
        const find = bounds.visible && findPending;
        if (!find && boundsKey === sentBounds && configKey === sentConfig && jump == null) break;
        if (find) findPending = false;
        if (jump != null) pending = undefined;
        await invoke<void>("update_native_diff", {
          viewId,
          ...(boundsKey !== sentBounds && { bounds }),
          ...(configKey !== sentConfig && { config }),
          ...(find && { findRight: !!input.modified }),
          ...(jump != null && { index: jump }),
        });
        sentBounds = boundsKey;
        sentConfig = configKey;
      }
    } catch (error) {
      fail(error);
    } finally {
      busy = false;
      if (disposed) {
        try { stop?.(); } catch (error) { console.error("Could not unsubscribe native diff", error); }
        if (attempted) {
          try { await invoke<void>("close_native_diff", { viewId }); }
          catch (error) { console.error("Could not close native diff", error); }
        }
      }
    }
  }

  return {
    update(next: SurfaceFrame) {
      if (disposed) return;
      frame = next;
      schedule();
    },
    find() {
      if (disposed || !frame.active) return;
      findPending = true;
      schedule();
    },
    move(direction: DiffNavigationDirection) {
      if (disposed || !summary || !frame.active) return;
      const next = getAdjacentDiffIndex(index, summary.count, direction);
      if (next === index) return;
      pending = index = next;
      publish({ ...summary, index });
      schedule();
    },
    dispose,
  };
}
