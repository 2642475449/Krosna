import { Fragment, Suspense, lazy, useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from "react";
import { Alert, Button, Dropdown, Empty, Segmented, Spin, Tag, message } from "antd";
import {
  EllipsisOutlined,
  FileMarkdownOutlined,
  FileOutlined,
  RightOutlined,
} from "@ant-design/icons";
import { getTerminalTheme } from "@/lib/terminalTheme";
import { openInAssociatedApplication } from "@/lib/api";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { useFileDocument } from "@/hooks/useFileDocument";
import NativeEditorHost from "@/components/editors/NativeEditorHost";
import type { NativeDocumentEvent } from "@/lib/nativeDocument";
import { fileDocumentKey } from "@/lib/fileDocument";
import { useFileEditorStatusStore } from "@/store/slices/fileEditorStatus";
import TextEditor, { type EditorViewSnapshot } from "@/components/editors/TextEditor";
import {
  consumePendingFileNavigation,
  FILE_NAVIGATION_EVENT,
  isNavigationForPath,
  type FileNavigationRequest,
  type FileRevealTarget,
} from "@/lib/fileNavigation";
import MarkdownPreview from "@/components/markdown/MarkdownPreview";
import { revealExplorerPath } from "@/lib/explorer";
import { supportsOfficePreview } from "@/lib/officePreview";
import { getFilePreviewErrorMessage, isFilePreviewSizeLimitError } from "@/lib/filePreviewError";
import {
  getPreviewFileExtension,
  getPreviewKind,
  isDocxFile,
  isSpreadsheetFile,
  isSvgFile,
  normalizePreviewMode,
  supportsPreviewModeToggle,
  type FilePreviewMode,
} from "@/lib/filePreviewMode";
import type { MarkdownViewMode } from "@/components/ui/MarkdownModeButtons";
import FilePlaceholder from "@/components/documents/FilePlaceholder";
import { useAppStore } from "@/store";
import { useTranslation } from "react-i18next";
import { isMarkdownFile } from "@/lib/fileIcon";

type FileKind = "text" | "image" | "pdf" | "binary";
const MAX_VISIBLE_BREADCRUMB_ITEMS = 4;
const OPAQUE_IMAGE_EXTENSIONS = new Set(["jpg", "jpeg", "bmp"]);

export interface FileDocumentViewProps {
  tabId?: string;
  onOpenProjectPath?: (path: string) => void;
  renderActions?: (save: () => Promise<boolean>) => ReactNode;
  markdownViewMode?: MarkdownViewMode;
  onMarkdownViewModeChange?: (mode: MarkdownViewMode) => void;
  hideToolbar?: boolean;
  projectPath: string;
  path: string;
  isActive: boolean;
}

const PdfPreview = lazy(() => import("@/components/pdf/PdfPreview"));
const MarkdownLiveEditor = lazy(() => import("@/components/markdown/MarkdownLiveEditor"));
const OfficeFilePreview = lazy(() => import("@/components/documents/OfficeFilePreview"));
const DocxPreview = lazy(() => import("@/components/documents/DocxPreview"));
const TablePreview = lazy(() => import("@/components/documents/TablePreview"));
const PicturePreview = lazy(() => import("@/components/editors/PicturePreview"));
const HexViewer = lazy(() => import("@/components/editors/HexViewer"));
const MermaidBlock = lazy(() =>
  import("@/components/markdown/MermaidBlock").then((mod) => ({ default: mod.MermaidBlock })),
);

interface FileBreadcrumbItem {
  label: string;
  path: string;
  kind: "file" | "directory";
}

function inferFileKind(path: string): FileKind {
  const normalizedPath = path.replace(/[\\/]+$/, "");
  const fileName = normalizedPath.split(/[\\/]/).filter(Boolean).pop() ?? path;
  const extension = fileName.split(".").pop()?.toLowerCase() ?? "";
  if (extension === "pdf") {
    return "pdf";
  }
  if (["png", "jpg", "jpeg", "gif", "webp", "svg", "bmp", "ico"].includes(extension)) {
    return "image";
  }
  if (
    [
      "txt", "md", "markdown", "mdx", "rst", "adoc", "json", "jsonc", "json5", "ndjson",
      "js", "mjs", "cjs", "jsx", "ts", "mts", "cts", "tsx", "vue", "svelte", "astro",
      "rs", "css", "scss", "sass", "less", "styl", "html", "htm", "xhtml", "xml", "xsd",
      "xsl", "xslt", "jsp", "jspf", "tag", "tagx", "tld", "ftl", "vm", "ejs", "erb", "hbs",
      "handlebars", "mustache", "twig", "liquid", "php", "phtml", "asp", "aspx", "cshtml", "razor",
      "yml", "yaml", "toml", "properties", "ini", "conf", "cfg", "env", "sh", "bash", "zsh",
      "fish", "ps1", "psm1", "psd1", "bat", "cmd", "log", "csv", "tsv", "sql", "py", "pyw",
      "pyi", "java", "kt", "kts", "groovy", "gradle", "scala", "go", "c", "cc", "cp", "cpp",
      "cxx", "h", "hh", "hpp", "hxx", "cs", "fs", "fsx", "vb", "swift", "m", "mm", "rb",
      "rake", "gemspec", "pl", "pm", "lua", "r", "dart", "ex", "exs", "erl", "hrl", "clj",
      "cljs", "cljc", "edn", "hs", "lhs", "jl", "nim", "zig", "sol", "lock", "mmd", "mermaid",
      "tex", "latex", "bib",
    ].includes(extension)
  ) {
    return "text";
  }
  return "binary";
}

function formatFileSize(sizeBytes: number | null): string | null {
  if (sizeBytes === null || !Number.isFinite(sizeBytes)) {
    return null;
  }

  const units = ["B", "KB", "MB", "GB"];
  let size = sizeBytes;
  let unitIndex = 0;
  while (size >= 1024 && unitIndex < units.length - 1) {
    size /= 1024;
    unitIndex += 1;
  }

  const digits = unitIndex === 0 ? 0 : size >= 10 ? 1 : 2;
  return `${size.toFixed(digits)} ${units[unitIndex]}`;
}

function joinPath(basePath: string, segments: string[]): string {
  const separator = basePath.includes("\\") ? "\\" : "/";
  const normalizedBasePath = basePath.replace(/[\\/]+$/, "");
  if (segments.length === 0) {
    return normalizedBasePath;
  }

  return [normalizedBasePath, ...segments].join(separator);
}

function buildFileBreadcrumbs(projectPath: string, filePath: string): FileBreadcrumbItem[] {
  const normalizedProjectPath = projectPath.replace(/\\/g, "/").replace(/\/+$/, "");
  const normalizedFilePath = filePath.replace(/\\/g, "/");
  const projectPrefix = `${normalizedProjectPath}/`;

  if (!normalizedFilePath.startsWith(projectPrefix)) {
    const fallbackLabel = filePath.split(/[\\/]/).filter(Boolean).pop() ?? filePath;
    return [
      {
        label: fallbackLabel,
        path: filePath,
        kind: "file",
      },
    ];
  }

  const relativePath = normalizedFilePath.slice(normalizedProjectPath.length + 1);
  const segments = relativePath.split("/").filter(Boolean);

  return segments.map((segment, index) => ({
    label: segment,
    path: joinPath(projectPath, segments.slice(0, index + 1)),
    kind: index === segments.length - 1 ? "file" : "directory",
  }));
}

function collapseBreadcrumbs(items: FileBreadcrumbItem[]) {
  if (items.length <= MAX_VISIBLE_BREADCRUMB_ITEMS) {
    return {
      leadingItems: items,
      hiddenItems: [] as FileBreadcrumbItem[],
      trailingItems: [] as FileBreadcrumbItem[],
    };
  }

  return {
    leadingItems: items.slice(0, 1),
    hiddenItems: items.slice(1, -2),
    trailingItems: items.slice(-2),
  };
}

function FileDocumentView({
  tabId,
  projectPath,
  path,
  isActive,
  onOpenProjectPath,
  renderActions,
  markdownViewMode: controlledMarkdownViewMode,
  onMarkdownViewModeChange,
  hideToolbar = false,
}: FileDocumentViewProps) {
  const { t } = useTranslation();
  const activeTheme = useAppStore((s) => s.activeTheme());
  const registerFileDocument = useAppStore((s) => s.registerFileDocument);
  const setTabDirty = useAppStore((s) => s.setTabDirty);
  const setTabMarkdownViewMode = useAppStore((s) => s.setTabMarkdownViewMode);
  const setSidebarCollapsed = useAppStore((s) => s.setSidebarCollapsed);
  const setActiveSidebarSection = useAppStore((s) => s.setActiveSidebarSection);
  const openFileTab = useAppStore((s) => s.openFileTab);
  const promoteTab = useAppStore((s) => s.promoteTab);
  const tab = useAppStore((s) => (tabId ? s.tabsById[tabId] : undefined));
  const { document, status, loading, content, imageSrc, pdfData, error, conflict, isDirty, native, nativeRevision } =
    useFileDocument(projectPath, path, isActive);
  const showLoadingSpinner = useDelayedLoading(loading);
  const errorMessage = error ? getFilePreviewErrorMessage(error) : null;
  const kind = status?.kind ?? inferFileKind(path);
  const readOnly = (status?.readOnly ?? true) || !!status?.nativeEditorActive;
  const sizeBytes = status?.sizeBytes ?? null;
  const largeFile = status?.largeFile ?? false;
  const [forceHexMode, setForceHexMode] = useState(false);

  useEffect(() => {
    setForceHexMode(false);
  }, [path]);

  useEffect(() => {
    if (status) registerFileDocument(status);
  }, [registerFileDocument, status]);
  useEffect(() => {
    if (tabId) setTabDirty(tabId, isDirty);
  }, [isDirty, setTabDirty, tabId]);
  useEffect(() => {
    if (!tabId || !native) return;
    const key = fileDocumentKey(projectPath, path);
    const onStatus = (event: Event) => {
      const detail = (event as CustomEvent<NativeDocumentEvent>).detail;
      if (detail.kind !== "status" || fileDocumentKey(detail.projectPath, detail.path) !== key) return;
      useFileEditorStatusStore.getState().setEditorStatus(tabId, {
        line: detail.line, column: detail.column, eol: detail.crlf ? "CRLF" : "LF",
        language: getPreviewFileExtension(path).toUpperCase() || "Plain Text",
        tabSize: detail.tabSize ?? 4, insertSpaces: detail.insertSpaces ?? false,
        readOnly: detail.readOnly,
        cursorCount: detail.cursorCount,
      });
    };
    window.addEventListener("krosna:native-document", onStatus);
    return () => {
      window.removeEventListener("krosna:native-document", onStatus);
      useFileEditorStatusStore.getState().removeEditorStatus(tabId);
    };
  }, [native, projectPath, path, tabId]);

  const [localPreviewMode, setLocalPreviewMode] = useState<FilePreviewMode>("preview");
  const viewMode = normalizePreviewMode(
    controlledMarkdownViewMode ?? (tabId ? tab?.markdownViewMode : localPreviewMode),
  );
  const setViewMode = useCallback(
    (mode: FilePreviewMode) => {
      if (onMarkdownViewModeChange) {
        onMarkdownViewModeChange(mode);
      } else if (tabId) {
        setTabMarkdownViewMode(tabId, mode);
      } else {
        setLocalPreviewMode(mode);
      }
    },
    [onMarkdownViewModeChange, setTabMarkdownViewMode, tabId],
  );
  const [revealTarget, setRevealTarget] = useState<FileRevealTarget | null>(() =>
    tabId ? consumePendingFileNavigation(path) : null,
  );

  const previewKind = status?.nativeEditorRequired ? null : getPreviewKind(path);
  const markdownFile = isMarkdownFile(path);
  const liveMarkdown = !readOnly && !largeFile;
  const previewScrollTopRef = useRef<number>(0);
  const editorViewRef = useMemo(() => ({ current: null as EditorViewSnapshot | null }), [projectPath, path]);
  const previewContainerRef = useRef<HTMLDivElement | null>(null);

  const handlePreviewScroll = useCallback(() => {
    if (previewContainerRef.current) {
      previewScrollTopRef.current = previewContainerRef.current.scrollTop;
    }
  }, []);

  useEffect(() => {
    if (viewMode === "preview" && previewContainerRef.current) {
      requestAnimationFrame(() => {
        if (previewContainerRef.current) {
          previewContainerRef.current.scrollTop = previewScrollTopRef.current;
        }
      });
    }
  }, [viewMode]);

  useEffect(() => {
    previewScrollTopRef.current = 0;
  }, [path]);

  useEffect(() => {
    if (!tabId) {
      setLocalPreviewMode("preview");
    }
  }, [path, tabId]);

  useEffect(() => {
    if (revealTarget) {
      setViewMode("source");
    }
  }, [revealTarget, setViewMode]);

  useEffect(() => {
    if (!tabId) return;
    const pending = consumePendingFileNavigation(path);
    if (pending) {
      setRevealTarget(pending);
      setViewMode("source");
    }

    const handleNavigation = (event: Event) => {
      const request = (event as CustomEvent<FileNavigationRequest>).detail;
      if (!request || !isNavigationForPath(request.path, path)) return;
      consumePendingFileNavigation(path);
      setRevealTarget(request);
      setViewMode("source");
    };
    window.addEventListener(FILE_NAVIGATION_EVENT, handleNavigation);
    return () => window.removeEventListener(FILE_NAVIGATION_EVENT, handleNavigation);
  }, [path, setViewMode, tabId]);

  const handleSave = useCallback(
    async (options?: { silent?: boolean }) => {
      const saved = await document.save();
      if (saved && !options?.silent) message.success(t("fileTabs.saveSuccess"));
      return saved;
    },
    [document, t],
  );

  function handleEditorChange(value: string) {
    document.setContent(value);
    if (tabId && tab?.preview) {
      promoteTab(tabId);
    }
  }

  const fileSizeLabel = formatFileSize(sizeBytes);
  const breadcrumbs = useMemo(() => buildFileBreadcrumbs(projectPath, path), [path, projectPath]);
  const collapsedBreadcrumbs = useMemo(() => collapseBreadcrumbs(breadcrumbs), [breadcrumbs]);
  const handleRevealBreadcrumb = useCallback(
    (targetPath: string, targetKind: "file" | "directory") => {
      setSidebarCollapsed(false);
      setActiveSidebarSection("project");

      const dispatchReveal = () => revealExplorerPath(targetPath, targetKind);
      if (typeof window.requestAnimationFrame === "function") {
        window.requestAnimationFrame(() => {
          window.requestAnimationFrame(dispatchReveal);
        });
        return;
      }

      window.setTimeout(dispatchReveal, 32);
    },
    [setActiveSidebarSection, setSidebarCollapsed],
  );
  const handleOpenExternalLink = useCallback(
    async (href: string) => {
      try {
        await openInAssociatedApplication(href);
      } catch (err) {
        message.error(err instanceof Error ? err.message : t("fileTabs.openFailed"));
      }
    },
    [t],
  );
  const handleOpenProjectMarkdownPath = useCallback(
    (targetPath: string) => {
      if (onOpenProjectPath) onOpenProjectPath(targetPath);
      else openFileTab(targetPath);
    },
    [onOpenProjectPath, openFileTab],
  );
  const collapsedBreadcrumbMenuItems = useMemo(
    () =>
      collapsedBreadcrumbs.hiddenItems.map((item) => ({
        key: item.path,
        label: item.label,
        onClick: () => handleRevealBreadcrumb(item.path, item.kind),
      })),
    [collapsedBreadcrumbs.hiddenItems, handleRevealBreadcrumb],
  );
  const visibleBreadcrumbs = useMemo(
    () => [...collapsedBreadcrumbs.leadingItems, ...collapsedBreadcrumbs.trailingItems],
    [collapsedBreadcrumbs.leadingItems, collapsedBreadcrumbs.trailingItems],
  );
  const breadcrumbNode = (
    <div className="min-w-0 flex-1 overflow-x-auto" title={path}>
      <div className="flex min-w-max items-center gap-1 text-[13px] text-[var(--cs-text-secondary)]">
        {visibleBreadcrumbs.map((item, index) => {
          const shouldInsertCollapsedMenu =
            index === collapsedBreadcrumbs.leadingItems.length &&
            collapsedBreadcrumbs.hiddenItems.length > 0;
          const isCurrent = item.path === breadcrumbs[breadcrumbs.length - 1]?.path;
          return (
            <Fragment key={`${item.path}-${item.kind}`}>
              {(index > 0 || shouldInsertCollapsedMenu) && (
                <RightOutlined className="text-[10px] text-[var(--cs-text-quaternary)]" />
              )}
              {shouldInsertCollapsedMenu && (
                <Fragment>
                  <Dropdown menu={{ items: collapsedBreadcrumbMenuItems }} trigger={["click"]}>
                    <button
                      type="button"
                      className="rounded-sm border-0 bg-transparent px-1 py-0.5 leading-none text-[var(--cs-text-secondary)] transition-colors hover:text-[var(--cs-primary)]"
                      title={collapsedBreadcrumbs.hiddenItems.map((segment) => segment.label).join(" \\ ")}
                    >
                      <EllipsisOutlined />
                    </button>
                  </Dropdown>
                  <RightOutlined className="text-[10px] text-[var(--cs-text-quaternary)]" />
                </Fragment>
              )}
              <button
                type="button"
                className={`rounded-sm border-0 bg-transparent px-1 py-0.5 leading-none transition-colors ${
                  isCurrent
                    ? "text-[var(--cs-text-primary)] hover:text-[var(--cs-primary)]"
                    : "text-[var(--cs-text-secondary)] hover:text-[var(--cs-primary)]"
                }`}
                onClick={() => handleRevealBreadcrumb(item.path, item.kind)}
              >
                {item.label}
              </button>
            </Fragment>
          );
        })}
      </div>
    </div>
  );
  const largeFileAlert =
    !native && kind === "text" && (largeFile || status?.nativeEditorActive) ? (
      <div className="flex shrink-0 items-center justify-between gap-3 border-b border-[var(--cs-border-sidebar)] px-4 py-1.5 text-xs text-[var(--cs-text-secondary)]">
        <span>{status?.nativeEditorRequired
          ? t("fileTabs.nativeExcerpt", { size: fileSizeLabel })
          : status?.nativeEditorActive ? t("fileTabs.nativeActive")
          : t("fileTabs.largeFileReadOnly", { size: fileSizeLabel ?? "--" })}</span>
        {status?.nativeEditorRequired && (
          <Button type="text" size="small" onClick={() => void handleOpenExternalLink(path)}>
            {t("common.openInAssociatedApp")}
          </Button>
        )}
      </div>
    ) : null;

  const showDocumentIdentity = !tabId && !hideToolbar;
  const showModeControl = !tabId && !hideToolbar && supportsPreviewModeToggle(path) && (!error || !!status);
  const toolbarActions = hideToolbar ? null : renderActions?.(() => handleSave({ silent: true }));
  const toolbar =
    showDocumentIdentity || showModeControl || toolbarActions ? (
      <div
        data-file-document-toolbar
        className="flex shrink-0 items-center justify-end gap-3 px-4 py-2"
        style={{ borderBottom: "1px solid var(--cs-border-sidebar)" }}
      >
        {showDocumentIdentity ? (
          <div className="flex min-w-0 flex-1 items-center gap-2">
            {markdownFile ? <FileMarkdownOutlined /> : <FileOutlined />}
            {breadcrumbNode}
            {readOnly && <Tag>{t("fileTabs.readOnly")}</Tag>}
            {largeFile && <Tag>{t("fileTabs.largeFile")}</Tag>}
          </div>
        ) : null}
        {showModeControl ? (
          <Segmented<FilePreviewMode>
            size="small"
            value={viewMode}
            onChange={(value) => setViewMode(value)}
            options={[
              { value: "source", label: t("fileTabs.previewModeSource") },
              { value: "split", label: t("fileTabs.previewModeSplit") },
              { value: "preview", label: t("fileTabs.previewModePreview") },
            ]}
          />
        ) : null}
        {toolbarActions}
      </div>
    ) : null;

  if (loading) {
    if (!showLoadingSpinner) {
      return <div className="h-full" />;
    }
    return (
      <div className="flex h-full items-center justify-center">
        <Spin description={t("fileTabs.loading")} />
      </div>
    );
  }

  if (forceHexMode) {
    return (
      <div className="flex h-full min-h-0 flex-col">
        {toolbar}
        <div className="min-h-0 flex-1">
          <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
            <HexViewer
              projectPath={projectPath}
              path={path}
              sizeBytes={sizeBytes}
              modifiedAtMs={status?.modifiedAtMs}
              onOpenExternal={() => {
                void handleOpenExternalLink(path);
              }}
            />
          </Suspense>
        </div>
      </div>
    );
  }

  if (isFilePreviewSizeLimitError(error)) {
    return (
      <div className="flex h-full min-h-0 flex-col">
        {toolbar}
        <div className="flex min-h-0 flex-1 flex-col">
          <FilePlaceholder
            description={errorMessage}
            onOpenHex={() => setForceHexMode(true)}
            onOpenExternal={() => {
              void handleOpenExternalLink(path);
            }}
          />
        </div>
      </div>
    );
  }

  const ext = getPreviewFileExtension(path);

  if (kind === "image") {
    const svgEditable = isSvgFile(path) && (content.length > 0 || !imageSrc);
    const showSvgEditor = svgEditable && (viewMode === "source" || viewMode === "split");
    const showPicture = !svgEditable || viewMode === "preview" || viewMode === "split";
    const pictureNode = (
      <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
        <PicturePreview
          src={imageSrc}
          svgText={svgEditable ? content : null}
          alt={status?.name ?? path}
          formatLabel={ext ? ext.toUpperCase() : undefined}
          transparent={!OPAQUE_IMAGE_EXTENSIONS.has(ext)}
          loadError={errorMessage}
          onOpenExternal={() => {
            void handleOpenExternalLink(path);
          }}
        />
      </Suspense>
    );

    if (viewMode === "split" && showSvgEditor && showPicture) {
      return (
        <div className="flex h-full min-h-0 flex-col">
          {toolbar}
          <div className="grid min-h-0 flex-1 grid-cols-2 grid-rows-[minmax(0,1fr)] gap-px bg-[var(--cs-border-sidebar)]">
            <div className="flex min-h-0 min-w-0 flex-col bg-[var(--cs-bg-card-solid)]">
              <TextEditor
                isActive={isActive}
                statusTabId={tabId}
                filePath={path}
                value={content}
                readOnly={readOnly || largeFile}
                revealTarget={revealTarget}
                onChange={handleEditorChange}
                onSave={() => {
                  void handleSave();
                }}
                saveEnabled={isDirty && !readOnly && !largeFile}
                viewStateRef={editorViewRef}
              />
            </div>
            <div className="flex min-h-0 min-w-0 flex-col bg-[var(--cs-bg-card-solid)]">{pictureNode}</div>
          </div>
        </div>
      );
    }

    if (showSvgEditor && !showPicture) {
      return (
        <div className="flex h-full min-h-0 flex-col">
          {toolbar}
          <div className="flex min-h-0 flex-1 flex-col">
            <TextEditor
              isActive={isActive}
              statusTabId={tabId}
              filePath={path}
              value={content}
              readOnly={readOnly || largeFile}
              revealTarget={revealTarget}
              onChange={handleEditorChange}
              onSave={() => {
                void handleSave();
              }}
              saveEnabled={isDirty && !readOnly && !largeFile}
              viewStateRef={editorViewRef}
            />
          </div>
        </div>
      );
    }

    return (
      <div className="flex h-full min-h-0 flex-col">
        {toolbar}
        <div className="flex min-h-0 flex-1 flex-col">{pictureNode}</div>
      </div>
    );
  }

  if (kind === "pdf") {
    return (
      <div className="flex h-full min-h-0 flex-col">
        {toolbar}
        <div className="flex min-h-0 flex-1 flex-col">
          <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
            <PdfPreview
              tabId={tabId}
              data={pdfData}
              loadError={errorMessage}
              onOpenExternal={() => handleOpenExternalLink(path)}
            />
          </Suspense>
        </div>
      </div>
    );
  }

  if (kind === "binary") {
    if (isDocxFile(path)) {
      return (
        <div className="flex h-full min-h-0 flex-col">
          {toolbar}
          <div className="flex min-h-0 flex-1 flex-col">
            <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
              <DocxPreview
                projectPath={projectPath}
                path={path}
                modifiedAtMs={status?.modifiedAtMs}
                sizeBytes={status?.sizeBytes}
                onOpenExternal={() => {
                  void handleOpenExternalLink(path);
                }}
              />
            </Suspense>
          </div>
        </div>
      );
    }

    if (isSpreadsheetFile(path)) {
      return (
        <div className="flex h-full min-h-0 flex-col">
          {toolbar}
          <div className="flex min-h-0 flex-1 flex-col">
            <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
              <TablePreview
                projectPath={projectPath}
                path={path}
                modifiedAtMs={status?.modifiedAtMs}
                sizeBytes={status?.sizeBytes}
                onOpenExternal={() => {
                  void handleOpenExternalLink(path);
                }}
              />
            </Suspense>
          </div>
        </div>
      );
    }

    if (supportsOfficePreview(path)) {
      return (
        <div className="flex h-full min-h-0 flex-col">
          {toolbar}
          <div className="flex min-h-0 flex-1 flex-col">
            <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
              <OfficeFilePreview
                projectPath={projectPath}
                path={path}
                modifiedAtMs={status?.modifiedAtMs}
                sizeBytes={status?.sizeBytes}
              />
            </Suspense>
          </div>
        </div>
      );
    }

    return (
      <div className="flex h-full min-h-0 flex-col">
        {toolbar}
        <div className="flex min-h-0 flex-1 flex-col">
          <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
            <HexViewer
              projectPath={projectPath}
              path={path}
              sizeBytes={sizeBytes}
              modifiedAtMs={status?.modifiedAtMs}
              onOpenExternal={() => {
                void handleOpenExternalLink(path);
              }}
            />
          </Suspense>
        </div>
      </div>
    );
  }

  const editorNode = native ? (
    <NativeEditorHost
      key={nativeRevision}
      projectPath={projectPath}
      path={path}
      isActive={isActive}
      statusTabId={tabId}
      revealTarget={revealTarget}
      onError={reason => {
        message.error(reason);
        void document.useWebFallback(reason);
      }}
    />
  ) : (
    <TextEditor
      isActive={isActive}
      statusTabId={tabId}
      filePath={path}
      value={content}
      readOnly={readOnly || largeFile}
      revealTarget={status?.nativeEditorRequired ? null : revealTarget}
      onChange={handleEditorChange}
      onSave={() => {
        void handleSave();
      }}
      saveEnabled={isDirty && !readOnly && !largeFile}
      viewStateRef={editorViewRef}
    />
  );

  const renderPreviewSurface = () => {
    if (previewKind === "table") {
      return (
        <Suspense fallback={<div className="flex h-full items-center justify-center"><Spin /></div>}>
          <TablePreview
            projectPath={projectPath}
            path={path}
            modifiedAtMs={status?.modifiedAtMs}
            sizeBytes={status?.sizeBytes}
            liveDelimitedText={content}
            onOpenExternal={() => {
              void handleOpenExternalLink(path);
            }}
          />
        </Suspense>
      );
    }

    if (previewKind === "mermaid") {
      return (
        <div className="app-thin-scrollbar flex h-full min-h-0 items-center justify-center overflow-auto bg-[var(--cs-bg-card-solid)] p-6">
          {content.trim() ? (
            <Suspense fallback={<Spin />}>
              <MermaidBlock code={content} />
            </Suspense>
          ) : (
            <Empty description={t("fileTabs.mermaidPreviewEmpty")} />
          )}
        </div>
      );
    }

    // Markdown（可编辑模式使用 CodeMirror 实时预览，受限只读模式使用 MarkdownPreview）
    const useLive = liveMarkdown && viewMode === "preview";
    return (
      <div
        ref={previewContainerRef}
        className={`app-markdown-preview-shell flex-1 min-h-0 h-full ${useLive ? "" : "overflow-auto p-5"}`}
        style={{ background: getTerminalTheme(activeTheme).cssBackground }}
        onScroll={useLive ? undefined : handlePreviewScroll}
      >
        {useLive ? (
          <Suspense fallback={<Spin />}>
            <MarkdownLiveEditor
              key={path}
              value={content}
              filePath={path}
              projectPath={projectPath}
              activeTheme={activeTheme}
              initialScrollTop={previewScrollTopRef.current}
              onScroll={(top) => {
                previewScrollTopRef.current = top;
              }}
              onChange={handleEditorChange}
              onSave={() => {
                void handleSave();
              }}
              onOpenExternalLink={handleOpenExternalLink}
              onOpenProjectPath={handleOpenProjectMarkdownPath}
            />
          </Suspense>
        ) : (
          <MarkdownPreview
            content={content}
            emptyText={t("fileTabs.markdownPreviewEmpty")}
            filePath={path}
            projectPath={projectPath}
            className="app-markdown-preview-surface"
            onOpenExternalLink={handleOpenExternalLink}
            onOpenProjectPath={handleOpenProjectMarkdownPath}
          />
        )}
      </div>
    );
  };

  return (
    <div className="flex h-full min-h-0 flex-col">
      {largeFileAlert}
      {toolbar}
      {native && conflict ? (
        <Alert type="warning" showIcon title={t("fileTabs.externalChangedDirty")} />
      ) : conflict ? (
        <Alert
          type="warning"
          showIcon
          title={t("fileTabs.externalChange")}
          action={
            <div className="flex gap-2">
              <Button size="small" onClick={() => { void document.load(true); }}>
                {t("fileTabs.reloadFromDisk")}
              </Button>
              <Button size="small" onClick={() => { void document.save(true); }}>
                {t("fileTabs.overwriteFile")}
              </Button>
            </div>
          }
        />
      ) : error && status ? (
        <Alert type="error" showIcon title={errorMessage} />
      ) : null}
      {error && !status ? (
        <div className="flex h-full items-center justify-center px-6">
          <Empty description={errorMessage} />
        </div>
      ) : previewKind && viewMode === "split" ? (
        <div
          data-split-preview
          className="grid min-h-0 flex-1 grid-cols-2 grid-rows-[minmax(0,1fr)] gap-px bg-[var(--cs-border-sidebar)]"
        >
          <div className="flex min-h-0 min-w-0 flex-col bg-[var(--cs-bg-card-solid)]">{editorNode}</div>
          <div className="flex min-h-0 min-w-0 flex-col bg-[var(--cs-bg-card-solid)]">{renderPreviewSurface()}</div>
        </div>
      ) : previewKind && viewMode === "preview" ? (
        <div className="flex min-h-0 flex-1 flex-col">{renderPreviewSurface()}</div>
      ) : (
        <div className="flex min-h-0 flex-1 flex-col">{editorNode}</div>
      )}
    </div>
  );
}

export default function SharedFileDocumentView(props: FileDocumentViewProps) {
  return (
    <div className="app-file-document-view flex h-full min-h-0 flex-col">
      <FileDocumentView {...props} />
    </div>
  );
}
