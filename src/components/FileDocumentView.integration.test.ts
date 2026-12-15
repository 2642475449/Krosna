// @vitest-environment happy-dom
import { act, createElement, type ReactNode } from "react";
import { createRoot, type Root } from "react-dom/client";
import { afterEach, beforeAll, beforeEach, expect, it, vi } from "vitest";
import { EditorView } from "@codemirror/view";
import { invoke } from "@tauri-apps/api/core";
import { findFileDocument, getUnsavedFileDocuments } from "@/lib/fileDocument";
import type { NativeDocumentEvent } from "@/lib/nativeDocument";
import { useFileEditorStatusStore } from "@/store/slices/fileEditorStatus";
import type { LegacyCompatiblePreviewMode } from "@/lib/filePreviewMode";
import FileTabView from "./FileTabView";
import AuxiliaryFileView from "./AuxiliaryFileView";
import { inspectProjectFile, readProjectFile, readProjectImage, writeProjectFile, openInAssociatedApplication } from "@/lib/api";

const app = vi.hoisted(() => ({
  language: "zh_CN", editorFontSize: 14, nativeEditorRecovery: false,
  activeTheme: () => "light-glass" as const, registerFileDocument: vi.fn(), setTabDirty: vi.fn(), setTabMarkdownViewMode: vi.fn(), setSidebarCollapsed: vi.fn(),
  setActiveSidebarSection: vi.fn(), openFileTab: vi.fn(), promoteTab: vi.fn(),
  tabsById: { main: { preview: true, markdownViewMode: "preview" as LegacyCompatiblePreviewMode } },
}));
let notifyNative: (event: { payload: NativeDocumentEvent }) => void;
vi.mock("@tauri-apps/api/event", async (importOriginal) => ({
  ...await importOriginal<typeof import("@tauri-apps/api/event")>(),
  listen: vi.fn(async (name, handle) => {
    if (name === "native-editor-status") notifyNative = handle;
    return () => {};
  }),
}));
vi.mock("@tauri-apps/api/core", async (importOriginal) => ({
  ...await importOriginal<typeof import("@tauri-apps/api/core")>(), invoke: vi.fn(),
}));
vi.mock("@/store", () => ({ useAppStore: (select: (state: typeof app) => unknown) => select(app) }));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/i18n", () => ({ default: { t: (key: string, options: { limit: number }) => `${key}:${options.limit}` } }));
vi.mock("@/lib/api", () => ({
  inspectProjectFile: vi.fn(), readProjectFile: vi.fn(), writeProjectFile: vi.fn(),
  readProjectImage: vi.fn(), readProjectPdf: vi.fn(async () => new Uint8Array([1, 2, 3])),
  parseProjectTable: vi.fn(async () => ({ path: "D:/t.xlsx", name: "t.xlsx", sheets: [] })),
  parseProjectDocx: vi.fn(async () => ({ path: "D:/d.docx", name: "d.docx", markdown: "# Docx", media: {} })),
  readProjectHexChunk: vi.fn(async () => ({ path: "D:/b.bin", name: "b.bin", sizeBytes: 4, modifiedAtMs: 100, offset: 0, length: 4, dataBase64: "AQIDBA==" })),
  openInAssociatedApplication: vi.fn(async () => undefined),
}));
vi.mock("@/lib/explorer", () => ({ revealExplorerPath: vi.fn() }));
vi.mock("@/lib/officePreview", () => ({ supportsOfficePreview: (path: string) => path.endsWith(".docx") }));
vi.mock("@/components/markdown/MarkdownPreview", () => ({
  default: ({ content }: { content: string }) => createElement("article", { "data-preview": true }, content),
}));
vi.mock("@/components/editors/TextEditor", () => ({
  default: ({ value, onChange }: { value: string; onChange: (value: string) => void }) => createElement("div", null,
    createElement("pre", { "data-editor": true }, value),
    createElement("button", { onClick: () => onChange("# Edited in shared document") }, "Edit document")),
}));
vi.mock("@/components/pdf/PdfPreview", () => ({ default: () => createElement("div", { "data-pdf": true }, "PDF") }));
vi.mock("@/components/documents/OfficeFilePreview", () => ({ default: () => createElement("div", { "data-office": true }, "Office") }));
vi.mock("@/components/documents/DocxPreview", () => ({ default: () => createElement("div", { "data-docx": true }, "Docx") }));
vi.mock("@/components/documents/TablePreview", () => ({ default: ({ liveDelimitedText }: { liveDelimitedText?: string | null }) => createElement("div", { "data-table": true }, liveDelimitedText ?? "Table") }));
vi.mock("@/components/editors/PicturePreview", () => ({ default: ({ svgText }: { svgText?: string | null }) => createElement("div", { "data-picture": true }, svgText ?? "Picture") }));
vi.mock("@/components/editors/HexViewer", () => ({ default: () => createElement("div", { "data-hex": true }, "Hex") }));
vi.mock("antd", () => {
  const Pass = ({ children }: { children?: ReactNode }) => children;
  return {
    Alert: () => null, Dropdown: Pass, Tag: Pass, Spin: () => null,
    Empty: ({ description, children }: { description?: ReactNode; children?: ReactNode }) =>
      createElement("section", { "data-empty": true }, description, children),
    message: { success: vi.fn(), error: vi.fn() },
    Button: ({ children, onClick, title, "aria-label": label }: {
      children?: ReactNode; onClick?: () => void; title?: string; "aria-label"?: string;
    }) => createElement("button", { onClick, title, "aria-label": label }, children),
    Segmented: ({ options, onChange }: {
      options: { value: string; label: string }[]; onChange: (value: string) => void;
    }) => createElement("div", { "data-mode-control": true }, options.map((option) =>
      createElement("button", { key: option.value, onClick: () => onChange(option.value) }, option.label))),
  };
});

