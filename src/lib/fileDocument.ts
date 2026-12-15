import { createStore } from "zustand/vanilla";
import {
  inspectProjectFile, readProjectFile, readProjectImage, readProjectPdf, writeProjectFile, readProjectHexChunk,
} from "@/lib/api";
import { stripAnsiEscapeSequences } from "@/lib/textContent";
import { getPreviewKind, isSvgFile } from "@/lib/filePreviewMode";
import { canUseNativeEditor } from "./nativeEditor";
import { connectNativeDocuments, nativeAction, type NativeDocumentEvent } from "./nativeDocument";

type FileStatus = Awaited<ReturnType<typeof inspectProjectFile>>;

function documentText(file: Awaited<ReturnType<typeof readProjectFile>>) {
  // An edit must never persist a presentation-only ANSI transformation.
  return !file.readOnly && !file.largeFile
    ? file.content : stripAnsiEscapeSequences(file.content);
}
export interface FileDocumentState {
  native: boolean;
  nativeDirty: boolean;
  nativeRevision: number;
  status: FileStatus | null;
  loading: boolean;
  content: string;
  savedContent: string;
  savedDiskContent: string;
  encoding: string | null;
  imageSrc: string | null;
  pdfData: Uint8Array | null;
  error: string | null;
  conflict: boolean;
  saving: boolean;
  autoSavePaused: boolean;
}

// Both hosts subscribe to the same document, including edits that are not saved yet.
export function fileDocumentKey(projectPath: string, path: string) {
  const normalize = (value: string) => {
    const windows = /^[a-z]:[\\/]/i.test(value) || value.startsWith("\\\\");
    const normalized = value.replace(/\\/g, "/").replace(/\/+$/, "");
    return windows ? normalized.toLowerCase() : normalized;
  };
  return JSON.stringify([normalize(projectPath), normalize(path)]);
}

