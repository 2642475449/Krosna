import { useShortcutStore } from "@/store/slices/shortcutSlice";
import { useResumeSession } from "@/hooks/useResumeSession";
import { getAppShortcut } from "@/lib/appShortcuts";
import { matchesShortcut } from "@/lib/shortcut";
import { useEffect, useLayoutEffect, useRef, useCallback, useState, useId } from "react";
import type { DragEvent as ReactDragEvent, PointerEvent as ReactPointerEvent, SetStateAction } from "react";
import { Button, Dropdown, Modal, message } from "antd";
import type { MenuProps } from "antd";
import {
  CopyOutlined,
  SnippetsOutlined,
  SelectOutlined,
  DeleteOutlined,
  MessageOutlined,
  ReloadOutlined,
  CloseOutlined,
} from "@ant-design/icons";
import { Terminal as XTerm, type IBufferRange } from "@xterm/xterm";
import { FitAddon } from "@xterm/addon-fit";
import { SearchAddon } from "@xterm/addon-search";
import { WebglAddon } from "@xterm/addon-webgl";
import { WebLinksAddon } from "@xterm/addon-web-links";
import { getCurrentWindow } from "@tauri-apps/api/window";
import { emit, listen } from "@tauri-apps/api/event";
import {
  inferAgentUserResponse,
  listenPtyEvent,
  inferAgentInterrupt,
  ptyInput,
  ptyResize,
  ptyGetSize,
  inspectProjectFile,
  resolveTerminalLink,
  openInAssociatedApplication,
  openInFileManager,
  inspectAgentClis,
  readImagePreview,
  saveTerminalClipboardImage,
  retainClipboardImage,
  openExternalUrl,
} from "@/lib/api";
import type { TerminalLinkResolution } from "@/lib/api";
import {
  createTerminalFileLinkResolver,
  createTerminalLinkCopier,
  createTerminalLinkActivationGate,
  getUnambiguousTerminalTarget,
  openTerminalFileTarget,
  assertTerminalLinkProject,
  TERMINAL_LINK_CONTEXT_CHANGED,
  type TerminalFileOpenMode,
  type TerminalLinkContext,
} from "@/lib/terminalFileLinks";
import { requestFileNavigation } from "@/lib/fileNavigation";
import { createTerminalWebLinkHandler, TERMINAL_WEB_URL_PATTERN } from "@/lib/terminalWebLinks";
import {
  FilePathLinkProvider,
  type ParsedPath,
} from "@/components/terminal/FilePathLinkProvider";
import {
  consumeTerminalTitleInput,
} from "@/components/terminalTitle";
import { useAppStore, type TerminalRenderer } from "@/store";
import { setSessionTitlePrompt } from "@/store/slices/sessionTitleSlice";
import { openAuxiliaryFile, openAuxiliaryQuestion } from "@/lib/auxiliaryDock";
import {
  buildSideQuestionPrompt,
  sanitizeTerminalSelection,
  type SanitizedTerminalSelection,
} from "@/lib/sideQuestion";
import {
  consumeTerminalSubmissionInput,
  hasTerminalPromptText,
} from "@/lib/terminalSubmission";
import { AgentIcon } from "@/components/AgentIcon";
import { SideQuestionComposer } from "@/components/SideQuestionComposer";
import { TerminalLinkDialog, type TerminalLinkAnchor } from "@/components/terminal/TerminalLinkDialog";
import { getAgentTerminalBehavior, isAiAgentId } from "@/lib/agents";
import { isSessionTurnRunning } from "@/lib/sessions";
import { canRestoreTerminalInputCursor, createTerminalAgentInterrupt } from "@/lib/terminalAgentInterrupt";
import { getTerminalTheme, TERMINAL_FONT_FAMILY } from "@/lib/terminalTheme";
import { registerWorkspaceTerminal } from "@/lib/workspaceTerminal";
import {
  createTerminalAgentUserResponse,
  getAgentSubmitResponseBaseline,
  isAgentUserResponseBaselineCurrent,
  type AgentUserResponseBaseline,
} from "@/lib/agentUserResponse";
import { createTerminalLayoutScheduler } from "@/lib/terminalResize";
import { createTerminalSizeReconciler } from "@/lib/terminalSizeReconcile";
import { initializePtyTextLayout } from "@/lib/terminalTextLayout";
import { attachTerminalScrollbar } from "@/lib/terminalScrollbar";
import { createTerminalImeOutputGate } from "@/lib/terminalImeOutput";
import { installTerminalImeComposition } from "@/lib/terminalImeComposition";
import {
  createTerminalOutputFrameGate,
  writeTerminalOutputWithCursorRefresh,
} from "@/lib/terminalOutputFrames";
import { createTerminalInputQueue, isTerminalEditingInput } from "@/lib/terminalInputQueue";
import { createTerminalActivityTracker } from "@/lib/terminalActivity";
import { terminalInputErrorKey } from "@/lib/terminalInputError";
import { createTerminalRevealRepaint, terminalRenderingPool } from "@/lib/terminalRendering";
import { createTerminalOutputMonitor } from "@/lib/terminalOutputMonitor";
import { createTerminalOutputAcknowledgements } from "@/lib/terminalOutputAcknowledgements";
import { createRunnerLogOutput } from "@/lib/runnerLogOutput";
import { handleRunnerLogShortcut } from "@/lib/runnerLogShortcuts";
import { createRunnerLogSearch } from "@/lib/runnerLogSearch";
import { createRunnerLogScroll } from "@/lib/runnerLogScroll";
import { EMPTY_RUNNER_LOG_SEARCH, useBottomRunnerStore } from "@/store/slices/bottomRunner";
import {
  failRunnerOutputRestore,
  markRunnerOutputExited,
  markRunnerOutputRestored,
  registerRunnerOutputTerminal,
  useRunnerOutputStore,
} from "@/store/slices/runnerOutput";
import { captureRunnerOutputSnapshot, restoreRunnerOutputSnapshot } from "@/lib/runnerOutputSnapshot";
import { captureTerminalRecoverySnapshot } from "@/lib/terminalRecoverySnapshot";
import { restoreShellTerminalHistory, shouldRestoreShellHistory } from "@/lib/terminalShellRecovery";
import { loadTerminalRecovery, markTerminalRecoveryDirty, markTerminalRecoveryReady, registerTerminalRecovery, useTerminalRecoveryStore } from "@/store/slices/terminalRecovery";
import { useTerminalDiagnosticsStore } from "@/store/slices/terminalDiagnosticsSlice";
import { createTerminalCommandWatcher } from "@/lib/terminalCommandWatcher";
import { installTerminalTextSelection } from "@/lib/terminalTextSelection";
import { installTerminalLinkMouseSuppression } from "@/lib/terminalLinkMouse";
import { createTerminalWheelHandler } from "@/lib/terminalWheel";
import {
  createTerminalPasteGate,
  encodeClipboardImage,
  formatClipboardImageReference,
  formatTerminalVoicePaste,
  readTerminalClipboard,
  readTerminalPasteEvent,
  type TerminalClipboardContent,
} from "@/lib/terminalClipboard";
import { buildAgentFileReferencePrompt, sanitizePromptPath, type AgentFileDropEntry } from "@/lib/terminalFileDrop";
import type { AgentCliInfo } from "@/types";
import { useTranslation } from "react-i18next";
import "@xterm/xterm/css/xterm.css";

const TERMINAL_LAYOUT_SYNC_EVENT = "terminal:layout-sync";
const AGENT_FILE_DRAG_MIME = "application/x-krosna-agent-files";
const TERMINAL_FOCUS_RETRY_DELAYS_MS = [0, 50, 150, 300];
let cachedWebglSupport: boolean | null = null;

function canUseWebglRenderer(): boolean {
  if (cachedWebglSupport !== null) {
    return cachedWebglSupport;
  }
  if (
    typeof document === "undefined" ||
    typeof window === "undefined" ||
    typeof WebGL2RenderingContext === "undefined"
  ) {
    cachedWebglSupport = false;
    return cachedWebglSupport;
  }

  try {
    const canvas = document.createElement("canvas");
    const context = canvas.getContext("webgl2", {
      antialias: false,
      depth: false,
      preserveDrawingBuffer: false,
      stencil: false,
      powerPreference: "high-performance",
    });
    cachedWebglSupport = Boolean(context);
    // 探测上下文不参与终端渲染，立即归还 GPU 资源。
    context?.getExtension("WEBGL_lose_context")?.loseContext();
  } catch {
    cachedWebglSupport = false;
  }

  return cachedWebglSupport;
}

function shouldAttemptWebgl(renderer: TerminalRenderer): boolean {
  if (renderer !== "webgl") {
    return false;
  }
  return canUseWebglRenderer();
}

interface TerminalProps {
  sessionId: string;
  onExit?: () => void;
  allowIndependentFocus?: boolean;
  runnerOptions?: {
    autoScroll: boolean;
    wordWrap: boolean;
    onAutoScrollChange: (enabled: boolean) => void;
    onReady: (sessionId: string) => void;
    onCommandComplete: (sessionId: string, code: number | null) => void;
  };
  onClose?: () => void;
}

type AgentFileDropPayload = {
  type: "krosna-agent-files";
  projectPath: string;
  entries: AgentFileDropEntry[];
};

interface SideQuestionDraft {
  agent: AgentCliInfo;
  context: SanitizedTerminalSelection;
  sourceSessionName: string;
  projectPath: string;
}

type PendingTerminalLink =
  | { kind: "external"; href: string; anchor?: TerminalLinkAnchor }
  | {
      kind: "file";
      path: ParsedPath;
      context: TerminalLinkContext;
      anchor?: TerminalLinkAnchor;
      resolution?: TerminalLinkResolution;
      selectedPath?: string;
    };

interface TerminalImagePreview {
  src: string;
  alt: string;
  x: number;
  y: number;
}