let host: HTMLDivElement;
let root: Root;
let sequence = 0;
let projectPath: string;
beforeAll(async () => { await import("./markdown/MarkdownLiveEditor"); });
beforeEach(() => {
  vi.clearAllMocks();
  vi.mocked(invoke).mockResolvedValue(undefined);
  app.tabsById.main.markdownViewMode = "preview";
  vi.stubGlobal("IS_REACT_ACT_ENVIRONMENT", true);
  projectPath = `D:/integration-${++sequence}`;
  vi.mocked(inspectProjectFile).mockImplementation(async (_project, path) => ({
    path, name: path.split("/").pop()!, kind: path.endsWith(".pdf") ? "pdf" : path.endsWith(".md") ? "text" : "binary",
    readOnly: false, modifiedAtMs: 100, sizeBytes: 42, largeFile: false,
  }));
  vi.mocked(readProjectFile).mockImplementation(async (_project, path) => ({
    path, name: path.split("/").pop()!, kind: "text", sizeBytes: 42, largeFile: false,
    content: "# Initial shared document", encoding: "utf-8", readOnly: false, modifiedAtMs: 100,
  }));
  vi.mocked(writeProjectFile).mockResolvedValue(undefined);
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});
afterEach(async () => {
  await act(async () => root.unmount());
  host.remove();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
});

function auxiliary(
  path: string,
  options?: { markdownViewMode?: LegacyCompatiblePreviewMode; onMarkdownViewModeChange?: (mode: LegacyCompatiblePreviewMode) => void },
) {
  return createElement(AuxiliaryFileView, {
    projectPath,
    path,
    active: true,
    ...options,
  });
}

