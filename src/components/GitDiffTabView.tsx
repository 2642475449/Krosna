import { registerRichCodeTokens } from "@/lib/monaco";
import { loader } from "@monaco-editor/react";
import { MonacoDiffEditor } from "@/components/editors/MonacoDiffEditor";
import * as monaco from "@/lib/monacoRuntime";
import { Alert, Button, Empty, Image, Tooltip } from "antd";
import {
  ColumnWidthOutlined,
  CompressOutlined,
  DownOutlined,
  EnterOutlined,
  ExpandOutlined,
  ExportOutlined,
  FileTextOutlined,
  MenuOutlined,
  SplitCellsOutlined,
  UpOutlined,
} from "@ant-design/icons";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { openInAssociatedApplication } from "@/lib/api";
import { requestFileNavigation } from "@/lib/fileNavigation";
import { getFileIcon } from "@/lib/fileIcon";
import {
  getAdjacentDiffIndex,
  getModifiedDiffTargetLine,
  type DiffNavigationDirection,
} from "@/lib/gitDiffNavigation";
import { shouldRenderGitDiffSideBySide } from "@/lib/gitDiffLayout";
import {
  buildHideUnchangedRegionsOption,
  countDiffLineStats,
  findDiffChangeIndexForLine,
  resolveEffectiveSideBySide,
  splitDiffDisplayPath,
  type DiffLineStats,
} from "@/lib/gitDiffStats";
import {
  disableMonacoCommandPalette,
  getMonacoLanguage,
  getMonacoThemeName,
  getMonacoTypography,
  observeMonacoTheme,
} from "@/lib/monaco";
import { useAppStore } from "@/store";
import { useGitDiffViewStore } from "@/store/slices/gitDiffView";
import { useTranslation } from "react-i18next";
import MonacoContextMenu from "@/components/editors/MonacoContextMenu";
import { GitConflictTabView } from "@/components/GitConflictTabView";

loader.config({ monaco });

interface GitDiffTabViewProps {
  tabId: string;
  isActive?: boolean;
}

function resolveProjectFilePath(projectPath: string, filePath: string) {
  const normalized = filePath.replace(/\\/g, "/");
  if (/^[a-zA-Z]:\//.test(normalized) || normalized.startsWith("//") || normalized.startsWith("/")) {
    return filePath;
  }
  return `${projectPath.replace(/[\\/]+$/, "")}\\${filePath.replace(/^[\\/]+/, "")}`;
}