export function createFileDocument(projectPath: string, path: string, onActivityComplete?: () => void) {
  const store = createStore<FileDocumentState>(() => ({
    status: null, loading: true, native: false, nativeDirty: false, nativeRevision: 0,
    content: "", savedContent: "", savedDiskContent: "", encoding: null,
    imageSrc: null, pdfData: null, error: null, conflict: false, saving: false, autoSavePaused: false,
  }));
  let loadInFlight: Promise<void> | null = null;
  let saveInFlight: Promise<boolean> | null = null;
  let refreshInFlight: Promise<void> | null = null;
  let generation = 0;
  let autoSavePauses = 0;
  let fallback = false;
  let nativeStatusVersion = 0;
  let attached = false;
  const dirty = () => store.getState().nativeDirty || store.getState().content !== store.getState().savedContent;
  const errorText = (error: unknown) => error instanceof Error ? error.message : String(error);

  function load(discardChanges = false): Promise<void> {
    if (loadInFlight) return loadInFlight;
    if (store.getState().saving || (dirty() && !discardChanges)) return Promise.resolve();
    const version = ++generation;
    const previous = store.getState();
    // Refresh in place: keep the preview mounted and preserve its scroll position.
    store.setState({ loading: previous.status === null, error: null });
    loadInFlight = (async () => {
      try {
        const status = await inspectProjectFile(projectPath, path);
        let patch: Partial<FileDocumentState> = { status, conflict: false, native: false };
        const preferNative = status.kind === "text" && !fallback && canUseNativeEditor() &&
          (status.nativeEditorRequired || !getPreviewKind(path));
        if (preferNative) {
          try {
            await connectNativeDocuments(dispatchNativeEvent);
          } catch (error) {
            fallback = true;
            console.warn("Native editor event subscription failed", error);
          }
        }
        if (preferNative && !fallback) {
          // The child reads its own snapshot. No full-text IPC for native documents.
          patch = { ...patch, native: true, content: "", savedContent: "", savedDiskContent: "", encoding: "utf-8" };
        } else if (status.kind === "text" && status.nativeEditorRequired) {
          // Keep this read-only excerpt out of the full-text save path. A partial final
          // code point stays buffered in the disposable decoder.
          const chunk = await readProjectHexChunk(projectPath, path, 0, 64 * 1024);
          const bytes = Uint8Array.from(atob(chunk.dataBase64), c => c.charCodeAt(0));
          const excerpt = new TextDecoder().decode(bytes, { stream: true });
          patch = { ...patch, status: { ...status, readOnly: true }, content: excerpt,
            savedContent: excerpt, savedDiskContent: "", encoding: null };
        } else if (status.kind === "text") {
          const file = await readProjectFile(projectPath, path);
          const content = documentText(file);
          patch = {
            ...patch,
            status: { ...status, readOnly: file.readOnly, sizeBytes: file.sizeBytes, largeFile: file.largeFile, modifiedAtMs: file.modifiedAtMs ?? status.modifiedAtMs },
            content, savedContent: content, savedDiskContent: file.content, encoding: file.encoding,
          };
        } else if (status.kind === "image") {
          if (isSvgFile(path)) {
            try {
              const file = await readProjectFile(projectPath, path);
              const content = documentText(file);
              patch = {
                ...patch,
                status: { ...status, readOnly: file.readOnly, sizeBytes: file.sizeBytes, largeFile: file.largeFile, modifiedAtMs: file.modifiedAtMs ?? status.modifiedAtMs },
                content, savedContent: content, savedDiskContent: file.content, encoding: file.encoding,
              };
            } catch {
              patch.imageSrc = (await readProjectImage(projectPath, path)).dataUrl;
            }
          } else {
            patch.imageSrc = (await readProjectImage(projectPath, path)).dataUrl;
          }
        } else if (status.kind === "pdf") {
          patch.pdfData = await readProjectPdf(projectPath, path);
        }
        // A user may have typed while the disk read was in flight.
        if (version === generation && store.getState().content === previous.content) store.setState(patch);
      } catch (error) {
        if (version === generation) store.setState({ error: errorText(error) });
      } finally {
        store.setState({ loading: false });
        loadInFlight = null;
        onActivityComplete?.();
      }
    })();
    return loadInFlight;
  }

  function refresh(): Promise<void> {
    if (refreshInFlight) return refreshInFlight;
    if (loadInFlight || store.getState().saving) return Promise.resolve();
    const version = generation;
    refreshInFlight = (async () => {
      try {
        const status = await inspectProjectFile(projectPath, path);
        if (version !== generation || store.getState().saving) return;
        const previousStatus = store.getState().status;
        if (status.modifiedAtMs === previousStatus?.modifiedAtMs && status.sizeBytes === previousStatus?.sizeBytes) {
          if (status.nativeEditorActive !== previousStatus?.nativeEditorActive) {
            store.setState({ status: { ...previousStatus, nativeEditorActive: status.nativeEditorActive } });
          }
          return;
        }
        if (store.getState().native && attached) {
          if (dirty()) {
            store.setState({ conflict: true });
          } else {
            await nativeAction(projectPath, path, "reload");
            if (version === generation) store.setState({ status, conflict: false, error: null });
          }
        } else if (dirty()) store.setState({ conflict: true, status: previousStatus &&
          { ...previousStatus, nativeEditorActive: status.nativeEditorActive } });
        else await load();
      } catch (error) {
        if (version === generation) store.setState({ error: errorText(error) });
      } finally {
        refreshInFlight = null;
        onActivityComplete?.();
      }
    })();
    return refreshInFlight;
  }

  function save(overwrite = false): Promise<boolean> {
    if (store.getState().autoSavePaused) return Promise.resolve(false);
    if (saveInFlight) return saveInFlight;
    if (!dirty()) return Promise.resolve(true);
    if (store.getState().native) {
      store.setState({ saving: true });
      const beforeSave = nativeStatusVersion;
      saveInFlight = nativeAction(projectPath, path, "save").then(() => {
        // An edit can arrive after the saved event but before the IPC reply.
        if (nativeStatusVersion !== beforeSave && dirty()) return false;
        store.setState({ nativeDirty: false, conflict: false, error: null });
        return true;
      }).catch((error) => {
        store.setState({ error: errorText(error) });
        return false;
      }).finally(() => {
        saveInFlight = null;
        store.setState({ saving: false });
        onActivityComplete?.();
      });
      return saveInFlight;
    }
    if (store.getState().status?.nativeEditorActive ||
        store.getState().status?.nativeEditorRequired) return Promise.resolve(false);
    if (store.getState().status?.readOnly || (store.getState().status?.kind !== "text" && !isSvgFile(path))) return Promise.resolve(false);
    const version = ++generation;
    store.setState({ saving: true });
    saveInFlight = (async () => {
      try {
        while (dirty()) {
          if (version !== generation || store.getState().autoSavePaused) return false;
          const snapshot = store.getState();
          const before = await inspectProjectFile(projectPath, path);
          if (version !== generation || store.getState().autoSavePaused) return false;
          if (before.readOnly) throw new Error("File is read-only");
          if (!overwrite && (snapshot.conflict || before.modifiedAtMs !== snapshot.status?.modifiedAtMs)) {
            store.setState({ conflict: true });
            return false;
          }
          const expected = overwrite
            ? await readProjectFile(projectPath, path)
            : { content: snapshot.savedDiskContent, encoding: snapshot.encoding ?? "utf-8" };
          if (version !== generation || store.getState().autoSavePaused) return false;
          await writeProjectFile(projectPath, path, snapshot.content, snapshot.encoding ?? undefined,
            { content: expected.content, encoding: expected.encoding });
          if (version !== generation) return false;
          // Pair the saved snapshot with metadata from the same content read.
          // A separate post-write inspect can accidentally adopt an external edit's version.
          const file = await readProjectFile(projectPath, path);
          if (version !== generation) return false;
            if (documentText(file) !== snapshot.content) {
            store.setState({ conflict: true });
            return false;
          }
          const status = {
            ...before, readOnly: file.readOnly, sizeBytes: file.sizeBytes,
            largeFile: file.largeFile, modifiedAtMs: file.modifiedAtMs,
          };
          store.setState({ status, encoding: file.encoding, savedContent: snapshot.content,
            savedDiskContent: file.content, error: null, conflict: false });
          // Explicit overwrite applies only to the conflict the user approved.
          overwrite = false;
        }
        if (typeof window !== "undefined") window.dispatchEvent(new CustomEvent("krosna:git-refresh", {
          detail: { projectPath, path },
        }));
        return true;
      } catch (error) {
        if (version === generation) {
          if (errorText(error) === "file-write-conflict") store.setState({ conflict: true, error: null });
          else store.setState({ error: errorText(error) });
        }
        return false;
      } finally {
        store.setState({ saving: false });
        saveInFlight = null;
        onActivityComplete?.();
      }
    })();
    return saveInFlight;
  }

  function pauseAutoSave() {
    autoSavePauses += 1;
    store.setState({ autoSavePaused: true });
    let released = false;
    return () => {
      if (released) return;
      released = true;
      autoSavePauses -= 1;
      store.setState({ autoSavePaused: autoSavePauses > 0 });
    };
  }

  async function discardChanges() {
    if (store.getState().native) {
      await saveInFlight;
      await nativeAction(projectPath, path, "discard");
      // Discard destroys the shared HWND. Reattach any surviving split view.
      attached = false;
      store.setState(s => ({ nativeDirty: false, conflict: false, error: null, nativeRevision: s.nativeRevision + 1 }));
      return;
    }
    const resume = pauseAutoSave();
    ++generation;
    // Clear edits synchronously so unmount cleanup and other hosts cannot save them.
    store.setState((state) => ({ content: state.savedContent, conflict: false, error: null }));
    try {
      // Writes already sent to the OS cannot be cancelled. Stop their drain loop
      // and read the actual disk state after they settle.
      await Promise.all([saveInFlight, loadInFlight]);
      await load(true);
    } finally {
      resume();
    }
  }

  async function useWebFallback(reason: string) {
    if (dirty() || attached || fallback) {
      store.setState({ error: reason });
      return;
    }
    fallback = true;
    store.setState({ native: false, loading: true, status: null });
    await load();
  }

  function nativeEvent(event: NativeDocumentEvent) {
    if (!store.getState().native) return;
    if (event.kind === "closed") {
      attached = false;
      return;
    }
    if (event.kind === "error" || event.kind === "saveFailed") {
      if (event.message) store.setState({ error: event.message });
      return;
    }
    if (event.kind === "status") {
      nativeStatusVersion++;
      attached = true;
      if (event.dirty !== store.getState().nativeDirty) store.setState({ nativeDirty: event.dirty });
    }
    if (event.kind === "saved") {
      const version = ++generation;
      store.setState({ nativeDirty: false, conflict: false, error: null });
      void inspectProjectFile(projectPath, path).then(status => {
        if (generation !== version) return;
        store.setState({ status });
        window.dispatchEvent(new CustomEvent("krosna:git-refresh", { detail: { projectPath, path } }));
      }).catch(e => { if (version === generation) store.setState({ error: errorText(e) }); });
    }
    window.dispatchEvent(new CustomEvent("krosna:native-document", { detail: event }));
  }

  return {
    projectPath, path,
    store, load, refresh, save, pauseAutoSave, discardChanges, nativeEvent, useWebFallback,
    isBusy: () => Boolean(loadInFlight || saveInFlight || refreshInFlight),
    setContent(content: string) { store.setState({ content }); },
  };
}