it.each([["Main.java", 2048], ["large.ts", 314572800]] as const)("mounts %s inside the active tab without opening another window", async (name, sizeBytes) => {
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label: "main" } } });
  vi.spyOn(navigator, "platform", "get").mockReturnValue("Win32");
  const path = projectPath + "/" + name;
  vi.mocked(inspectProjectFile).mockResolvedValue({
    path, name, kind: "text", readOnly: sizeBytes > 1048576, largeFile: sizeBytes > 1048576,
    sizeBytes, nativeEditorRequired: sizeBytes > 16777216, modifiedAtMs: 100,
  });
  const tab = (isActive: boolean) => createElement(FileTabView, { tabId: "main", projectPath, path, isActive });
  await act(async () => root.render(tab(true)));
  expect(readProjectFile).not.toHaveBeenCalled();
  expect(host.querySelector("[data-native-editor-host]")).toBeTruthy();
  expect(host.querySelector("[data-editor]")).toBeNull();
  expect(invoke).toHaveBeenCalledWith("attach_native_editor", expect.objectContaining({
    projectPath, path, config: expect.objectContaining({ line: 1, font_size: 14 }),
  }));
  const status = { projectPath, path, dirty: true, line: 2, column: 3, crlf: true,
    insertSpaces: true, tabSize: name.endsWith(".ts") ? 2 : 4, readOnly: false, kind: "status" as const };
  act(() => notifyNative({ payload: status }));
  expect(useFileEditorStatusStore.getState().editors.main).toMatchObject({
    eol: "CRLF", readOnly: false, insertSpaces: true, tabSize: status.tabSize,
  });
  expect(app.setTabDirty).toHaveBeenCalledWith("main", true);
  expect(getUnsavedFileDocuments().some(doc => doc.path === path)).toBe(true);
  await act(async () => root.render(tab(false)));
  await act(async () => root.render(tab(true)));
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === "attach_native_editor")).toHaveLength(1);
  const doc = findFileDocument(projectPath, path)!;
  vi.mocked(invoke).mockRejectedValueOnce(new Error("disk changed"));
  await act(async () => { expect(await doc.save()).toBe(false); });
  expect(doc.store.getState().nativeDirty).toBe(true);
  await act(async () => { await findFileDocument(projectPath, path)!.save(); });
  expect(invoke).toHaveBeenCalledWith("native_editor_action", { projectPath, path, action: "save" });
  expect(writeProjectFile).not.toHaveBeenCalled();
  expect(openInAssociatedApplication).not.toHaveBeenCalled();
  act(() => notifyNative({ payload: status }));
  vi.mocked(invoke).mockImplementationOnce(async () => {
    notifyNative({ payload: { ...status, kind: "saved", dirty: false } });
    notifyNative({ payload: { ...status, column: 4 } });
  });
  await act(async () => { expect(await doc.save()).toBe(false); });
  expect(doc.store.getState().nativeDirty).toBe(true);
  await act(async () => { await doc.discardChanges(); });
  expect(doc.store.getState().nativeDirty).toBe(false);
  expect(vi.mocked(invoke).mock.calls.filter(([name]) => name === "attach_native_editor")).toHaveLength(2);
  await act(async () => root.render(null));
  expect(invoke).toHaveBeenCalledWith("detach_native_editor", expect.anything());
});

it("keeps a text file in the same tab when native startup fails", async () => {
  vi.stubGlobal("__TAURI_INTERNALS__", { metadata: { currentWindow: { label: "main" } } });
  vi.spyOn(navigator, "platform", "get").mockReturnValue("Win32");
  const path = projectPath + "/legacy.java";
  vi.mocked(inspectProjectFile).mockResolvedValue({
    path, name: "legacy.java", kind: "text", readOnly: false, largeFile: false,
    sizeBytes: 1024, modifiedAtMs: 100,
  });
  vi.mocked(invoke).mockRejectedValueOnce(new Error("unsupported encoding"));
  await act(async () => root.render(createElement(FileTabView, { tabId: "main", projectPath, path, isActive: true })));
  expect(host.querySelector("[data-native-editor-host]")).toBeNull();
  expect(host.querySelector("[data-editor]")?.textContent).toBe("# Initial shared document");
  expect(openInAssociatedApplication).not.toHaveBeenCalled();
});