function GitDiffTabView({ tabId, isActive = true }: GitDiffTabViewProps) {
  const { t } = useTranslation();
  const lightTheme = useAppStore((s) => s.lightTheme);
  const darkTheme = useAppStore((s) => s.darkTheme);
  const themeCategory = useAppStore((s) => s.themeCategory);
  const editorFontSize = useAppStore((s) => s.editorFontSize);
  const systemPrefersDark = useAppStore((s) => s.systemPrefersDark);
  const document = useAppStore((s) => s.gitDiffDocuments[tabId]);
  const currentProject = useAppStore((s) => s.currentProject);
  const openFileTab = useAppStore((s) => s.openFileTab);

  const hideUnchangedRegions = useGitDiffViewStore((s) => s.hideUnchangedRegions);
  const viewMode = useGitDiffViewStore((s) => s.viewMode);
  const wordWrap = useGitDiffViewStore((s) => s.wordWrap);
  const ignoreTrimWhitespace = useGitDiffViewStore((s) => s.ignoreTrimWhitespace);
  const toggleHideUnchangedRegions = useGitDiffViewStore((s) => s.toggleHideUnchangedRegions);
  const toggleViewMode = useGitDiffViewStore((s) => s.toggleViewMode);
  const toggleWordWrap = useGitDiffViewStore((s) => s.toggleWordWrap);
  const toggleIgnoreTrimWhitespace = useGitDiffViewStore((s) => s.toggleIgnoreTrimWhitespace);

  const diffEditorRef = useRef<monaco.editor.IStandaloneDiffEditor | null>(null);
  const editorSubscriptionsRef = useRef<monaco.IDisposable[]>([]);
  const activeDecorationRef = useRef<monaco.editor.IEditorDecorationsCollection | null>(null);
  const lineChangesRef = useRef<monaco.editor.ILineChange[]>([]);
  const documentRef = useRef(document);
  const revealedDocumentKeyRef = useRef<string | null>(null);

  const [changeCount, setChangeCount] = useState(0);
  const [activeChangeIndex, setActiveChangeIndex] = useState(0);
  const [diffStats, setDiffStats] = useState<DiffLineStats>({ addedLines: 0, removedLines: 0 });

  documentRef.current = document;

  const isDark = useMemo(() => {
    if (themeCategory === "system") return systemPrefersDark;
    return themeCategory === "dark";
  }, [themeCategory, lightTheme, darkTheme, systemPrefersDark]);

  const language = useMemo(
    () => (document ? getMonacoLanguage(document.path) : "plaintext"),
    [document],
  );
  const theme = useMemo(() => getMonacoThemeName(isDark), [isDark]);
  useEffect(() => {
    const observer = observeMonacoTheme(isDark);
    return () => observer.dispose();
  }, [isDark]);

  const typography = useMemo(
    () => getMonacoTypography(Math.max(13, editorFontSize)),
    [editorFontSize],
  );

  const canUseSideBySide = useMemo(
    () => shouldRenderGitDiffSideBySide(document?.changeKind),
    [document?.changeKind],
  );
  const effectiveSideBySide = useMemo(
    () => resolveEffectiveSideBySide(viewMode, document?.changeKind),
    [viewMode, document?.changeKind],
  );

  const canOpenSourceFile = useMemo(
    () =>
      Boolean(
        currentProject
          && document
          && !document.revision
          && document.changeKind !== "deleted",
      ),
    [currentProject, document],
  );

  const displayPath = useMemo(
    () => splitDiffDisplayPath(document?.path ?? ""),
    [document?.path],
  );

  const fileVisual = useMemo(
    () => (document ? getFileIcon(displayPath.fileName || document.name) : null),
    [displayPath.fileName, document],
  );

  const diffEditorOptions = useMemo<monaco.editor.IDiffEditorConstructionOptions>(
    () => ({
      readOnly: true,
      originalEditable: false,
      contextmenu: false,
      renderSideBySide: effectiveSideBySide,
      useInlineViewWhenSpaceIsLimited: false,
      hideUnchangedRegions: buildHideUnchangedRegionsOption(hideUnchangedRegions),
      ignoreTrimWhitespace,
      renderOverviewRuler: true,
      renderIndicators: true,
      automaticLayout: true,
      minimap: { enabled: false },
      scrollBeyondLastLine: false,
      smoothScrolling: true,
      renderWhitespace: "selection",
      lineNumbers: "on",
      wordWrap: wordWrap ? "on" : "off",
      ...typography,
    }),
    [effectiveSideBySide, hideUnchangedRegions, ignoreTrimWhitespace, wordWrap, typography],
  );

  const syncActiveGutterDecoration = useCallback((index: number) => {
    const editor = diffEditorRef.current;
    const change = lineChangesRef.current[index];
    if (!editor || !change) {
      activeDecorationRef.current?.clear();
      return;
    }
    const modifiedEditor = editor.getModifiedEditor();
    const startLine = Math.max(1, getModifiedDiffTargetLine(change));
    const endLine = change.modifiedEndLineNumber > 0
      ? Math.max(startLine, change.modifiedEndLineNumber)
      : startLine;
    const decorations: monaco.editor.IModelDeltaDecoration[] = [
      {
        range: new monaco.Range(startLine, 1, endLine, 1),
        options: {
          isWholeLine: false,
          linesDecorationsClassName: "app-diff-active-hunk-gutter",
        },
      },
    ];
    if (!activeDecorationRef.current) {
      activeDecorationRef.current = modifiedEditor.createDecorationsCollection(decorations);
    } else {
      activeDecorationRef.current.set(decorations);
    }
  }, []);

  useEffect(() => {
    syncActiveGutterDecoration(activeChangeIndex);
  }, [activeChangeIndex, changeCount, syncActiveGutterDecoration]);

  const revealChange = useCallback((index: number) => {
    const editor = diffEditorRef.current;
    const changes = editor?.getLineChanges() ?? [];
    const change = changes[index];
    if (!editor || !change) return;

    editor.getModifiedEditor().revealLineInCenter(
      getModifiedDiffTargetLine(change),
      monaco.editor.ScrollType.Smooth,
    );
    setActiveChangeIndex(index);
  }, []);

  const handleNavigateChange = useCallback(
    (direction: DiffNavigationDirection) => {
      const nextIndex = getAdjacentDiffIndex(activeChangeIndex, changeCount, direction);
      if (nextIndex >= 0) revealChange(nextIndex);
    },
    [activeChangeIndex, changeCount, revealChange],
  );

  const handleOpenSourceFile = useCallback(() => {
    if (!currentProject || !document || !canOpenSourceFile) return;
    const absolutePath = resolveProjectFilePath(currentProject.path, document.path);
    const activeChange = lineChangesRef.current[activeChangeIndex];
    const targetLine = activeChange ? getModifiedDiffTargetLine(activeChange) : 1;
    openFileTab(absolutePath, { preview: false });
    requestFileNavigation({
      path: absolutePath,
      lineNumber: targetLine,
      startColumn: 1,
      endColumn: 1,
      requestId: `diff-open-${Date.now()}`,
    });
  }, [activeChangeIndex, canOpenSourceFile, currentProject, document, openFileTab]);

  const handleKeyDown = useCallback(
    (event: ReactKeyboardEvent<HTMLDivElement>) => {
      if (changeCount <= 0) return;
      if (event.key === "F7" && !event.ctrlKey && !event.metaKey && !event.altKey) {
        event.preventDefault();
        handleNavigateChange(event.shiftKey ? "previous" : "next");
        return;
      }
      if (event.altKey && !event.ctrlKey && !event.metaKey && !event.shiftKey) {
        if (event.key === "ArrowDown") {
          event.preventDefault();
          handleNavigateChange("next");
        } else if (event.key === "ArrowUp") {
          event.preventDefault();
          handleNavigateChange("previous");
        }
      }
    },
    [changeCount, handleNavigateChange],
  );

  const disposeEditorSubscriptions = useCallback(() => {
    for (const subscription of editorSubscriptionsRef.current) {
      subscription.dispose();
    }
    editorSubscriptionsRef.current = [];
    activeDecorationRef.current?.clear();
    activeDecorationRef.current = null;
  }, []);

  const handleDiffEditorMount = useCallback(
    (editor: monaco.editor.IStandaloneDiffEditor) => {
      registerRichCodeTokens();
      disposeEditorSubscriptions();
      diffEditorRef.current = editor;
      const originalEditor = editor.getOriginalEditor();
      const modifiedEditor = editor.getModifiedEditor();
      disableMonacoCommandPalette(originalEditor, monaco);
      disableMonacoCommandPalette(modifiedEditor, monaco);

      const syncChanges = () => {
        const changes = editor.getLineChanges();
        if (!changes) return;
        lineChangesRef.current = changes;
        const nextChangeCount = changes.length;
        setChangeCount(nextChangeCount);
        setDiffStats(countDiffLineStats(changes));

        const currentDoc = documentRef.current;
        const docKey = currentDoc
          ? `${currentDoc.tabId}:${currentDoc.staged ? "staged" : "unstaged"}:${currentDoc.revision ?? ""}`
          : null;

        if (changes.length > 0 && docKey && revealedDocumentKeyRef.current !== docKey) {
          setActiveChangeIndex(0);
          modifiedEditor.revealLineInCenter(
            getModifiedDiffTargetLine(changes[0]),
            monaco.editor.ScrollType.Immediate,
          );
          revealedDocumentKeyRef.current = docKey;
          syncActiveGutterDecoration(0);
        } else {
          setActiveChangeIndex((index) => {
            const clamped = Math.min(index, Math.max(0, nextChangeCount - 1));
            syncActiveGutterDecoration(clamped);
            return clamped;
          });
        }
      };

      const bindCursorSelection = (
        targetEditor: monaco.editor.IStandaloneCodeEditor,
        side: "original" | "modified",
      ) =>
        targetEditor.onDidChangeCursorPosition((event) => {
          const matchedIndex = findDiffChangeIndexForLine(
            lineChangesRef.current,
            event.position.lineNumber,
            side,
          );
          if (matchedIndex >= 0) {
            setActiveChangeIndex(matchedIndex);
          }
        });

      editorSubscriptionsRef.current = [
        editor.onDidUpdateDiff(syncChanges),
        bindCursorSelection(originalEditor, "original"),
        bindCursorSelection(modifiedEditor, "modified"),
      ];
      syncChanges();
    },
    [disposeEditorSubscriptions, syncActiveGutterDecoration],
  );

  const handleDiffEditorUnmount = useCallback(() => {
    disposeEditorSubscriptions();
    diffEditorRef.current = null;
  }, [disposeEditorSubscriptions]);

  if (!document) {
    return <Empty className="mt-16" description={t("sidebar.gitClickToViewDiff")} />;
  }

  if (document.changeKind === "conflicted" && currentProject) {
    return (
      <GitConflictTabView
        projectPath={currentProject.path}
        filePath={document.path}
        isBinary={document.isBinary}
      />
    );
  }

  if (document.contentKind === "image") {
    const imageVersions = [
      { label: document.originalLabel, src: document.originalImage },
      { label: document.modifiedLabel, src: document.modifiedImage },
    ];

    return (
      <div className="app-diff-surface">
        <div className="app-diff-toolbar">
          <div className="app-diff-toolbar-meta">
            {fileVisual && <span className="app-diff-file-icon">{fileVisual.icon}</span>}
            <span className="app-diff-file-title">{document.name}</span>
            {displayPath.directory && (
              <span className="app-diff-file-dir">{displayPath.directory}</span>
            )}
          </div>
          <span className="app-diff-ref-badge">
            {document.originalLabel}
            {" -> "}
            {document.modifiedLabel}
          </span>
        </div>
        <div className="app-thin-scrollbar grid min-h-0 flex-1 grid-cols-1 gap-px overflow-auto bg-[var(--cs-border-sidebar)] md:grid-cols-2">
          {imageVersions.map((version) => (
            <section
              key={version.label}
              className="flex min-h-[240px] min-w-0 flex-col bg-[var(--cs-bg-card-solid)]"
            >
              <div className="shrink-0 border-b border-[var(--cs-border-sidebar)] px-3 py-2 text-[12px] font-medium text-[var(--cs-text-secondary)]">
                {version.label}
              </div>
              <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto p-4">
                {version.src ? (
                  <Image
                    src={version.src}
                    alt={`${document.name} (${version.label})`}
                    className="max-h-full max-w-full object-contain"
                    classNames={{ root: "flex h-full min-h-0 w-full items-center justify-center" }}
                  />
                ) : (
                  <Empty
                    image={Empty.PRESENTED_IMAGE_SIMPLE}
                    description={t("sidebar.gitImageVersionUnavailable")}
                  />
                )}
              </div>
            </section>
          ))}
        </div>
      </div>
    );
  }

  if (document.isBinary) {
    return (
      <div className="app-diff-surface p-4">
        <Alert
          type="info"
          showIcon
          title={t("common.binaryUnsupported")}
          action={
            <Button
              size="small"
              type="text"
              icon={<ExportOutlined />}
              onClick={() => {
                const path = currentProject
                  ? resolveProjectFilePath(currentProject.path, document.path)
                  : document.path;
                void openInAssociatedApplication(path);
              }}
            >
              {t("common.openInAssociatedApp")}
            </Button>
          }
        />
      </div>
    );
  }

  return (
    <div className="app-diff-surface" onKeyDown={handleKeyDown}>
      <div className="app-diff-toolbar">
        <div className="app-diff-toolbar-meta">
          {fileVisual && <span className="app-diff-file-icon">{fileVisual.icon}</span>}
          <span className="app-diff-file-title" title={document.path}>
            {displayPath.fileName || document.name}
          </span>
          {displayPath.directory && (
            <span className="app-diff-file-dir" title={document.path}>
              {displayPath.directory}
            </span>
          )}
          <span className="app-diff-ref-badge">
            {document.originalLabel}
            {" -> "}
            {document.modifiedLabel}
          </span>
          {changeCount > 0 && (
            <span className="app-diff-stats">
              <span className="app-diff-stat-add">+{diffStats.addedLines}</span>
              <span className="app-diff-stat-del">-{diffStats.removedLines}</span>
            </span>
          )}
        </div>

        <div className="app-diff-toolbar-controls">
          {changeCount > 0 && (
            <>
              <div className="app-diff-control-group">
                <Tooltip title={`${t("sidebar.gitPreviousChange")} (Shift+F7)`}>
                  <Button
                    type="text"
                    size="small"
                    className="app-diff-icon-btn"
                    icon={<UpOutlined />}
                    disabled={activeChangeIndex <= 0}
                    aria-label={t("sidebar.gitPreviousChange")}
                    onClick={() => handleNavigateChange("previous")}
                  />
                </Tooltip>
                <span className="app-diff-counter">
                  {activeChangeIndex + 1} / {changeCount}
                </span>
                <Tooltip title={`${t("sidebar.gitNextChange")} (F7)`}>
                  <Button
                    type="text"
                    size="small"
                    className="app-diff-icon-btn"
                    icon={<DownOutlined />}
                    disabled={activeChangeIndex >= changeCount - 1}
                    aria-label={t("sidebar.gitNextChange")}
                    onClick={() => handleNavigateChange("next")}
                  />
                </Tooltip>
              </div>
              <span className="app-diff-divider" aria-hidden="true" />
            </>
          )}

          <div className="app-diff-control-group">
            <Tooltip
              title={
                hideUnchangedRegions
                  ? t("sidebar.gitDiffExpandUnchanged")
                  : t("sidebar.gitDiffFoldUnchanged")
              }
            >
              <Button
                type="text"
                size="small"
                className="app-diff-icon-btn"
                data-active={hideUnchangedRegions ? "true" : "false"}
                aria-pressed={hideUnchangedRegions}
                aria-label={
                  hideUnchangedRegions
                    ? t("sidebar.gitDiffExpandUnchanged")
                    : t("sidebar.gitDiffFoldUnchanged")
                }
                icon={hideUnchangedRegions ? <ExpandOutlined /> : <CompressOutlined />}
                onClick={toggleHideUnchangedRegions}
              />
            </Tooltip>

            <Tooltip
              title={
                effectiveSideBySide
                  ? t("sidebar.gitDiffInline")
                  : t("sidebar.gitDiffSideBySide")
              }
            >
              <Button
                type="text"
                size="small"
                className="app-diff-icon-btn"
                data-active={effectiveSideBySide ? "true" : "false"}
                aria-pressed={effectiveSideBySide}
                disabled={!canUseSideBySide}
                aria-label={
                  effectiveSideBySide
                    ? t("sidebar.gitDiffInline")
                    : t("sidebar.gitDiffSideBySide")
                }
                icon={effectiveSideBySide ? <SplitCellsOutlined /> : <MenuOutlined />}
                onClick={toggleViewMode}
              />
            </Tooltip>

            <Tooltip title={t("sidebar.gitDiffWordWrap")}>
              <Button
                type="text"
                size="small"
                className="app-diff-icon-btn"
                data-active={wordWrap ? "true" : "false"}
                aria-pressed={wordWrap}
                aria-label={t("sidebar.gitDiffWordWrap")}
                icon={<EnterOutlined />}
                onClick={toggleWordWrap}
              />
            </Tooltip>

            <Tooltip title={t("sidebar.gitDiffIgnoreWhitespace")}>
              <Button
                type="text"
                size="small"
                className="app-diff-icon-btn"
                data-active={ignoreTrimWhitespace ? "true" : "false"}
                aria-pressed={ignoreTrimWhitespace}
                aria-label={t("sidebar.gitDiffIgnoreWhitespace")}
                icon={<ColumnWidthOutlined />}
                onClick={toggleIgnoreTrimWhitespace}
              />
            </Tooltip>
          </div>

          {canOpenSourceFile && (
            <>
              <span className="app-diff-divider" aria-hidden="true" />
              <Tooltip title={t("sidebar.gitDiffOpenFile")}>
                <Button
                  type="text"
                  size="small"
                  className="app-diff-icon-btn"
                  aria-label={t("sidebar.gitDiffOpenFile")}
                  icon={<FileTextOutlined />}
                  onClick={handleOpenSourceFile}
                />
              </Tooltip>
            </>
          )}
        </div>
      </div>

      <div className="app-diff-editor-shell">
        <MonacoContextMenu
          className="h-full min-h-0 bg-[var(--cs-bg-card-solid)]"
          getEditors={() => {
            const editor = diffEditorRef.current;
            return editor
              ? [editor.getOriginalEditor(), editor.getModifiedEditor()]
              : [];
          }}
        >
          <MonacoDiffEditor
            isActive={isActive}
            height="100%"
            width="100%"
            language={language}
            theme={theme}
            original={document.originalContent}
            modified={document.modifiedContent}
            onMount={handleDiffEditorMount}
            onUnmount={handleDiffEditorUnmount}
            options={diffEditorOptions}
          />
        </MonacoContextMenu>
      </div>
    </div>
  );
}

export default GitDiffTabView;
