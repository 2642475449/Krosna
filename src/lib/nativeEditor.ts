import { invoke } from "@tauri-apps/api/core";

const palette = [
  "code-keyword", "code-string", "code-number", "code-type", "code-function", "code-annotation",
  "code-comment", "bg-card-solid", "text-primary", "text-tertiary", "bg-active", "primary",
] as const;
const fallback = [
  0x2546c7, 0xa33219, 0x097954, 0x0e7490, 0x8b4513, 0x9333ea, 0x6b7280,
  0xffffff, 0x20242c, 0x596b88, 0xe5eafa, 0x4263eb,
];

export function nativeEditorConfig(fontSize: number, line: number, style: Pick<CSSStyleDeclaration, "getPropertyValue">) {
  const colors = palette.map((name, index) => {
    const value = style.getPropertyValue("--cs-" + name).trim();
    return /^#[\da-f]{6}$/i.test(value) ? Number.parseInt(value.slice(1), 16) : fallback[index];
  });
  return {
    colors, dark: (colors[7] >> 16) < 128,
    font_size: Number.isFinite(fontSize) ? fontSize : 13,
    line: Number.isSafeInteger(line) && line > 0 ? line : 1,
  };
}

export function canUseNativeEditor() {
  return typeof window !== "undefined" && "__TAURI_INTERNALS__" in window && /^Win/i.test(navigator.platform);
}

export interface NativeEditorRect {
  x: number;
  y: number;
  width: number;
  height: number;
}

export interface NativeEditorBounds extends NativeEditorRect {
  visible: boolean;
  occlusions?: NativeEditorRect[];
}

interface Frame {
  active: boolean;
  bounds: NativeEditorBounds;
  config: ReturnType<typeof nativeEditorConfig> & { locale: string; recovery: boolean };
  reveal?: { requestId: string; lineNumber: number; startColumn?: number } | null;
  focusOnReveal: boolean;
}

// One serial IPC queue per mounted view. Retain only the newest geometry while
// the editor is loading or a resize is in flight. A late attach starts hidden.
export function createNativeEditorSession(
  projectPath: string, path: string, onReady: () => void, onError: (error: string) => void,
) {
  const viewId = crypto.randomUUID();
  let frame: Frame;
  let sentBounds = "";
  let sentConfig = "";
  let revealed: string | undefined;
  let focus = false;
  let attempted = false;
  let ready = false;
  let disposed = false;
  let busy = false;

  async function flush() {
    try {
      if (!attempted && !disposed && frame.active) {
        attempted = true;
        const bounds = { ...frame.bounds, visible: false };
        const { config } = frame;
        await invoke("attach_native_editor", { viewId, projectPath, path, config, bounds });
        sentBounds = JSON.stringify(bounds);
        sentConfig = JSON.stringify(config);
      }
      while (attempted && !disposed) {
        const { bounds, config, reveal, focusOnReveal } = frame;
        const boundsKey = JSON.stringify(bounds);
        const configKey = JSON.stringify(config);
        const jump = bounds.visible && reveal && revealed !== reveal.requestId;
        const takeFocus = bounds.visible && (focus || (jump && focusOnReveal));
        if (boundsKey === sentBounds && configKey === sentConfig && !jump && !takeFocus) {
          if (ready) break;
          ready = true;
          onReady();
          continue;
        }
        if (jump) revealed = reveal.requestId;
        if (takeFocus) focus = false;
        await invoke("update_native_editor", {
          viewId,
          ...(boundsKey !== sentBounds && { bounds }),
          ...(configKey !== sentConfig && { config }),
          ...(jump && { line: Math.min(0xffffffff, Math.max(1, Math.trunc(reveal.lineNumber) || 1)) }),
          ...(jump && reveal.startColumn && reveal.startColumn > 1 ? { column: Math.min(0xffffffff, Math.trunc(reveal.startColumn)) } : {}),
          ...(takeFocus && { focus: true }),
        });
        sentBounds = boundsKey;
        sentConfig = configKey;
      }
    } catch (error) {
      if (!disposed) {
        disposed = true;
        onError(error instanceof Error ? error.message : String(error));
      }
    } finally {
      busy = false;
      if (attempted && disposed) {
        try {
          await invoke("detach_native_editor", { viewId });
        } catch (error) {
          console.error("Could not detach native editor", error);
        }
      }
    }
  }

  function schedule() {
    if (busy) return;
    busy = true;
    queueMicrotask(() => void flush());
  }

  return {
    update(next: Frame, requestFocus = false) {
      if (disposed) return;
      frame = next.active ? next : { ...next, bounds: { ...next.bounds, visible: false } };
      focus = next.active && (focus || requestFocus);
      schedule();
    },
    dispose() {
      if (disposed) return;
      disposed = true;
      schedule();
    },
  };
}