it("shares one disk read and live edits between the workspace and auxiliary hosts", async () => {
  const path = `${projectPath}/report.md`;
  await act(async () => root.render(createElement("div", null,
    createElement("section", { "data-main": true }, createElement(FileTabView, { tabId: "main", projectPath, path, isActive: true })),
    createElement("section", { "data-auxiliary": true }, auxiliary(path)),
  )));
  expect(readProjectFile).toHaveBeenCalledTimes(1);
  await act(() => vi.dynamicImportSettled());
  expect(host.querySelectorAll(".cm-content")).toHaveLength(2);
  const main = host.querySelector("[data-main]")!;
  expect(main.querySelector("[data-mode-control]")).toBeNull();
  app.tabsById.main.markdownViewMode = "edit";
  await act(async () => root.render(createElement("div", null,
    createElement("section", { "data-main": true }, createElement(FileTabView, { tabId: "main", projectPath, path, isActive: true })),
    createElement("section", { "data-auxiliary": true }, auxiliary(path)),
  )));
  const edit = Array.from(main.querySelectorAll("button")).find((button) => button.textContent === "Edit document")!;
  await act(async () => edit.click());
  expect(main.querySelector("[data-editor]")?.textContent).toBe("# Edited in shared document");
  expect(EditorView.findFromDOM(host.querySelector(".cm-content")!)!.state.doc.toString()).toBe("# Edited in shared document");
  expect(app.setTabDirty).toHaveBeenCalledWith("main", true);
  expect(readProjectFile).toHaveBeenCalledTimes(1);
});

it("omits the redundant document toolbar in auxiliary file view and respects controlled markdown mode", async () => {
  const path = `${projectPath}/report.md`;
  const onModeChange = vi.fn();
  await act(async () => root.render(auxiliary(path, {
    markdownViewMode: "preview",
    onMarkdownViewModeChange: onModeChange,
  })));
  expect(host.querySelector("[data-file-document-toolbar]")).toBeNull();
  expect(host.querySelector("[data-mode-control]")).toBeNull();
  expect(host.querySelector(".cm-content")?.textContent).toContain("Initial shared document");

  await act(async () => root.render(auxiliary(path, {
    markdownViewMode: "edit",
    onMarkdownViewModeChange: onModeChange,
  })));
  expect(host.querySelector("[data-editor]")?.textContent).toBe("# Initial shared document");
});

it.each(["pdf", "docx", "xlsx", "bin"])("renders %s auxiliary files cleanly without an inline toolbar", async (extension) => {
  const path = `${projectPath}/document.${extension}`;
  await act(async () => root.render(auxiliary(path)));
  await act(() => vi.dynamicImportSettled());
  expect(host.querySelector("[data-file-document-toolbar]")).toBeNull();
  if (extension === "pdf") expect(host.querySelector("[data-pdf]")).not.toBeNull();
  if (extension === "docx") expect(host.querySelector("[data-docx]")).not.toBeNull();
  if (extension === "xlsx") expect(host.querySelector("[data-table]")).not.toBeNull();
  if (extension === "bin") expect(host.querySelector("[data-hex]")).not.toBeNull();
});

it("renders split source and live table preview for csv files", async () => {
  const path = `${projectPath}/metrics.csv`;
  vi.mocked(inspectProjectFile).mockResolvedValueOnce({
    path, name: "metrics.csv", kind: "text", readOnly: false, modifiedAtMs: 100, sizeBytes: 24, largeFile: false,
  });
  vi.mocked(readProjectFile).mockResolvedValueOnce({
    path, name: "metrics.csv", kind: "text", sizeBytes: 24, largeFile: false,
    content: "col,val\na,1", encoding: "utf-8", readOnly: false, modifiedAtMs: 100,
  });
  await act(async () => root.render(auxiliary(path, { markdownViewMode: "split" })));
  await act(() => vi.dynamicImportSettled());
  expect(host.querySelector("[data-split-preview]")).not.toBeNull();
  expect(host.querySelector("[data-editor]")?.textContent).toBe("col,val\na,1");
  expect(host.querySelector("[data-table]")?.textContent).toBe("col,val\na,1");
});


it("uses the terminal theme background for the markdown reading surface", async () => {
  await act(async () => root.render(auxiliary(`${projectPath}/background.md`)));
  expect(host.querySelector<HTMLElement>(".app-markdown-preview-shell")!.style.background).toBe("#ffffff");
});

