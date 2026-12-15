import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { getCurrentWindow } from "@tauri-apps/api/window";

export interface NativeDocumentEvent {
  projectPath: string;
  path: string;
  kind: "navigate" | "openCommit" | "status" | "saved" | "saveFailed" | "closed" | "shortcut" | "focused" | "error";
  dirty: boolean;
  line: number;
  column: number;
  crlf: boolean;
  tabSize?: number;
  insertSpaces?: boolean;
  cursorCount?: number;
  readOnly?: boolean;
  message?: string;
  repoRoot?: string;
  repoPath?: string;
}

// One listener for the whole webview, including documents temporarily unmounted
// during tab moves. Install before attaching any child so startup events are kept.
let listening: Promise<() => void> | undefined;
export function connectNativeDocuments(handle: (event: NativeDocumentEvent) => void) {
  return listening ??= listen<NativeDocumentEvent>("native-editor-status", ({ payload }) => handle(payload),
    { target: getCurrentWindow().label })
    .catch(error => { listening = undefined; throw error; });
}

if (import.meta.hot) import.meta.hot.dispose(() => { void listening?.then(stop => stop()); });

export function nativeAction(projectPath: string, path: string, action: "save" | "discard" | "reload" | "focus") {
  return invoke<void>("native_editor_action", { projectPath, path, action });
}