const IMAGE_REFERENCE_PATTERN = /\.(?:png|jpe?g|gif|webp|bmp|svg|avif)(?:$|[?#])/i;

function isImageReference(value: string): boolean {
  return IMAGE_REFERENCE_PATTERN.test(value.trim());
}

export function normalizeDecscusrCursorStyle(param: number | undefined): {
  cursorBlink: boolean;
  cursorStyle: "block" | "underline" | "bar";
} | null {
  switch (param) {
    case undefined:
    case 0:
    case 1:
    case 2:
      return { cursorBlink: false, cursorStyle: "block" };
    case 3:
    case 4:
      return { cursorBlink: false, cursorStyle: "underline" };
    case 5:
    case 6:
      return { cursorBlink: false, cursorStyle: "bar" };
    default:
      return null;
  }
}

function Terminal({ sessionId, onExit, onClose, allowIndependentFocus = false, runnerOptions }: TerminalProps) {
  const resumeSession = useResumeSession();
  const exitCode = useAppStore((state) => state.terminalExitCodeBySession[sessionId]);
  const { t } = useTranslation();
  const runtimeId = useId();
  const containerRef = useRef<HTMLDivElement>(null);
  const terminalHostRef = useRef<HTMLDivElement>(null);
  const terminalRef = useRef<XTerm | null>(null);
  const onExitRef = useRef(onExit);
  const runnerOptionsRef = useRef(runnerOptions);
  runnerOptionsRef.current = runnerOptions;
  const onCloseRef = useRef(onClose);
  const lastPasteTriggerAtRef = useRef(0);
  const pasteGateRef = useRef<ReturnType<typeof createTerminalPasteGate> | null>(null);
  const pendingTitleInputRef = useRef("");
  const pendingTitleEscapeSequenceRef = useRef("");
  const pendingSubmissionInputRef = useRef("");
  const pendingSubmissionEscapeSequenceRef = useRef("");
  const enqueueInputRef = useRef<((operation: () => Promise<void>) => Promise<void>) | null>(null);
  const activityTrackerRef = useRef<ReturnType<typeof createTerminalActivityTracker> | null>(null);
  const terminalInputRef = useRef<((data: string) => void) | null>(null);
  const sideQuestionSubmittingRef = useRef(false);
  const outputFrameGateRef = useRef<ReturnType<typeof createTerminalOutputFrameGate> | null>(null);
  const suppressedFocusSequenceUntilRef = useRef(0);
  const processedResourceDropStartedAtRef = useRef<number | null>(null);
  const [isExternalFileDragOver, setIsExternalFileDragOver] = useState(false);
  const [isAgentFileDragOver, setIsAgentFileDragOver] = useState(false);
  const [contextMenuSelection, setContextMenuSelection] = useState("");
  const [contextMenuOpen, setContextMenuOpen] = useState(false);
  const [installedAgents, setInstalledAgents] = useState<AgentCliInfo[]>([]);
  const [sideQuestionDraft, setSideQuestionDraft] = useState<SideQuestionDraft | null>(null);
  const [sideQuestionText, setSideQuestionText] = useState("");
  const [pendingTerminalLink, updatePendingTerminalLink] = useState<PendingTerminalLink | null>(null);
  const [imagePreview, setImagePreview] = useState<TerminalImagePreview | null>(null);
  const [openingTerminalLink, setOpeningTerminalLink] = useState(false);
  const openingTerminalLinkRef = useRef(false);
  const captureInputForAutoTitleRef = useRef<((data: string) => void) | undefined>(undefined);
  const isDropPositionInsideTerminalRef = useRef<((position: { x: number; y: number }) => boolean) | undefined>(undefined);
  const currentSessionPathRef = useRef("");
  const currentSessionAgentIdRef = useRef<string | undefined>(undefined);
  const currentTerminalDirectoryRef = useRef("");
  const resolveLinkedFileRef = useRef(createTerminalFileLinkResolver(resolveTerminalLink));
  const [linkCopier] = useState(() => createTerminalLinkCopier(
    resolveLinkedFileRef.current, (text) => navigator.clipboard.writeText(text),
  ));
  const setPendingTerminalLink = useCallback((next: SetStateAction<PendingTerminalLink | null>) => {
    linkCopier.cancel();
    updatePendingTerminalLink(next);
  }, [linkCopier]);
  const linkActivationGateRef = useRef(createTerminalLinkActivationGate(() => terminalRef.current?.hasSelection() ?? false));
  const currentSessionNameRef = useRef("");
  const isNativePowerShellTerminalRef = useRef(false);
  const terminalIntegrationReportedRef = useRef(false);
  const terminalCommandWatcherRef = useRef(createTerminalCommandWatcher());
  const imagePreviewRequestRef = useRef(0);
  const imagePreviewDismissTimerRef = useRef<number | null>(null);
  const lastPointerClientRef = useRef<TerminalLinkAnchor | null>(null);

  const activeTheme = useAppStore((s) => s.activeTheme());
  const fontSize = useAppStore((s) => s.terminalFontSize);
  const cursorBlink = useAppStore((s) => s.terminalCursorBlink);
  const terminalScrollback = useRef(useAppStore.getState().terminalScrollback).current;
  const terminalRenderer = useAppStore((s) => s.terminalRenderer);
  const resourceDragState = useAppStore((s) => s.resourceDragState);
  const setResourceDragState = useAppStore((s) => s.setResourceDragState);
  const updateSession = useAppStore((s) => s.updateSession);
  const openFileTab = useAppStore((s) => s.openFileTab);
  const isFocusedWorkspaceSession = useAppStore((s) =>
    s.activeSessionId === sessionId
  );
  const setTerminalCompletionIntegration = useAppStore(
    (s) => s.setTerminalCompletionIntegration,
  );
  const currentSession = useAppStore((s) =>
    s.sessions.find((session) => session.id === sessionId)
      ?? (runnerOptions ? Object.values(s.projectSessions).flat().find((session) => session.id === sessionId) : undefined)
  );
  const terminalBehavior = getAgentTerminalBehavior(currentSession?.agentId);
  const forceStableCursor = terminalBehavior.forceStableCursor === true;
  const termTheme = getTerminalTheme(activeTheme);
  const currentSessionPath = currentSession?.path ?? "";
  currentTerminalDirectoryRef.current = currentSession?.terminalWorkingDirectory ?? currentSessionPath;

  useLayoutEffect(() => {
    setPendingTerminalLink(null);
    return linkCopier.cancel;
  }, [currentSessionPath, sessionId, linkCopier, setPendingTerminalLink]);

  useEffect(() => {
    if (currentSession?.agentId !== "powershell") {
      setTerminalCompletionIntegration(sessionId, {
        shell: "unsupported",
        status: "unavailable",
        reason: "unsupported-shell",
        updatedAt: Date.now(),
      });
      return;
    }

    setTerminalCompletionIntegration(sessionId, {
      shell: "powershell",
      status: "pending",
      updatedAt: Date.now(),
    });
    const verificationTimeout = window.setTimeout(() => {
      if (terminalIntegrationReportedRef.current) return;
      setTerminalCompletionIntegration(sessionId, {
        shell: "powershell",
        status: "unavailable",
        reason: "integration-not-reported",
        updatedAt: Date.now(),
      });
    }, 5_000);
    return () => window.clearTimeout(verificationTimeout);
  }, [currentSession?.agentId, sessionId, setTerminalCompletionIntegration]);

  const reportInputError = useCallback((error: unknown) => {
    const key = terminalInputErrorKey(error);
    if (!key) { console.error(error); return; }
    if (key === "terminal.inputClosed" && !terminalRef.current) return;
    message.error({ key: `terminal-input:${sessionId}:${key}`, content: t(key) });
  }, [sessionId, t]);

  const reportPasteError = useCallback((error: unknown) => {
    if (terminalInputErrorKey(error)) { reportInputError(error); return; }
    console.error("Terminal paste failed:", error);
    const key = error instanceof Error ? error.message : String(error);
    message.error(t(key.startsWith("terminal.clipboard") ? key : "terminal.clipboardPasteFailed"));
  }, [reportInputError, t]);

  const pasteIntoTerminal = useCallback(async (
    term: XTerm | null,
    content?: TerminalClipboardContent,
  ) => {
    const gate = pasteGateRef.current;
    const session = useAppStore.getState().sessions.find((item) => item.id === sessionId);
    if (!term || !gate || !session?.active || session.status === "starting") {
      message.warning(t("terminal.sessionDisconnected"));
      return;
    }
    await gate.paste(async () => {
      const clipboard = content ?? await readTerminalClipboard(navigator.clipboard);
      if (clipboard.kind === "empty") {
        message.warning(t("terminal.clipboardEmpty"));
        return "";
      }
      let text: string;
      if (clipboard.kind === "text") {
        text = clipboard.text;
      } else {
        if (!isAiAgentId(session.agentId)) throw new Error("terminal.clipboardImageAgentOnly");
        const loadingKey = `clipboard-image-${crypto.randomUUID()}`;
        message.info({ key: loadingKey, content: t("terminal.clipboardImagePreparing"), duration: 0 });
        try {
          const dataBase64 = await encodeClipboardImage(clipboard.blob);
          const saved = await saveTerminalClipboardImage(sessionId, dataBase64, clipboard.blob.type);
          const latest = useAppStore.getState().sessions.find((item) => item.id === sessionId);
          if (pasteGateRef.current !== gate || !latest?.active || latest.status === "starting"
            || latest.agentId !== session.agentId) throw new Error("terminal.clipboardSessionChanged");
          // 写入前持久化保护；IPC 交付不确定时保留引用，避免误回收。
          await retainClipboardImage(sessionId, saved.referenceId);
          text = formatClipboardImageReference(session.agentId, saved.path);
        } finally {
          message.destroy(loadingKey);
        }
      }
      const latest = useAppStore.getState().sessions.find((item) => item.id === sessionId);
      if (pasteGateRef.current !== gate || !latest?.active || latest.status === "starting"
        || latest.agentId !== session.agentId) {
        throw new Error("terminal.clipboardSessionChanged");
      }
      return text;
    });
  }, [sessionId, t]);

  useEffect(() => {
    let disposed = false;
    void inspectAgentClis()
      .then((agents) => {
        if (!disposed) setInstalledAgents(agents.filter((agent) => agent.installed));
      })
      .catch((error) => {
        console.warn("Failed to inspect agents for terminal context menu:", error);
        if (!disposed) setInstalledAgents([]);
      });
    return () => {
      disposed = true;
    };
  }, []);

  const commitAutoTitle = useCallback(() => {
    const prompt = pendingTitleInputRef.current;
    pendingTitleInputRef.current = "";
    pendingTitleEscapeSequenceRef.current = "";
    setSessionTitlePrompt(sessionId, prompt);
  }, [sessionId]);

  const captureInputForAutoTitle = useCallback(
    (data: string) => {
      if (
        !currentSession ||
        currentSession.titleSource === "manual" ||
        currentSession.generatedTitle
      ) {
        return;
      }

      const result = consumeTerminalTitleInput(
        pendingTitleInputRef.current,
        data,
        pendingTitleEscapeSequenceRef.current
      );

      pendingTitleInputRef.current = result.nextValue;
      pendingTitleEscapeSequenceRef.current = result.pendingSequence;

      if (result.shouldCommit) {
        commitAutoTitle();
      }
    },
    [commitAutoTitle, currentSession]
  );

  const contextMenuItems: MenuProps["items"] = [
    {
      key: "copy",
      label: t("terminal.copy"),
      icon: <CopyOutlined />,
      extra: runnerOptions ? "Ctrl+C" : undefined,
      disabled: !contextMenuSelection,
    },
    {
      key: "paste",
      label: t("terminal.paste"),
      icon: <SnippetsOutlined />,
      extra: runnerOptions ? "Ctrl+V" : undefined,
    },
    {
      key: "select-all",
      label: t("terminal.selectAll"),
      icon: <SelectOutlined />,
      extra: runnerOptions ? "Ctrl+A" : undefined,
    },
    { type: "divider" },
    {
      key: "ask-in-sidebar",
      label: t("terminal.askInSidebar"),
      icon: <MessageOutlined />,
      disabled: !contextMenuSelection || installedAgents.length === 0,
      children: installedAgents.map((agent) => ({
        key: `ask-in-sidebar:${agent.id}`,
        label: agent.name,
        icon: <AgentIcon agentId={agent.id} size={15} />,
      })),
    },
    { type: "divider" },
    ...(!runnerOptions && currentSession ? [{
      key: "view-history",
      label: t("terminal.viewHistory"),
      icon: <ReloadOutlined />,
    }] : []),
    {
      key: "clear-input",
      label: t(runnerOptions ? "bottomRunner.clear" : "terminal.clearInput"),
      icon: <DeleteOutlined />,
      extra: "Ctrl+L",
    },
  ];

  useEffect(() => {
    pendingTitleInputRef.current = "";
    pendingTitleEscapeSequenceRef.current = "";
  }, [sessionId]);

  const handleContextMenuClick = useCallback(
    async (key: string) => {
      setContextMenuOpen(false);
      const term = terminalRef.current;
      if (key === "view-history" && currentSession && !runnerOptions) {
        useTerminalRecoveryStore.getState().setHistorySession(currentSession);
        return;
      }
      if (key.startsWith("ask-in-sidebar:")) {
        const agentId = key.slice("ask-in-sidebar:".length);
        const agent = installedAgents.find((item) => item.id === agentId);
        const context = sanitizeTerminalSelection(contextMenuSelection);
        if (!agent || !currentSession || !context.text) return;
        sideQuestionSubmittingRef.current = false;
        setSideQuestionText("");
        setSideQuestionDraft({
          agent,
          context,
          sourceSessionName: currentSession.name,
          projectPath: currentSession.path,
        });
        return;
      }
      switch (key) {
        case "copy":
          if (contextMenuSelection) {
            await navigator.clipboard.writeText(contextMenuSelection).catch(() => {});
          }
          break;
        case "paste":
          await pasteIntoTerminal(term);
          break;
        case "select-all":
          term?.selectAll();
          break;
        case "clear-input":
          if (runnerOptions) {
            window.dispatchEvent(new CustomEvent("terminal:clear", { detail: { sessionId } }));
          } else terminalInputRef.current?.("\x15");
          break;
      }
    },
    [contextMenuSelection, currentSession, installedAgents, pasteIntoTerminal, reportInputError, runnerOptions, sessionId, t]
  );

  const closeSideQuestionComposer = useCallback(() => {
    setSideQuestionDraft(null);
    setSideQuestionText("");
  }, []);

  const handleSideQuestionSubmit = useCallback(() => {
    if (sideQuestionSubmittingRef.current) return;
    const draft = sideQuestionDraft;
    const question = sideQuestionText.trim();
    if (!draft || !question) return;

    const launch = () => {
      if (sideQuestionSubmittingRef.current) return;
      sideQuestionSubmittingRef.current = true;
      if (draft.context.truncated) {
        void message.info(t("terminal.sideQuestionTruncated"));
      }
      openAuxiliaryQuestion({
        projectPath: draft.projectPath,
        agent: draft.agent,
        question,
        prompt: buildSideQuestionPrompt({
          question,
          context: draft.context.text,
          sourceSessionName: draft.sourceSessionName,
          projectPath: draft.projectPath,
        }),
      });
      closeSideQuestionComposer();
    };

    if (draft.context.potentialSecret) {
      Modal.confirm({
        centered: true,
        transitionName: "",
        maskTransitionName: "",
        title: t("terminal.sensitiveSideQuestionTitle"),
        content: t("terminal.sensitiveSideQuestionContent"),
        okText: t("terminal.sendToAgent"),
        cancelText: t("common.cancel"),
        onOk: launch,
      });
      return;
    }

    launch();
  }, [closeSideQuestionComposer, sideQuestionDraft, sideQuestionText, t]);

  const handleContextMenuOpenChange = useCallback((open: boolean) => {
    setContextMenuOpen(open);
    if (!open) return;
    const term = terminalRef.current;
    setContextMenuSelection(term?.hasSelection() ? term.getSelection() : "");
  }, []);

  const openTerminalLink = useCallback(async (link: PendingTerminalLink, mode: TerminalFileOpenMode = "default") => {
    if (openingTerminalLinkRef.current) return;

    linkCopier.cancel();
    openingTerminalLinkRef.current = true;
    setOpeningTerminalLink(true);
    try {
      if (link.kind === "external") {
        await openExternalUrl(link.href);
        return true;
      }

      const resolution = await resolveLinkedFileRef.current(
        link.context,
        link.selectedPath ?? link.path.filePath,
        true,
      );
      if (resolution.targets.length === 0 && !resolution.truncated) {
        message.error(t("terminal.linkedFileMissing", { path: link.path.filePath }));
        return false;
      }
      const target = getUnambiguousTerminalTarget(resolution);
      if (!target) {
        setPendingTerminalLink({ ...link, resolution, selectedPath: undefined });
        return false;
      }

      await openTerminalFileTarget(target, link.context, link.path, {
        inspect: inspectProjectFile,
        openSystem: openInAssociatedApplication,
        openExplorer: openInFileManager,
        openPreview: (path) => {
          assertTerminalLinkProject(link.context, useAppStore.getState().currentProject?.path);
          openAuxiliaryFile({ projectPath: link.context.projectPath, path, preview: true });
        },
        openEditor: (path, location) => {
          assertTerminalLinkProject(link.context, useAppStore.getState().currentProject?.path);
          openFileTab(path, { preview: false });
          if (location) {
            requestFileNavigation({
              path,
              lineNumber: location.line,
              startColumn: location.column,
              endColumn: location.column,
              requestId: crypto.randomUUID(),
            });
          }
        },
      }, mode);
      return true;
    } catch (error) {
      const path = link.kind === "file" ? link.path.filePath : link.href;
      console.error("Terminal link opening failed", error);
      message.error(
        error instanceof Error && error.message === TERMINAL_LINK_CONTEXT_CHANGED
          ? t(TERMINAL_LINK_CONTEXT_CHANGED)
          : link.kind === "file"
          ? t("terminal.openLinkedFileFailed", { path })
          : t("terminal.openLinkFailed", { path }),
      );
      return false;
    } finally {
      openingTerminalLinkRef.current = false;
      setOpeningTerminalLink(false);
    }
  }, [linkCopier, openFileTab, setPendingTerminalLink, t]);

  const resolveLinkAnchor = useCallback((event?: Pick<MouseEvent, "clientX" | "clientY">): TerminalLinkAnchor | undefined => {
    if (event && (event.clientX !== 0 || event.clientY !== 0)) {
      return { x: event.clientX, y: event.clientY };
    }
    if (lastPointerClientRef.current) {
      return lastPointerClientRef.current;
    }
    const bounds = containerRef.current?.getBoundingClientRect();
    if (!bounds) return undefined;
    return { x: bounds.left + bounds.width / 2, y: bounds.top + bounds.height / 2 };
  }, []);

  const activateTerminalFileLink = useCallback((
    path: ParsedPath,
    openDirectly: boolean,
    event?: MouseEvent,
    anchorOverride?: TerminalLinkAnchor,
  ) => {
    // xterm 会把同一链接范围内的拖选也当成 activate，必须优先保留文字选择。
    if (terminalRef.current?.hasSelection()) return;
    const anchor = anchorOverride ?? resolveLinkAnchor(event);
    const link: PendingTerminalLink = {
      kind: "file",
      path,
      context: {
        projectPath: currentSessionPathRef.current,
        workingDirectory: currentTerminalDirectoryRef.current,
      },
      anchor,
    };
    return linkActivationGateRef.current.activate(
      () => openDirectly ? openTerminalLink(link) : setPendingTerminalLink(link),
      openDirectly,
    );
  }, [openTerminalLink, resolveLinkAnchor, setPendingTerminalLink]);

  useEffect(() => () => linkActivationGateRef.current.dispose(), [sessionId]);

  const handleConfirmTerminalLinkOpen = useCallback(async (mode: TerminalFileOpenMode = "default") => {
    if (!pendingTerminalLink || openingTerminalLink) return;

    if (await openTerminalLink(pendingTerminalLink, mode)) {
      updatePendingTerminalLink((current) => current === pendingTerminalLink ? null : current);
    }
  }, [openTerminalLink, openingTerminalLink, pendingTerminalLink]);

  const handleCopyTerminalLink = useCallback(async () => {
    if (!pendingTerminalLink || openingTerminalLinkRef.current) return;
    try {
      if (!await linkCopier.copy(pendingTerminalLink)) return;
      message.success(t("terminal.fileLinkPathCopied"));
      updatePendingTerminalLink((current) => current === pendingTerminalLink ? null : current);
    } catch {
      message.error(t("common.copyFailed"));
    }
  }, [linkCopier, pendingTerminalLink, t]);

  const handleCancelTerminalLink = useCallback(() => {
    if (!openingTerminalLink) setPendingTerminalLink(null);
  }, [openingTerminalLink, setPendingTerminalLink]);

  const handleTerminalPointerUpCapture = useCallback((event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0) return;
    lastPointerClientRef.current = { x: event.clientX, y: event.clientY };
  }, []);

  const isDropPositionInsideTerminal = useCallback((position: { x: number; y: number }) => {
    const container = containerRef.current;
    if (!container) return false;
    // 将物理像素转换为 CSS 像素
    const cssX = position.x / window.devicePixelRatio;
    const cssY = position.y / window.devicePixelRatio;
    const rect = container.getBoundingClientRect();
    return (
      cssX >= rect.left &&
      cssX <= rect.right &&
      cssY >= rect.top &&
      cssY <= rect.bottom
    );
  }, []);

  const isClientPointInsideTerminal = useCallback((position: { x: number; y: number }) => {
    const container = containerRef.current;
    if (!container) return false;
    const rect = container.getBoundingClientRect();
    return (
      position.x >= rect.left &&
      position.x <= rect.right &&
      position.y >= rect.top &&
      position.y <= rect.bottom
    );
  }, []);

  const handleAgentFileDragEnter = useCallback((event: ReactDragEvent<HTMLDivElement>) => {
    if (!hasAgentFileDragPayload(event.dataTransfer)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    setIsAgentFileDragOver(true);
  }, []);

  const handleAgentFileDragOver = useCallback((event: ReactDragEvent<HTMLDivElement>) => {
    if (!hasAgentFileDragPayload(event.dataTransfer)) return;
    event.preventDefault();
    event.dataTransfer.dropEffect = "copy";
    setIsAgentFileDragOver(true);
  }, []);

  const handleAgentFileDragLeave = useCallback((event: ReactDragEvent<HTMLDivElement>) => {
    const relatedTarget = event.relatedTarget;
    if (relatedTarget instanceof Node && event.currentTarget.contains(relatedTarget)) {
      return;
    }
    setIsAgentFileDragOver(false);
  }, []);

  const insertFileReferencesRef = useRef<((payload: Pick<AgentFileDropPayload, "projectPath" | "entries">) => Promise<void>) | null>(null);

  const handleAgentFileDrop = useCallback(
    async (event: ReactDragEvent<HTMLDivElement>) => {
      const payload = readAgentFileDragPayload(event.dataTransfer);
      if (!payload || payload.entries.length === 0) return;

      event.preventDefault();
      event.stopPropagation();
      setIsAgentFileDragOver(false);

      try {
        await insertFileReferencesRef.current?.(payload);
      } catch (error) {
        message.error(error instanceof Error ? error.message : t("terminal.dropFilesFailed"));
      }
    },
    [currentSession?.agentId, sessionId, t]
  );

  const insertAgentFileReferences = useCallback(
    async (payload: Pick<AgentFileDropPayload, "projectPath" | "entries">) => {
      const sessionPath = currentSessionPathRef.current;
      const agentId = currentSession?.agentId;
      const hasDirectory = payload.entries.some((entry) => entry.kind === "directory");
      if (agentId === "antigravity" && hasDirectory) {
        const confirmed = await confirmAntigravityDirectoryDrop(t);
        if (!confirmed) return;
      }

      const text = buildAgentFileReferencePrompt({
        agentId,
        entries: payload.entries,
      });
      if (!text) return;
      if (currentSessionPathRef.current !== sessionPath) return;

      const tracker = activityTrackerRef.current;
      const insert = async () => {
        if (tracker) await tracker.write(text, () => ptyInput(sessionId, text), true);
        else await ptyInput(sessionId, text);
      };
      if (enqueueInputRef.current) await enqueueInputRef.current(insert);
      else await insert();
      message.success(t("terminal.agentFilesInserted", { count: payload.entries.length }));
    },
    [currentSession?.agentId, sessionId, t]
  );

  insertFileReferencesRef.current = insertAgentFileReferences;

  useEffect(() => {
    if (!resourceDragState || resourceDragState.type !== "agent-resource") {
      setIsAgentFileDragOver(false);
      processedResourceDropStartedAtRef.current = null;
      return;
    }

    const insideTerminal = isClientPointInsideTerminal({
      x: resourceDragState.x,
      y: resourceDragState.y,
    });

    if (resourceDragState.phase === "dragging") {
      setIsAgentFileDragOver(insideTerminal);
      return;
    }

    setIsAgentFileDragOver(false);
    if (!insideTerminal || processedResourceDropStartedAtRef.current === resourceDragState.startedAt) {
      return;
    }

    processedResourceDropStartedAtRef.current = resourceDragState.startedAt;
    setResourceDragState(null);
    void insertAgentFileReferences({
      projectPath: resourceDragState.projectPath,
      entries: resourceDragState.entries,
    }).catch((error) => message.error(error instanceof Error ? error.message : t("terminal.dropFilesFailed")));
  }, [
    insertAgentFileReferences,
    isClientPointInsideTerminal,
    resourceDragState,
    setResourceDragState,
    t,
  ]);

  // Keep refs in sync with latest props
  onExitRef.current = onExit;
  onCloseRef.current = onClose;
  captureInputForAutoTitleRef.current = captureInputForAutoTitle;
  isDropPositionInsideTerminalRef.current = isDropPositionInsideTerminal;
  currentSessionPathRef.current = currentSessionPath;
  currentSessionAgentIdRef.current = currentSession?.agentId;
  currentSessionNameRef.current = currentSession?.name ?? "";
  isNativePowerShellTerminalRef.current = currentSession?.agentId === "powershell";

  const cancelImagePreviewDismissal = useCallback(() => {
    if (imagePreviewDismissTimerRef.current !== null) {
      window.clearTimeout(imagePreviewDismissTimerRef.current);
      imagePreviewDismissTimerRef.current = null;
    }
  }, []);

  const hideImagePreview = useCallback(() => {
    cancelImagePreviewDismissal();
    imagePreviewRequestRef.current += 1;
    setImagePreview(null);
  }, [cancelImagePreviewDismissal]);

  const scheduleImagePreviewDismissal = useCallback(() => {
    cancelImagePreviewDismissal();
    imagePreviewDismissTimerRef.current = window.setTimeout(hideImagePreview, 120);
  }, [cancelImagePreviewDismissal, hideImagePreview]);

  const previewPosition = useCallback((event: MouseEvent) => {
    const bounds = containerRef.current?.getBoundingClientRect();
    if (!bounds) return null;
    return {
      x: Math.max(8, Math.min(event.clientX - bounds.left + 14, bounds.width - 328)),
      y: Math.max(8, Math.min(event.clientY - bounds.top + 14, bounds.height - 248)),
    };
  }, []);

  const showLocalImagePreview = useCallback((path: ParsedPath, event: MouseEvent) => {
    if (!isImageReference(path.filePath)) return;
    const position = previewPosition(event);
    if (!position) return;
    cancelImagePreviewDismissal();
    const requestId = imagePreviewRequestRef.current + 1;
    imagePreviewRequestRef.current = requestId;
    void resolveLinkedFileRef.current({
      projectPath: currentSessionPathRef.current,
      workingDirectory: currentTerminalDirectoryRef.current,
    }, path.filePath)
      .then((resolution) => {
        const target = getUnambiguousTerminalTarget(resolution);
        if (!target) throw new Error("Ambiguous or missing image path");
        return readImagePreview(target.path);
      })
      .then(({ dataUrl }) => {
        if (imagePreviewRequestRef.current === requestId) {
          setImagePreview({ src: dataUrl, alt: path.filePath, ...position });
        }
      })
      .catch(() => {
        if (imagePreviewRequestRef.current === requestId) setImagePreview(null);
      });
  }, [cancelImagePreviewDismissal, previewPosition]);

  const showExternalImagePreview = useCallback((url: string, event: MouseEvent) => {
    if (!isImageReference(url)) return;
    const position = previewPosition(event);
    if (!position) return;
    cancelImagePreviewDismissal();
    imagePreviewRequestRef.current += 1;
    setImagePreview({ src: url, alt: url, ...position });
  }, [cancelImagePreviewDismissal, previewPosition]);

  useEffect(() => () => cancelImagePreviewDismissal(), [cancelImagePreviewDismissal]);

  useEffect(() => {
    if (!containerRef.current || !terminalHostRef.current) return;
    const container = containerRef.current;
    const terminalHost = terminalHostRef.current;
    let initialRunnerSnapshot = runnerOptionsRef.current
      ? useRunnerOutputStore.getState().entries[sessionId]?.snapshot : undefined;
    const lifetime = new AbortController();
    const restoringShellHistory = !runnerOptionsRef.current && shouldRestoreShellHistory(
      useAppStore.getState().sessions.find((session) => session.id === sessionId),
    );
    let restoringTerminalOutput = Boolean(initialRunnerSnapshot) || restoringShellHistory;
    let unregisterRunnerOutput = () => {};
    let unregisterTerminalRecovery = () => {};
    let filePathProviderRef: FilePathLinkProvider | null = null;
    let oscActivationSequence = 0;
    const resolveOscFilePath = async (
      candidate: ParsedPath,
      range?: IBufferRange,
    ): Promise<ParsedPath> => {
      if (!range || !filePathProviderRef) return candidate;
      try {
        const resolution = await resolveLinkedFileRef.current({
          projectPath: currentSessionPathRef.current,
          workingDirectory: currentTerminalDirectoryRef.current,
        }, candidate.filePath);
        if (resolution.targets.length > 0 || resolution.truncated) {
          return candidate;
        }
      } catch {
        // OSC 8 目标失效时回退到可见终端文本，处理 ConPTY 截断超长中文路径的场景。
      }
      return (await filePathProviderRef.resolveLinkAtRange(range)) ?? candidate;
    };

    const webLinkHandler = createTerminalWebLinkHandler(
      (uri) => {
        const anchor = resolveLinkAnchor();
        linkActivationGateRef.current.activate(() => setPendingTerminalLink({ kind: "external", href: uri, anchor }));
      },
      showExternalImagePreview,
      scheduleImagePreviewDismissal,
      {
        activate: (path, event, location, range) => {
          if (terminalRef.current?.hasSelection()) return;
          const openDirectly = Boolean(event.ctrlKey || event.metaKey);
          const candidate: ParsedPath = { filePath: path, ...location };
          if (!range || !filePathProviderRef) {
            return activateTerminalFileLink(candidate, openDirectly, event);
          }
          const anchor = resolveLinkAnchor(event);
          const sequence = ++oscActivationSequence;
          void resolveOscFilePath(candidate, range).then((resolved) => {
            if (lifetime.signal.aborted || sequence !== oscActivationSequence || terminalRef.current?.hasSelection()) return;
            activateTerminalFileLink(resolved, openDirectly, event, anchor);
          });
        },
        hover: (path, event) => showLocalImagePreview({ filePath: path }, event),
        fallbackActivate: (_uri, event, range) => {
          if (!range || !filePathProviderRef || terminalRef.current?.hasSelection()) return;
          const openDirectly = Boolean(event.ctrlKey || event.metaKey);
          const anchor = resolveLinkAnchor(event);
          const sequence = ++oscActivationSequence;
          void filePathProviderRef.resolveLinkAtRange(range).then((resolved) => {
            if (!resolved || lifetime.signal.aborted || sequence !== oscActivationSequence || terminalRef.current?.hasSelection()) return;
            activateTerminalFileLink(resolved, openDirectly, event, anchor);
          });
        },
      },
    );

    const initialTheme = getTerminalTheme(useAppStore.getState().activeTheme());
    const term = new XTerm({
      ...(initialRunnerSnapshot ? { cols: initialRunnerSnapshot.cols, rows: initialRunnerSnapshot.rows } : {}),
      fontFamily: TERMINAL_FONT_FAMILY,
      fontSize,
      theme: initialTheme.theme,
      minimumContrastRatio: initialTheme.minimumContrastRatio,
      cursorBlink: forceStableCursor ? false : cursorBlink,
      scrollback: terminalScrollback,
      // TUI 开启鼠标协议后，普通点击直接传给应用；Shift 拖选沿用 xterm 原生行为。
      mouseEventsRequireAlt: false,
      disableStdin: !currentSession?.active || currentSession?.status === "starting",
      // OSC 8 超链接优先于文本链接，必须显式接入应用的确认及原生打开流程。
      linkHandler: webLinkHandler,
    });
    initializePtyTextLayout(term);

    const fitAddon = new FitAddon();
    term.loadAddon(fitAddon);
    // URL 链接：单击后先确认，再使用 Tauri 原生方式打开系统浏览器。
    term.loadAddon(
      new WebLinksAddon((event, uri) => {
        webLinkHandler.activate(event, uri);
      }, {
        urlRegex: TERMINAL_WEB_URL_PATTERN,
        hover: (event, uri) => showExternalImagePreview(uri, event),
        leave: scheduleImagePreviewDismissal,
      }),
    );

    // 悬浮可复用验证缓存，实际打开重新检查；项目外路径仅交给系统程序。
    const filePathProvider = new FilePathLinkProvider(
      term,
      activateTerminalFileLink,
      async (parsed) => {
        const resolution = await resolveLinkedFileRef.current({
          projectPath: currentSessionPathRef.current,
          workingDirectory: currentTerminalDirectoryRef.current,
        }, parsed.filePath);
        return resolution.targets.length > 0 || resolution.truncated;
      },
      showLocalImagePreview,
      scheduleImagePreviewDismissal,
    );
    filePathProviderRef = filePathProvider;
    const filePathDisposable = term.registerLinkProvider(filePathProvider);
    // FitAddon 读取 parentElement 尺寸，必须挂载到无内边距、无边框的宿主节点。
    term.open(terminalHost);
    if ("__KROSNA_GPUI__" in window) registerWorkspaceTerminal(terminalHost, term, lifetime.signal);
    const disposeLinkMouseSuppression = installTerminalLinkMouseSuppression(term);
    const detachScrollbar = attachTerminalScrollbar(container, term);
    const disposeTextSelection = installTerminalTextSelection(term);
    term.attachCustomWheelEventHandler(createTerminalWheelHandler(() => {
      const screen = term.element?.querySelector<HTMLElement>(".xterm-screen");
      if (!screen) return null;
      return {
        agentId: currentSessionAgentIdRef.current,
        bufferType: term.buffer.active.type,
        mouseTrackingMode: term.modes.mouseTrackingMode,
        rows: term.rows,
        cols: term.cols,
        screen: screen.getBoundingClientRect(),
      };
    }, (data) => term.input(data, true)));
    terminalRef.current = term;
    const clearRunnerOutput = () => {
      runnerLogOutput?.flush();
      outputFrameGateRef.current?.flush();
      // 等已提交的输出解析后再清空，避免异步 write 把刚清掉的日志重新画出来。
      term.write("", () => {
        if (isTerminalDisposed) return;
        term.clear();
        term.clearSelection();
      });
    };
    const handleRunnerClear = (event: Event) => {
      if ((event as CustomEvent<{ sessionId: string }>).detail?.sessionId !== sessionId) return;
      clearRunnerOutput();
    };
    window.addEventListener("terminal:clear", handleRunnerClear);
    const runnerScroll = term.onScroll(() => {
      runnerScrollController?.onScroll();
    });
    const runnerScrollController = runnerOptionsRef.current ? createRunnerLogScroll(term, {
      following: runnerOptionsRef.current.autoScroll,
      onFollowingChange: (enabled) => runnerOptionsRef.current?.onAutoScrollChange(enabled),
      isVisible: () => Boolean(container.getClientRects().length),
    }) : null;
    const onRunnerWheel = (event: WheelEvent) => {
      if (!runnerScrollController) return;
      if (event.deltaY < 0) runnerScrollController.pause();
      queueMicrotask(() => runnerScrollController.userScrolled());
    };
    container.addEventListener("wheel", onRunnerWheel, { passive: true });
    const onRunnerPointerUp = () => runnerScrollController?.userScrolled();
    container.addEventListener("pointerup", onRunnerPointerUp);
    const searchAddon = runnerOptionsRef.current ? new SearchAddon({ highlightLimit: 10_000 }) : null;
    if (searchAddon) term.loadAddon(searchAddon);
    const runnerSearch = searchAddon ? createRunnerLogSearch(term, searchAddon, {
      pauseFollow: () => runnerScrollController?.pause(),
      isVisible: () => Boolean(container.getClientRects().length),
      decorations: () => {
        const theme = getTerminalTheme(useAppStore.getState().activeTheme()).theme;
        return { matchBorder: theme.cursor, activeMatchBorder: theme.foreground,
          matchOverviewRuler: theme.cursor!, activeMatchColorOverviewRuler: theme.foreground! };
      },
      onResults: (index, count) => useBottomRunnerStore.getState().setLogSearchResults(sessionId, index, count),
    }) : null;
    if (!restoringTerminalOutput) {
      runnerSearch?.update(useBottomRunnerStore.getState().searchBySession[sessionId] ?? EMPTY_RUNNER_LOG_SEARCH);
    }
    const unsubscribeRunner = runnerOptionsRef.current ? useBottomRunnerStore.subscribe((state, previous) => {
      if (!restoringTerminalOutput) runnerSearch?.update(state.searchBySession[sessionId] ?? EMPTY_RUNNER_LOG_SEARCH);
      if (state.autoScroll !== previous.autoScroll) runnerScrollController?.setFollowing(state.autoScroll);
    }) : () => {};

    const cursorStyleDisposable = forceStableCursor
      ? term.parser.registerCsiHandler({ intermediates: " ", final: "q" }, (params) => {
          const firstParam = Array.isArray(params[0]) ? params[0][0] : params[0];
          const cursorOptions = normalizeDecscusrCursorStyle(firstParam);
          if (!cursorOptions) return false;
          term.options.cursorBlink = false;
          term.options.cursorStyle = cursorOptions.cursorStyle;
          return true;
        })
      : null;

    const commandLifecycleDisposable = term.parser.registerOscHandler(133, (data) => {
      // 恢复的是已结束的画面，不能再次触发命令完成或其他进程副作用。
      if (restoringTerminalOutput) return true;
      const marker = data.split(";", 1)[0];
      if (marker !== "A" && marker !== "B" && marker !== "C" && marker !== "D") {
        return false;
      }

      const completion = terminalCommandWatcherRef.current.consumeOsc133(data, performance.now());
      if (runnerOptionsRef.current) {
        if (marker === "D") {
          const rawCode = data.split(";")[1];
          const code = rawCode?.trim() && Number.isFinite(Number(rawCode)) ? Number(rawCode) : null;
          runnerOptionsRef.current.onCommandComplete(sessionId, code);
        }
        return true;
      }
      const projectPath = currentSessionPathRef.current;
      const lifecycleCapability = data.split(";").find((part) =>
        part.startsWith("command-lifecycle="),
      );
      if (
        marker === "A" &&
        data.split(";").includes("krosna=1") &&
        isNativePowerShellTerminalRef.current
      ) {
        terminalIntegrationReportedRef.current = true;
        useAppStore.getState().setTerminalCompletionIntegration(sessionId, {
          shell: "powershell",
          status: lifecycleCapability === "command-lifecycle=enabled" ? "available" : "unavailable",
          reason:
            lifecycleCapability === "command-lifecycle=enabled"
              ? undefined
              : "command-lifecycle-unavailable",
          version: "1",
          updatedAt: Date.now(),
        });
      }
      if (completion && isNativePowerShellTerminalRef.current && projectPath) {
        const eventId = `terminal-command:${sessionId}:${completion.commandId}`;
        void emit("session-event", {
          id: eventId,
          revision: null,
          sessionId,
          projectPath,
          sessionName: currentSessionNameRef.current,
          eventType: "terminal_command_complete",
          title: "",
          body: "",
          severity:
            completion.exitCode === 0
              ? "success"
              : completion.exitCode === null
                ? "info"
                : "error",
          source: "terminal",
          requiresAttention: true,
          actionable: true,
          dedupeKey: eventId,
          createdAt: Date.now(),
          metadata: {
            commandId: completion.commandId,
            durationMs: completion.durationMs,
            exitCode: completion.exitCode,
          },
        }).catch((error) => {
          console.warn("Failed to dispatch terminal command completion:", error);
        });
      }
      return true;
    });

    let webglAddon: WebglAddon | null = null;
    let webglContextLossListener: { dispose(): void } | null = null;
    let fallbackAnimationFrame: number | null = null;
    let isTerminalDisposed = false;
    const reportRuntimeInputError = (error: unknown) => {
      if (isTerminalDisposed && terminalInputErrorKey(error) === "terminal.inputClosed") return;
      reportInputError(error);
    };
    let intersectsViewport = true;
    let rendererFailed = false;

    const disposeWebglAddon = () => {
      webglContextLossListener?.dispose();
      webglContextLossListener = null;
      const addon = webglAddon;
      webglAddon = null;
      addon?.dispose();
    };

    const fallbackToStandardRenderer = (reason: string, error?: unknown) => {
      rendererFailed = true;
      if (error) {
        console.warn(`[terminal:${sessionId}] WebGL renderer fallback (${reason})`, error);
      } else {
        console.warn(`[terminal:${sessionId}] WebGL renderer fallback (${reason})`);
      }
      disposeWebglAddon();
      rendering.contextLost();
      if (fallbackAnimationFrame !== null) {
        window.cancelAnimationFrame(fallbackAnimationFrame);
      }
      fallbackAnimationFrame = window.requestAnimationFrame(() => {
        fallbackAnimationFrame = null;
        if (
          isTerminalDisposed ||
          terminalRef.current !== term ||
          !containerRef.current ||
          containerRef.current.clientWidth === 0
        ) {
          return;
        }
        fitAddon.fit();
        scheduleSync();
        term.refresh(0, term.rows - 1);
      });
    };

    const activateWebglRenderer = () => {
      if (rendererFailed || isTerminalDisposed) return false;
      if (webglAddon) return true;
      if (!shouldAttemptWebgl(terminalRenderer)) {
        if (terminalRenderer === "webgl") {
          console.warn(`[terminal:${sessionId}] WebGL renderer unavailable, using standard renderer`);
        }
        return false;
      }

      try {
        const addon = new WebglAddon();
        const contextLossListener = addon.onContextLoss(() => {
          fallbackToStandardRenderer("context-loss");
        });
        webglAddon = addon;
        webglContextLossListener = contextLossListener;
        term.loadAddon(addon);
        return !rendererFailed;
      } catch (error) {
        fallbackToStandardRenderer("activation-failed", error);
        return false;
      }
    };

    const revealRepaint = createTerminalRevealRepaint({
      requestFrame: (callback) => window.requestAnimationFrame(callback),
      cancelFrame: (frame) => window.cancelAnimationFrame(frame),
      isVisible: () => !isTerminalDisposed && !document.hidden
        && container.clientWidth > 0 && container.clientHeight > 0,
      repaint: () => {
        try {
          webglAddon?.clearTextureAtlas();
          term.refresh(0, term.rows - 1);
        } catch (error) {
          fallbackToStandardRenderer("reveal repaint failed", error);
        }
      },
    });
    const rendering = terminalRenderingPool.register({
      attachWebgl: activateWebglRenderer,
      disposeWebgl: disposeWebglAddon,
      cursorBlink: forceStableCursor ? false : cursorBlink,
      setCursorBlink: (enabled) => { term.options.cursorBlink = enabled; },
      blur: () => term.blur(),
      refresh: () => scheduleSync(),
      repaint: () => revealRepaint.schedule(),
    });

    const setDiagnostics = useTerminalDiagnosticsStore.getState().setTerminalDiagnostics;
    const outputAcknowledgements = createTerminalOutputAcknowledgements({
      buffered: () => imeOutputGate.getBufferedChars() + outputFrameGate.getPendingWriteChars()
        + (runnerLogOutput?.getBufferedChars() ?? 0) > 0,
      afterParsed: (done) => term.write("", done),
    });
    const outputMonitor = createTerminalOutputMonitor({
      bufferedChars: () => imeOutputGate.getBufferedChars() + outputFrameGate.getBufferedChars()
        + (runnerLogOutput?.getBufferedChars() ?? 0),
      onSnapshot: (snapshot) => setDiagnostics(runtimeId, { sessionId, ...snapshot }),
      onPressureChange: (snapshot) => {
        // 只记录数量与耗时，不把终端文本或用户输入写入诊断日志。
        if (snapshot.overloaded) console.warn(`[terminal:${sessionId}] output backlog`, snapshot);
        else console.info(`[terminal:${sessionId}] output backlog cleared`, snapshot);
      },
    });

    // 帧保护在 IME 门控之前；输入法暂停另有容量和时间预算，防止长期积压。
    let frameNeedsCursorRefresh = false;
    const imeOutputGate = createTerminalImeOutputGate((data) => {
      const refreshCursor = frameNeedsCursorRefresh;
      frameNeedsCursorRefresh = false;
      outputMonitor.write(data, (output, onParsed) => {
        const finishRunnerWrite = runnerScrollController?.beforeWrite();
        writeTerminalOutputWithCursorRefresh(
          term,
          output,
          refreshCursor
            ? () => !isTerminalDisposed && Boolean(containerRef.current?.getClientRects().length)
            : undefined,
          () => {
            onParsed();
            if (output.length > 0 && !runnerOptionsRef.current) markTerminalRecoveryDirty(sessionId);
            finishRunnerWrite?.();
          },
        );
      });
      outputAcknowledgements.schedule();
    });
    const outputFrameGate = createTerminalOutputFrameGate(
      (data, synchronizedFrame) => {
        frameNeedsCursorRefresh ||= synchronizedFrame;
        imeOutputGate.write(data);
      },
      {
        enabled: /Windows/i.test(navigator.userAgent),
      },
    );
    outputFrameGateRef.current = outputFrameGate;
    const runnerLogOutput = runnerOptionsRef.current
      ? createRunnerLogOutput((data) => {
          outputFrameGate.write(data);
          outputAcknowledgements.schedule();
        }, () => useBottomRunnerStore.getState().colorizeLogs)
      : null;
    const drainRunnerOutput = async () => {
      await outputAcknowledgements.track(() => {
        runnerLogOutput?.flush();
        outputFrameGate.flush();
        imeOutputGate.compositionEnd();
      });
      if (lifetime.signal.aborted) throw new Error("Runner terminal was disposed");
    };
    setDiagnostics(runtimeId, { sessionId, ...outputMonitor.snapshot() });

    const enqueueInput = createTerminalInputQueue();
    enqueueInputRef.current = enqueueInput;
    const getSession = () => {
      const state = useAppStore.getState();
      return state.sessions.find((item) => item.id === sessionId)
        ?? (runnerOptionsRef.current
          ? state.projectSessions[currentSessionPathRef.current]?.find((item) => item.id === sessionId)
          : undefined);
    };
    const activityTracker = createTerminalActivityTracker(() => {
      if (!isTerminalDisposed && getSession()?.active) {
        updateSession(sessionId, { hasPromptHistory: true, lastActivityAt: Date.now() });
      }
    });
    activityTrackerRef.current = activityTracker;
    const confirmUserResponse = async (baseline: AgentUserResponseBaseline) => {
      const revision = await inferAgentUserResponse(sessionId, baseline.revision, baseline.eventType);
      if (isTerminalDisposed || revision === null || !isAgentUserResponseBaselineCurrent(getSession(), baseline)) return;
      updateSession(sessionId, {
        status: "running", statusRevision: revision,
        statusUpdatedAt: Date.now(), lastEventType: "user_response", lastActivityAt: Date.now(),
      });
    };
    const userResponseTracker = createTerminalAgentUserResponse({
      getSession,
      confirm: (baseline) => {
        void confirmUserResponse(baseline).catch(reportRuntimeInputError);
      },
    });
    const interruptTracker = createTerminalAgentInterrupt({
      getSession,
      getScreen: () => {
        const buffer = term.buffer.active;
        return Array.from({ length: Math.min(term.rows, 12) }, (_, index) => {
          const row = buffer.baseY + term.rows - Math.min(term.rows, 12) + index;
          return { row, text: buffer.getLine(row)?.translateToString(true) ?? "" };
        });
      },
      confirm: (baseline) => {
        void inferAgentInterrupt(sessionId, baseline.statusRevision ?? null).then((result) => {
          if (isTerminalDisposed || result === null || !interruptTracker.isCurrent(baseline)) return;
          updateSession(sessionId, {
            status: "waiting", statusRevision: result.revision,
            statusUpdatedAt: result.createdAt, lastEventType: "interrupted",
          });
        }).catch((error: unknown) => console.warn("Failed to reconcile terminal interrupt:", error));
      },
    });
    const titleDisposable = term.onTitleChange((title) => {
      if (!restoringTerminalOutput) interruptTracker.observeTitle(title);
    });
    const programStatusDisposable = term.parser.registerOscHandler(7501, (data) => {
      if (restoringTerminalOutput) return true;
      if (data === "?") {
        void enqueueInput(() => ptyInput(sessionId, "\x1b]7501;?\x1b\\")).catch(reportRuntimeInputError);
      } else {
        interruptTracker.observeProgramStatus(data);
        userResponseTracker.observeProgramStatus(data);
      }
      return true;
    });
    const parsedDisposable = term.onWriteParsed(() => {
      if (!restoringTerminalOutput) interruptTracker.observeScreen();
    });
    // 用实时 store 订阅覆盖终端重建与后台标签；只有离开运行状态时才请求一次恢复。
    const unsubscribeSession = useAppStore.subscribe((state, previous) => {
      const session = state.sessions.find((item) => item.id === sessionId);
      const before = previous.sessions.find((item) => item.id === sessionId);
      if (session === before) return;
      if (!session?.active || isSessionTurnRunning(session)) outputFrameGate.cancelCursorRestore();
      if (canRestoreTerminalInputCursor(session)
        && outputFrameGate.hasNativeCursor()
        && before && isSessionTurnRunning(before)) {
        outputFrameGate.requestCursorRestore();
      }
      if (session?.status !== "running") interruptTracker.cancel();
      if (session?.status !== "waiting" || session.statusRevision !== before?.statusRevision) userResponseTracker.cancel();
    });
    let processingClipboardPaste = false;
    const writeInteractiveInput = (data: string) =>
      ptyInput(sessionId, data, term.textarea === document.activeElement && document.hasFocus());

    // 快速重复的退格和方向键可以合并写入，必须保留每次输入的字节和顺序。
    const handleTerminalData = (data: string) => {
      // xterm may emit focus-reporting sequences when tabs switch and we move focus
      // between mounted terminals. Those should not be forwarded into the PTY.
      if (
        (data === "\x1b[I" || data === "\x1b[O") &&
        Date.now() < suppressedFocusSequenceUntilRef.current
      ) {
        return;
      }

      outputFrameGate.markUserInput();

      const acknowledgeInput = interruptTracker.prepareInput(data);
      const acknowledgeUserResponse = userResponseTracker.prepareInput(data);
      const editingSession = getSession();
      const editingInput = isTerminalEditingInput(data);
      // 只修复曾使用原生光标的 CLI；始终自行绘制插入点的 TUI 保留其光标策略。
      const restoreEditingCursor = canRestoreTerminalInputCursor(editingSession)
        && outputFrameGate.hasNativeCursor()
        && (/^[^\x00-\x1f\x7f]+$/u.test(data) || /^[\x08\x7f]$/.test(data)
          || /^\x1b\[(?:[CDFH]|3~)$/.test(data));
      const pasted = processingClipboardPaste;
      const finishInput = (written: boolean) => {
        if (written) activityTracker.written(data, pasted);
        acknowledgeInput(written);
        acknowledgeUserResponse(written);
        if (written && !isTerminalDisposed && restoreEditingCursor && canRestoreTerminalInputCursor(getSession())) {
          outputFrameGate.requestCursorRestore();
        }
      };
      const sendInput = async () => {
        try {
          await (!pasted && (data === "\r" || data === "\n")
            ? writeInteractiveInput(data)
            : ptyInput(sessionId, data));
        }
        catch (error) { finishInput(false); throw error; }
        finishInput(true);
      };
      if (data === "\r" || data === "\n") outputFrameGate.cancelCursorRestore();

      const submissionCapture = consumeTerminalSubmissionInput(
        pendingSubmissionInputRef.current,
        data,
        pendingSubmissionEscapeSequenceRef.current,
      );
      pendingSubmissionInputRef.current = submissionCapture.nextValue;
      pendingSubmissionEscapeSequenceRef.current = submissionCapture.pendingSequence;

      if (data === "\r" || data === "\n") {
        captureInputForAutoTitleRef.current?.(data);
        const waitingSession = useAppStore.getState().sessions.find(
          (item) => item.id === sessionId,
        );
        const responseBaseline = getAgentSubmitResponseBaseline(waitingSession);
        if (responseBaseline !== null) {
          const sendResponse = async () => {
            await sendInput();
            await confirmUserResponse(responseBaseline);
          };
          void enqueueInput(sendResponse).catch(reportRuntimeInputError);
          return;
        }
        if (!hasTerminalPromptText(submissionCapture.submittedText)) {
          void enqueueInput(sendInput).catch(reportRuntimeInputError);
          return;
        }

        void enqueueInput(async () => {
          try {
            await sendInput();
            if (!isTerminalDisposed) updateSession(sessionId, { hasPromptHistory: true });
          } catch (error) {
            // The backend only rejects when the PTY input itself could not be delivered.
            reportRuntimeInputError(error);
            if (!isTerminalDisposed) updateSession(sessionId, { status: "error" });
          }
        });
        return;
      }
      captureInputForAutoTitleRef.current?.(data);
      if (processingClipboardPaste) {
        void enqueueInput(sendInput).catch(reportPasteError);
      } else if (editingInput) {
        void enqueueInput.write(data, writeInteractiveInput, finishInput, reportRuntimeInputError);
      } else {
        void enqueueInput(sendInput).catch(reportRuntimeInputError);
      }
    };
    terminalInputRef.current = handleTerminalData;
    const pasteGate = createTerminalPasteGate({
      input: handleTerminalData,
      paste: (text) => {
        const latest = getSession();
        if (!latest?.active || latest.status === "starting") {
          throw new Error("terminal.clipboardSessionChanged");
        }
        // 粘贴写入也进入 PTY 队列，后续回车须等待后端确认写入。
        processingClipboardPaste = true;
        try { term.paste(text); }
        finally { processingClipboardPaste = false; }
      },
      error: reportPasteError,
    });
    pasteGateRef.current = pasteGate;
    let imeComposition: ReturnType<typeof installTerminalImeComposition> | null = null;
    const inputDisposable = term.onData((data) => {
      imeComposition?.notifyXtermData(data);
      if (!restoringTerminalOutput) pasteGate.input(data);
    });
    const handleNativePaste = (event: ClipboardEvent) => {
      if (!event.clipboardData) return;
      event.preventDefault();
      event.stopImmediatePropagation();
      try {
        void pasteIntoTerminal(term, readTerminalPasteEvent(event.clipboardData)).catch(reportPasteError);
      } catch (error) {
        reportPasteError(error);
      }
    };
    container.addEventListener("paste", handleNativePaste, true);

    // Smart Ctrl+C / Ctrl+V / Ctrl+L handling
    term.attachCustomKeyEventHandler((event) => {
      if (runnerOptionsRef.current && handleRunnerLogShortcut(event, term, {
        copy: () => {
          if (term.hasSelection()) void navigator.clipboard.writeText(term.getSelection()).catch(() => {});
        },
        paste: () => { void pasteIntoTerminal(term).catch(reportPasteError); },
        clear: clearRunnerOutput,
        find: () => useBottomRunnerStore.getState().setLogSearchOpen(sessionId, true),
        autoScroll: (enabled) => runnerScrollController?.setFollowing(enabled),
      })) return false;
      const isPlainCtrlCombo = event.ctrlKey && !event.shiftKey && !event.altKey;
      const lowerKey = event.key.toLowerCase();

      // Ctrl+C: copy selection if text is selected, otherwise send SIGINT
      if (isPlainCtrlCombo && lowerKey === "c") {
        if (event.type !== "keydown") {
          return false;
        }
        event.preventDefault();
        event.stopPropagation();
        if (term.hasSelection()) {
          navigator.clipboard.writeText(term.getSelection()).catch(() => {});
          return false; // don't send to PTY
        }
        return true; // send SIGINT to PTY
      }

      // Ctrl+V: paste from clipboard
      if (isPlainCtrlCombo && lowerKey === "v") {
        if (event.type !== "keydown") {
          return false;
        }
        event.preventDefault();
        event.stopPropagation();
        const now = Date.now();
        if (now - lastPasteTriggerAtRef.current < 150) {
          return false;
        }
        lastPasteTriggerAtRef.current = now;
        void pasteIntoTerminal(term).catch(reportPasteError);
        return false; // don't send raw \x16 to PTY
      }

      // Ctrl+L: clear current input line (rebinds the browser-default address-bar shortcut)
      if (matchesShortcut(event, getAppShortcut(useShortcutStore.getState().overrides, "clearInput"))) {
        if (event.type !== "keydown") {
          return false;
        }
        event.preventDefault();
        event.stopPropagation();
        handleTerminalData("\x15");
        return false; // don't send raw \x0c to PTY
      }

      return true; // let xterm handle all other keys
    });

    const handleMouseShortcut = (event: MouseEvent) => {
      if (useShortcutStore.getState().recordingAction ||
          !matchesShortcut(event, getAppShortcut(useShortcutStore.getState().overrides, "clearInput"))) return;
      event.preventDefault();
      event.stopPropagation();
      handleTerminalData("\x15");
    };
    container.addEventListener("mousedown", handleMouseShortcut, true);

    const fitGrid = () => {
      if (!runnerOptionsRef.current) { fitAddon.fit(); return; }
      const size = fitAddon.proposeDimensions();
      if (!size) return;
      // xterm 没有 wordWrap 选项；宽网格提供横向滚动，避免 DEC 关闭换行后覆盖末列。
      // 使用一次 resize，避免窄/宽网格反复重排日志。
      term.resize(runnerOptionsRef.current.wordWrap ? size.cols : Math.max(1024, size.cols), size.rows);
    };
    let syncedWidth = 0;
    let syncedHeight = 0;
    let needsSizeSync = true;
    const measureGrid = () => {
      if (isTerminalDisposed || restoringTerminalOutput || document.hidden || !intersectsViewport
        || container.clientWidth === 0 || container.clientHeight === 0) return null;
      fitGrid();
      syncedWidth = container.clientWidth;
      syncedHeight = container.clientHeight;
      needsSizeSync = false;
      return { rows: term.rows, cols: term.cols };
    };
    const findLayoutSession = (state = useAppStore.getState()) =>
      state.sessions.find((session) => session.id === sessionId)
      ?? (runnerOptionsRef.current
        ? Object.values(state.projectSessions).flat().find((session) => session.id === sessionId)
        : undefined);
    const sizeReconciler = createTerminalSizeReconciler({
      isReady: () => {
        const session = findLayoutSession();
        return Boolean(session?.active && session.status !== "starting");
      },
      measure: measureGrid,
      getSize: () => ptyGetSize(sessionId),
      resize: (size, instanceId) => ptyResize(sessionId, size.rows, size.cols, instanceId),
      onError: (error) => console.warn(`[terminal:${sessionId}] size reconciliation failed`, error),
    });
    const syncSize = () => {
      if (measureGrid()) sizeReconciler.request();
    };

    // Full refresh: resize + force canvas redraw (for display:none → block transitions)
    const fullRefresh = () => {
      if (!measureGrid()) return;
      sizeReconciler.request();
      // Force xterm.js to redraw the canvas after container becomes visible
      term.refresh(0, term.rows - 1);
    };

    const layoutScheduler = createTerminalLayoutScheduler(fullRefresh);
    const scheduleSync = layoutScheduler.schedule;

    const unsubscribeLayoutSession = useAppStore.subscribe((state, previous) => {
      const session = findLayoutSession(state);
      const before = findLayoutSession(previous);
      const ready = Boolean(session?.active && session.status !== "starting");
      const wasReady = Boolean(before?.active && before.status !== "starting");
      if (ready !== wasReady) {
        needsSizeSync = true;
        sizeReconciler.invalidate();
        if (ready) scheduleSync();
      }
    });
    const handleWindowFocus = () => {
      // 尺寸与可见性未变化且已收敛时跳过 Alt+Tab 切窗导致的整屏重绘与双次 PTY 尺寸探测。
      if (!needsSizeSync && container.clientWidth === syncedWidth && container.clientHeight === syncedHeight) {
        return;
      }
      scheduleSync();
    };
    window.addEventListener("focus", handleWindowFocus);

    const syncRenderingVisibility = () => {
      const visible = !document.hidden && intersectsViewport
        && container.clientWidth > 0 && container.clientHeight > 0;
      rendering.setVisible(visible);
      if (!visible) {
        needsSizeSync = true;
        sizeReconciler.invalidate();
      }
    };
    syncRenderingVisibility();
    document.addEventListener("visibilitychange", syncRenderingVisibility);

    // Initial fit after DOM is ready
    const fitTimeout = setTimeout(syncSize, 100);

    const observer = new ResizeObserver(() => {
      syncRenderingVisibility();
      scheduleSync();
    });
    observer.observe(containerRef.current);

    // Re-fit when container becomes visible (e.g. tab switch from display:none to display:block)
    const intersectionObserver = new IntersectionObserver(
      (entries) => {
        intersectsViewport = entries.some((entry) => entry.isIntersecting);
        syncRenderingVisibility();
        if (intersectsViewport) scheduleSync();
      },
      { threshold: 0 }
    );
    intersectionObserver.observe(containerRef.current);

    const handleLayoutSync = (event: Event) => {
      const detail = (event as CustomEvent<{ sessionId?: string }>).detail;
      if (detail?.sessionId != null && detail.sessionId !== sessionId) return;
      scheduleSync();
    };
    window.addEventListener(TERMINAL_LAYOUT_SYNC_EVENT, handleLayoutSync as EventListener);

    // During IME composition xterm owns the textarea.  Its final input is
    // delivered on the next task after compositionend, so defer PTY output
    // through that boundary to keep the cursor and committed text aligned.
    const textarea = term.textarea;
    const pasteVoiceText = (text: string, requireFocus: boolean) => {
      void pasteGate.pasteText(() => {
        const session = getSession();
        if (isTerminalDisposed || restoringTerminalOutput || term.options.disableStdin || textarea?.readOnly || textarea?.disabled ||
            !session?.active || session.status === "starting" ||
            (requireFocus && (!document.hasFocus() || document.activeElement !== textarea))) {
          throw new Error("terminal.clipboardSessionChanged");
        }
        return formatTerminalVoicePaste(text, term.modes.bracketedPasteMode && !term.options.ignoreBracketedPasteMode);
      }).catch(reportPasteError);
    };
    const onCompositionEnd = () => {
      imeOutputGate.compositionEnd();
    };
    const onCompositionVisibilityChange = () => {
      if (document.visibilityState === "hidden") onCompositionEnd();
    };
    if (textarea) {
      // 原生语音路由只调用实际持焦的 xterm 输入框，编辑器和搜索框保留系统输入。
      Object.assign(textarea, { krosnaPasteVoiceText: (text: string) => pasteVoiceText(text, true) });
      imeComposition = installTerminalImeComposition({
        host: terminalHost,
        textarea,
        onCompositionStart: () => imeOutputGate.compositionStart(),
        onCompositionEnd,
        onFallbackCommit: (text) => {
          if (!isTerminalDisposed && !restoringTerminalOutput && !term.options.disableStdin) {
            pasteGate.input(text);
          }
        },
        windowTarget: window,
        documentTarget: document,
      });
    } else {
      window.addEventListener("blur", onCompositionEnd);
      document.addEventListener("visibilitychange", onCompositionVisibilityChange);
    }

    // Listen for PTY output from Rust
    const outputPromise = listenPtyEvent(
      "pty-output",
      (event) => {
        if (!isTerminalDisposed && !restoringTerminalOutput && event.payload.session_id === sessionId) {
          return outputAcknowledgements.track(() => {
            if (runnerLogOutput) runnerLogOutput.write(event.payload.data);
            else outputFrameGate.write(event.payload.data);
          });
        }
      }
    );
    const voiceInputPromise = listen<{ sessionId: string; text: string }>(
      "voice-terminal-input",
      (event) => {
        if (isTerminalDisposed || event.payload.sessionId !== sessionId || !event.payload.text) {
          return;
        }
        pasteVoiceText(event.payload.text, false);
      },
    );
    // Listen for PTY exit
    const exitPromise = listenPtyEvent(
      "pty-exit",
      (event) => {
        if (!isTerminalDisposed && event.payload.session_id === sessionId) {
          runnerLogOutput?.flush();
          outputFrameGate.flush();
          terminalCommandWatcherRef.current.reset();
          useAppStore.getState().setTerminalCompletionIntegration(sessionId, {
            shell: isNativePowerShellTerminalRef.current ? "powershell" : "unsupported",
            status: "unavailable",
            reason: "terminal-closed",
            updatedAt: Date.now(),
          });
          useAppStore.getState().setTerminalExitCode(sessionId, event.payload.code);
          const exitMessage = event.payload.code === null
            ? t("terminal.processExited")
            : t("terminal.processExitedWithCode", { code: event.payload.code });
          imeOutputGate.write(`\r\n\x1b[33m[${exitMessage}]\x1b[0m\r\n`);
          onExitRef.current?.();
          runnerOptionsRef.current?.onCommandComplete(sessionId, event.payload.code);
          if (runnerOptionsRef.current) {
            // 真实退出且尾部文本全部解析之后，才能把此视图纳入归档预算。
            void drainRunnerOutput().then(() => {
              if (!isTerminalDisposed) markRunnerOutputExited(sessionId);
            }).catch((error: unknown) => {
              if (!isTerminalDisposed) console.warn("Failed to drain runner output:", error);
            });
          }
        }
      }
    );

    if (!runnerOptionsRef.current && currentSessionPathRef.current) {
      unregisterTerminalRecovery = registerTerminalRecovery(sessionId, currentSessionPathRef.current, {
        capture: async () => {
          await drainRunnerOutput();
          return captureTerminalRecoverySnapshot(term);
        },
      });
    }
    void Promise.all([outputPromise, exitPromise]).then(async () => {
      if (initialRunnerSnapshot) {
        await restoreRunnerOutputSnapshot(term, initialRunnerSnapshot, { signal: lifetime.signal });
        if (isTerminalDisposed) return;
        restoringTerminalOutput = false;
        markRunnerOutputRestored(sessionId);
        initialRunnerSnapshot = undefined;
        runnerSearch?.update(useBottomRunnerStore.getState().searchBySession[sessionId] ?? EMPTY_RUNNER_LOG_SEARCH);
      }
      if (restoringShellHistory) {
        try {
          const snapshot = await loadTerminalRecovery(currentSessionPathRef.current, sessionId);
          if (isTerminalDisposed || lifetime.signal.aborted) return;
          if (snapshot) await restoreShellTerminalHistory(term, snapshot, lifetime.signal);
        } catch (error) {
          if (isTerminalDisposed || lifetime.signal.aborted) return;
          // 坏画面不阻止重新打开 Shell；旧命令不会被重新提交。
          console.warn("Could not restore shell history:", error);
        }
        if (isTerminalDisposed || lifetime.signal.aborted) return;
        restoringTerminalOutput = false;
        // 标记由 useResumeSession 在新进程成功启动后清除；失败重试仍需等待历史回放。
      }
      if (!isTerminalDisposed) {
        if (runnerOptionsRef.current) {
          unregisterRunnerOutput = registerRunnerOutputTerminal(sessionId, {
            capture: async () => {
              await drainRunnerOutput();
              return captureRunnerOutputSnapshot(term);
            },
            estimateBytes: () => term.cols * (term.buffer.normal.length + term.buffer.alternate.length) * 12,
          });
        }
        syncSize();
        if (!runnerOptionsRef.current) markTerminalRecoveryReady(sessionId);
        runnerOptionsRef.current?.onReady(sessionId);
      }
    }).catch((error: unknown) => {
      if (isTerminalDisposed) return;
      if (initialRunnerSnapshot) failRunnerOutputRestore(sessionId, error);
      else console.warn("Failed to initialize runner terminal listeners:", error);
    });

    const currentWindow = getCurrentWindow();
    const dropPromise = currentWindow.onDragDropEvent((event) => {
      if (event.payload.type === "leave") {
        setIsExternalFileDragOver(false);
        return;
      }

      if (event.payload.type === "enter" || event.payload.type === "over") {
        setIsExternalFileDragOver(isDropPositionInsideTerminalRef.current?.(event.payload.position) ?? false);
        return;
      }

      if (event.payload.type === "drop") {
        const insideTerminal = isDropPositionInsideTerminalRef.current?.(event.payload.position) ?? false;
        setIsExternalFileDragOver(false);
        if (!insideTerminal) {
          return;
        }

        const projectPath = currentSessionPathRef.current;
        const workingDirectory = currentTerminalDirectoryRef.current;
        void Promise.all(event.payload.paths.map(async (path): Promise<AgentFileDropEntry> => {
          const resolution = await resolveTerminalLink(projectPath, workingDirectory, path);
          const target = resolution.targets[0];
          if (!target) throw new Error(t("terminal.dropFilesFailed"));
          return { path, kind: target.kind };
        })).then(async (entries) => {
          if (isTerminalDisposed || currentSessionPathRef.current !== projectPath || entries.length === 0) return;
          await insertFileReferencesRef.current?.({ projectPath, entries });
        }).catch((error) => {
          const errorMessage =
            error instanceof Error ? error.message : t("terminal.dropFilesFailed");
          message.error(errorMessage);
        });
      }
    });

    return () => {
      disposeLinkMouseSuppression();
      container.removeEventListener("mousedown", handleMouseShortcut, true);
      isTerminalDisposed = true;
      unregisterTerminalRecovery();
      lifetime.abort();
      unregisterRunnerOutput();
      window.removeEventListener("terminal:clear", handleRunnerClear);
      container.removeEventListener("wheel", onRunnerWheel);
      container.removeEventListener("pointerup", onRunnerPointerUp);
      unsubscribeRunner();
      runnerSearch?.dispose();
      runnerScrollController?.dispose();
      runnerScroll.dispose();
      detachScrollbar();
      if (fallbackAnimationFrame !== null) {
        window.cancelAnimationFrame(fallbackAnimationFrame);
        fallbackAnimationFrame = null;
      }
      layoutScheduler.dispose();
      sizeReconciler.dispose();
      revealRepaint.dispose();
      unsubscribeLayoutSession();
      window.removeEventListener("focus", handleWindowFocus);
      clearTimeout(fitTimeout);
      observer.disconnect();
      intersectionObserver.disconnect();
      document.removeEventListener("visibilitychange", syncRenderingVisibility);
      window.removeEventListener(TERMINAL_LAYOUT_SYNC_EVENT, handleLayoutSync as EventListener);
      // 清理 composition 事件监听器
      imeComposition?.dispose();
      imeComposition = null;
      if (textarea) {
        Reflect.deleteProperty(textarea, "krosnaPasteVoiceText");
      } else {
        window.removeEventListener("blur", onCompositionEnd);
        document.removeEventListener("visibilitychange", onCompositionVisibilityChange);
      }
      imeOutputGate.dispose();
      unsubscribeSession();
      interruptTracker.dispose();
      userResponseTracker.dispose();
      activityTracker.dispose();
      if (activityTrackerRef.current === activityTracker) activityTrackerRef.current = null;
      if (terminalInputRef.current === handleTerminalData) terminalInputRef.current = null;
      titleDisposable.dispose();
      programStatusDisposable.dispose();
      parsedDisposable.dispose();
      outputFrameGate.dispose();
      runnerLogOutput?.dispose();
      outputMonitor.dispose();
      outputAcknowledgements.dispose();
      setDiagnostics(runtimeId, null);
      if (outputFrameGateRef.current === outputFrameGate) outputFrameGateRef.current = null;
      pasteGate.dispose();
      inputDisposable.dispose();
      container.removeEventListener("paste", handleNativePaste, true);
      if (pasteGateRef.current === pasteGate) pasteGateRef.current = null;
      filePathDisposable.dispose();
      voiceInputPromise.then((unlisten) => unlisten());
      cursorStyleDisposable?.dispose();
      commandLifecycleDisposable.dispose();
      disposeTextSelection();
      rendering.dispose();
      outputPromise.then((unlisten) => unlisten());
      exitPromise.then((unlisten) => unlisten());
      dropPromise.then((unlisten) => unlisten());
      if (enqueueInputRef.current === enqueueInput) {
        enqueueInputRef.current = null;
      }
      terminalRef.current = null;
      term.dispose();
    };
  }, [
    sessionId,
    runtimeId,
    fontSize,
    cursorBlink,
    terminalScrollback,
    terminalRenderer,
    forceStableCursor,
    openTerminalLink,
    activateTerminalFileLink,
    setPendingTerminalLink,
    t,
    openFileTab,
    resolveLinkAnchor,
    showExternalImagePreview,
    showLocalImagePreview,
    scheduleImagePreviewDismissal,
    pasteIntoTerminal,
    reportPasteError,
    reportInputError,
  ]);

  useEffect(() => {
    const term = terminalRef.current;
    if (!term) return;
    // 主题只更新配色；重建会丢失当前屏幕、滚动历史和输入状态。
    term.options.theme = termTheme.theme;
    term.options.minimumContrastRatio = termTheme.minimumContrastRatio;
    term.refresh(0, term.rows - 1);
  }, [termTheme]);

  useEffect(() => {
    if (!runnerOptions || !terminalRef.current) return;
    window.dispatchEvent(new CustomEvent(TERMINAL_LAYOUT_SYNC_EVENT, { detail: { sessionId } }));
    if (runnerOptions.autoScroll) terminalRef.current.scrollToBottom();
  }, [runnerOptions?.wordWrap, runnerOptions?.autoScroll]);

  useEffect(() => {
    if (!terminalRef.current) return;
    terminalRef.current.options.disableStdin =
      !currentSession?.active || currentSession?.status === "starting";
  }, [currentSession?.active, currentSession?.status]);

  useEffect(() => {
    const container = containerRef.current;
    const term = terminalRef.current;
    if (!container || !term) return;

    const shouldFocus = isFocusedWorkspaceSession && currentSession?.active && currentSession?.status !== "starting";
    const focusTerminal = () => {
      if (container.getClientRects().length === 0) return;
      const textarea = container.querySelector("textarea");
      const isTerminalFocused = textarea instanceof HTMLTextAreaElement && document.activeElement === textarea;
      if (isTerminalFocused) return;
      suppressedFocusSequenceUntilRef.current = Date.now() + 300;
      term.focus();
    };

    if (shouldFocus) {
      const animationFrames: number[] = [];
      const timers = TERMINAL_FOCUS_RETRY_DELAYS_MS.map((delay) =>
        window.setTimeout(() => {
          focusTerminal();
          animationFrames.push(window.requestAnimationFrame(focusTerminal));
        }, delay)
      );
      return () => {
        timers.forEach((timer) => window.clearTimeout(timer));
        animationFrames.forEach((frame) => window.cancelAnimationFrame(frame));
      };
    }

    const textarea = container.querySelector("textarea");
    if (!allowIndependentFocus && textarea instanceof HTMLTextAreaElement && document.activeElement === textarea) {
      suppressedFocusSequenceUntilRef.current = Date.now() + 300;
      textarea.blur();
    }
  }, [currentSession?.active, currentSession?.status, sessionId, isFocusedWorkspaceSession, allowIndependentFocus]);

  return (
    <>
      <div className="flex h-full min-h-0 w-full flex-col">
      <Dropdown
        open={contextMenuOpen}
        menu={{
          items: contextMenuItems,
          onClick: ({ key }) => handleContextMenuClick(key),
        }}
        trigger={["contextMenu"]}
        onOpenChange={handleContextMenuOpenChange}
      >
        <div
          ref={containerRef}
          className="app-terminal-surface min-h-0 w-full flex-1 p-1"
          style={{
            background: termTheme.cssBackground,
            outline: isExternalFileDragOver || isAgentFileDragOver ? "2px dashed var(--cs-accent)" : "none",
            outlineOffset: isExternalFileDragOver || isAgentFileDragOver ? "-4px" : "0",
            position: "relative",
          }}
          onPointerUpCapture={handleTerminalPointerUpCapture}
          onDragEnter={handleAgentFileDragEnter}
          onDragOver={handleAgentFileDragOver}
          onDragLeave={handleAgentFileDragLeave}
          onDrop={handleAgentFileDrop}
        >
          <div ref={terminalHostRef} className="h-full min-h-0 w-full" />
          {imagePreview ? (
            <div
              className="xterm-hover app-overlay-surface pointer-events-none absolute z-20 overflow-hidden p-1"
              style={{
                left: imagePreview.x,
                top: imagePreview.y,
                maxWidth: 320,
                maxHeight: 240,
              }}
            >
              <img
                src={imagePreview.src}
                alt={imagePreview.alt}
                className="block max-h-[230px] max-w-[310px] object-contain"
                onError={hideImagePreview}
              />
            </div>
          ) : null}
        </div>
      </Dropdown>
      {!runnerOptions && exitCode !== undefined && !currentSession?.active && (
        <div className="app-terminal-exit flex shrink-0 flex-wrap items-center gap-2 border-t border-[var(--cs-border)] bg-[var(--cs-bg-header)] pl-3 pr-16 py-2 text-xs text-[var(--cs-text-secondary)]">
          <span role="status" className="min-w-0 flex-1">
            {exitCode === null ? t("terminal.processExited") : t("terminal.processExitedWithCode", { code: exitCode })}
          </span>
          <Button size="small" icon={<ReloadOutlined />} loading={currentSession?.status === "starting"}
            onClick={() => void resumeSession(sessionId)}>
            {t("terminal.restartProcess")}
          </Button>
          {onClose && (
            <Button size="small" icon={<CloseOutlined />} disabled={currentSession?.status === "starting"}
              onClick={() => {
                onCloseRef.current?.();
                useAppStore.getState().clearTerminalExitCode(sessionId);
              }}>
              {t("common.close")}
            </Button>
          )}
        </div>
      )}
      </div>
      <SideQuestionComposer
        open={Boolean(sideQuestionDraft)}
        agent={sideQuestionDraft?.agent ?? null}
        context={sideQuestionDraft
          ? { kind: "terminal", selection: sideQuestionDraft.context }
          : null}
        question={sideQuestionText}
        onQuestionChange={setSideQuestionText}
        onCancel={closeSideQuestionComposer}
        onSubmit={handleSideQuestionSubmit}
      />
      <TerminalLinkDialog
        open={Boolean(pendingTerminalLink)}
        kind={pendingTerminalLink?.kind ?? "file"}
        value={pendingTerminalLink?.kind === "file" ? pendingTerminalLink.path.filePath : pendingTerminalLink?.href ?? ""}
        line={pendingTerminalLink?.kind === "file" ? pendingTerminalLink.path.line : undefined}
        column={pendingTerminalLink?.kind === "file" ? pendingTerminalLink.path.column : undefined}
        anchor={pendingTerminalLink?.anchor}
        resolution={pendingTerminalLink?.kind === "file" ? pendingTerminalLink.resolution : undefined}
        selectedPath={pendingTerminalLink?.kind === "file" ? pendingTerminalLink.selectedPath : undefined}
        opening={openingTerminalLink}
        onSelectPath={(path) => setPendingTerminalLink((link) => link?.kind === "file" ? { ...link, selectedPath: path } : link)}
        onConfirm={(mode) => void handleConfirmTerminalLinkOpen(mode)}
        onCopy={() => void handleCopyTerminalLink()}
        onCancel={handleCancelTerminalLink}
      />
    </>
  );
}

export default Terminal;

function hasAgentFileDragPayload(dataTransfer: DataTransfer): boolean {
  return Array.from(dataTransfer.types).includes(AGENT_FILE_DRAG_MIME);
}

function readAgentFileDragPayload(dataTransfer: DataTransfer): AgentFileDropPayload | null {
  const raw = dataTransfer.getData(AGENT_FILE_DRAG_MIME);
  if (!raw) return null;

  try {
    const parsed = JSON.parse(raw) as Partial<AgentFileDropPayload>;
    if (parsed.type !== "krosna-agent-files" || typeof parsed.projectPath !== "string" || !Array.isArray(parsed.entries)) {
      return null;
    }

    const entries = parsed.entries
      .filter((entry): entry is AgentFileDropEntry =>
        !!entry &&
        typeof entry.path === "string" &&
        (entry.kind === "file" || entry.kind === "directory")
      )
      .map((entry) => ({
        path: sanitizePromptPath(entry.path),
        kind: entry.kind,
        name: typeof entry.name === "string" ? entry.name : undefined,
      }))
      .filter((entry) => entry.path.length > 0);

    return {
      type: "krosna-agent-files",
      projectPath: sanitizePromptPath(parsed.projectPath),
      entries,
    };
  } catch {
    return null;
  }
}

function confirmAntigravityDirectoryDrop(
  t: (key: string, options?: Record<string, unknown>) => string
): Promise<boolean> {
  return new Promise((resolve) => {
    Modal.confirm({
      centered: true,
      transitionName: "",
      maskTransitionName: "",
      title: t("terminal.antigravityDirectoryDropTitle"),
      content: t("terminal.antigravityDirectoryDropContent"),
      okText: t("common.confirm"),
      cancelText: t("common.cancel"),
      onOk: () => resolve(true),
      onCancel: () => resolve(false),
    });
  });
}