const documents = new Map<string, ReturnType<typeof createFileDocument>>();
function dispatchNativeEvent(event: NativeDocumentEvent) {
  findFileDocument(event.projectPath, event.path)?.nativeEvent(event);
}
// 包括辅助栏与暂时没有挂载视图的草稿，关闭时不能只检查主工作区标签。
export function getUnsavedFileDocuments() {
  return [...documents.values()].filter((document) => {
    const state = document.store.getState();
    return state.saving || state.nativeDirty || state.content !== state.savedContent;
  }).map((document) => ({ projectPath: document.projectPath, path: document.path, document }));
}
interface FileDocumentLease {
  count: number;
  expiresAt?: number;
  timer?: ReturnType<typeof setTimeout>;
  unsubscribe?: () => void;
}
const leases = new Map<string, FileDocumentLease>();
const FILE_DOCUMENT_HANDOFF_MS = 30_000;

function stopDocumentCleanup(lease: FileDocumentLease) {
  clearTimeout(lease.timer);
  lease.timer = undefined;
  lease.unsubscribe?.();
  lease.unsubscribe = undefined;
}

function reconsiderDocumentCleanup(key: string, lease: FileDocumentLease) {
  if (leases.get(key) !== lease || lease.count > 0 || lease.expiresAt === undefined) return;
  const document = documents.get(key);
  const remaining = lease.expiresAt - Date.now();
  if (remaining > 0) {
    if (lease.timer === undefined) lease.timer = setTimeout(() => {
      lease.timer = undefined;
      reconsiderDocumentCleanup(key, lease);
    }, remaining);
    return;
  }
  const state = document?.store.getState();
  // 忙碌和未保存草稿由状态订阅、异步完成回调再次检查，不轮询，也不丢弃编辑。
  if (document?.isBusy() || state?.saving || state?.loading || state?.nativeDirty || state?.content !== state?.savedContent) return;
  stopDocumentCleanup(lease);
  documents.delete(key);
  leases.delete(key);
}
export function findFileDocument(projectPath: string, path: string) {
  return documents.get(fileDocumentKey(projectPath, path));
}
export function getFileDocument(projectPath: string, path: string) {
  const key = fileDocumentKey(projectPath, path);
  let document = documents.get(key);
  if (!document) {
    document = createFileDocument(projectPath, path, () => {
      const lease = leases.get(key);
      if (lease) reconsiderDocumentCleanup(key, lease);
    });
    documents.set(key, document);
  }
  return document;
}

export function retainFileDocument(projectPath: string, path: string) {
  const key = fileDocumentKey(projectPath, path);
  const lease: FileDocumentLease = leases.get(key) ?? { count: 0 };
  stopDocumentCleanup(lease);
  lease.expiresAt = undefined;
  lease.count += 1;
  leases.set(key, lease);
  let released = false;
  return () => {
    if (released) return;
    released = true;
    lease.count -= 1;
    if (lease.count) return;
    // 主区/辅助区交接时保留短暂缓存；过期后仍忙的文档在结束时继续回收。
    lease.expiresAt = Date.now() + FILE_DOCUMENT_HANDOFF_MS;
    lease.unsubscribe = documents.get(key)?.store.subscribe(() => reconsiderDocumentCleanup(key, lease));
    reconsiderDocumentCleanup(key, lease);
  };
}