it("writes live edits to the shared buffer immediately and saves with Ctrl+S", async () => {
  const path = `${projectPath}/live.md`;
  await act(async () => root.render(createElement("div", null,
    createElement(FileTabView, { tabId: "main", projectPath, path, isActive: true }), auxiliary(path),
  )));
  const [main, auxiliaryView] = Array.from(host.querySelectorAll<HTMLElement>(".cm-content"), el => EditorView.findFromDOM(el)!);
  await act(async () => main.dispatch({ changes: { from: main.state.doc.length, insert: "\n\nUpdated." } }));
  expect(auxiliaryView.state.doc.eq(main.state.doc)).toBe(true);
  expect(app.setTabDirty).toHaveBeenCalledWith("main", true);
  expect(writeProjectFile).not.toHaveBeenCalled();
  await act(async () => {
    main.contentDOM.dispatchEvent(new KeyboardEvent("keydown", { key: "s", ctrlKey: true, bubbles: true, cancelable: true }));
  });
  expect(writeProjectFile).toHaveBeenCalledWith(projectPath, path, "# Initial shared document\n\nUpdated.", "utf-8", expect.anything());
});

it("opens a widget link only once on Ctrl+Click inside a rendered table", async () => {
  const path = `${projectPath}/table-link.md`;
  vi.mocked(readProjectFile).mockResolvedValueOnce({
    path, name: "table-link.md", kind: "text", sizeBytes: 64, largeFile: false,
    content: "| Col |\n|---|\n| [Docs](https://example.com) |", encoding: "utf-8", readOnly: false, modifiedAtMs: 100,
  });
  await act(async () => root.render(auxiliary(path)));
  const link = host.querySelector<HTMLAnchorElement>(".app-live-table a[data-live-href]")!;
  expect(link).not.toBeNull();
  await act(async () => {
    link.dispatchEvent(new MouseEvent("mousedown", { button: 0, ctrlKey: true, bubbles: true, cancelable: true }));
    link.dispatchEvent(new MouseEvent("click", { button: 0, ctrlKey: true, bubbles: true, cancelable: true }));
  });
  expect(openInAssociatedApplication).toHaveBeenCalledTimes(1);
  expect(openInAssociatedApplication).toHaveBeenCalledWith("https://example.com");
});

it.each([{ readOnly: true, largeFile: false }, { readOnly: false, largeFile: true }])(
  "renders static Markdown for restricted documents (%o)", async flags => {
    const path = `${projectPath}/restricted.md`;
    vi.mocked(readProjectFile).mockResolvedValueOnce({ path, name: "restricted.md", kind: "text", sizeBytes: 42,
      content: "# Restricted", encoding: "utf-8", modifiedAtMs: 100, ...flags });
    await act(async () => root.render(auxiliary(path)));
    expect(host.querySelector("[data-preview]")?.textContent).toBe("# Restricted");
    expect(host.querySelector(".cm-editor")).toBeNull();
  },
);

it.each(["text", "image"] as const)("shows a localized %s preview limit and offers external opening", async (kind) => {
  const path = `${projectPath}/oversized.${kind === "text" ? "md" : "png"}`;
  vi.mocked(inspectProjectFile).mockResolvedValueOnce({
    path, name: "oversized", kind, readOnly: true, modifiedAtMs: 100,
    sizeBytes: 20 * 1024 * 1024, largeFile: true,
  });
  const code = `FILE_PREVIEW_TOO_LARGE:${kind}:16`;
  if (kind === "text") vi.mocked(readProjectFile).mockRejectedValueOnce(code);
  else vi.mocked(readProjectImage).mockRejectedValueOnce(code);

  await act(async () => root.render(auxiliary(path)));

  const empty = host.querySelector("[data-empty]")!;
  expect(empty.textContent).toContain(`filePreview.tooLarge${kind === "text" ? "Text" : "Image"}:16`);
  expect(host.textContent).not.toContain("FILE_PREVIEW_TOO_LARGE");
  expect(host.querySelector("[data-editor]")).toBeNull();
  expect(host.querySelector("[data-preview]")).toBeNull();
  const buttons = Array.from(empty.querySelectorAll<HTMLButtonElement>("button"));
  const external = buttons.find((button) => button.textContent === "common.openInAssociatedApp")!;
  expect(external).toBeDefined();
  await act(async () => external.click());
  expect(openInAssociatedApplication).toHaveBeenCalledWith(path);
});
