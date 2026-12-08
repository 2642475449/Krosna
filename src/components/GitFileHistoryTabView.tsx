import {
  Alert,
  Button,
  Dropdown,
  Empty,
  Image,
  Input,
  Spin,
  Tooltip,
  message,
  type InputRef,
  type MenuProps,
} from "antd";
import {
  BranchesOutlined,
  CheckOutlined,
  CloseOutlined,
  CopyOutlined,
  DiffOutlined,
  DownOutlined,
  EllipsisOutlined,
  ExportOutlined,
  FileTextOutlined,
  ReloadOutlined,
  SearchOutlined,
  SwapOutlined,
  UnorderedListOutlined,
} from "@ant-design/icons";
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type CSSProperties,
  type KeyboardEvent,
  type MouseEvent,
  type PointerEvent,
} from "react";
import { useTranslation } from "react-i18next";
import { MonacoDiffEditor } from "@/components/editors/MonacoDiffEditor";
import { GitGraphCommitMarkdown } from "@/components/layout/sidebar/GitGraphCommitMarkdown";
import {
  gitCompareFileCommits,
  gitFileHistory,
  gitGraphCommitDetail,
  gitGraphFileDiff,
  gitListBranches,
} from "@/lib/api";
import { getFileIconByName } from "@/lib/fileIcon";
import { shouldRenderGitDiffSideBySide } from "@/lib/gitDiffLayout";
import {
  DEFAULT_FILE_HISTORY_COMMIT_WIDTH,
  FILE_HISTORY_RESIZER_STEP,
  MIN_FILE_HISTORY_COMMIT_WIDTH,
  MIN_FILE_HISTORY_HEADER_HEIGHT,
  clampFileHistoryCommitWidth,
  clampFileHistoryHeaderHeight,
  extractFileHistoryAuthors,
  filterFileHistoryCommits,
  formatCompactCommitDate,
  normalizeRepoRelativePath,
  orderCommitsForComparison,
  resolveFileHistoryCommitPaneWidth,
  resolveFileHistoryHeaderHeight,
  type FileHistoryDateFilter,
} from "@/lib/gitFileHistory";
import * as monaco from "@/lib/monacoRuntime";
import {
  disableMonacoCommandPalette,
  getMonacoLanguage,
  getMonacoThemeName,
  getMonacoTypography,
  observeMonacoTheme,
  registerRichCodeTokens,
} from "@/lib/monaco";
import { useAppStore } from "@/store";
import { useGitFileHistoryStore } from "@/store/slices/gitFileHistory";
import type {
  GitBranchListItem,
  GitDiffContentResult,
  GitFileHistoryCommit,
  GitGraphChangedFile,
  GitGraphCommitDetail,
} from "@/types";
import "./GitFileHistoryTabView.css";

interface GitFileHistoryTabViewProps {
  tabId: string;
  projectPath: string;
  filePath: string;
  isActive?: boolean;
}

const HISTORY_PAGE_SIZE = 100;

const STATUS_LETTER_MAP: Record<string, string> = {
  added: "A",
  modified: "M",
  deleted: "D",
  renamed: "R",
  copied: "C",
  typechange: "T",
};

function formatFullTimestamp(timestampMs: number): string {
  const date = new Date(timestampMs);
  const pad = (value: number) => String(value).padStart(2, "0");
  return `${date.getFullYear()}-${pad(date.getMonth() + 1)}-${pad(date.getDate())} ${pad(date.getHours())}:${pad(date.getMinutes())}`;
}

export default function GitFileHistoryTabView({
  projectPath,
  filePath,
  isActive = true,
}: GitFileHistoryTabViewProps) {
  const { t } = useTranslation();
  const openGitDiffTab = useAppStore((s) => s.openGitDiffTab);
  const openGitFileVersionTab = useAppStore((s) => s.openGitFileVersionTab);
  const themeCategory = useAppStore((s) => s.themeCategory);
  const lightTheme = useAppStore((s) => s.lightTheme);
  const darkTheme = useAppStore((s) => s.darkTheme);
  const systemPrefersDark = useAppStore((s) => s.systemPrefersDark);
  const editorFontSize = useAppStore((s) => s.editorFontSize);

  const commitPaneWidth = useGitFileHistoryStore((s) => s.commitPaneWidth);
  const setCommitPaneWidth = useGitFileHistoryStore((s) => s.setCommitPaneWidth);
  const followRenames = useGitFileHistoryStore((s) => s.followRenames);
  const setFollowRenames = useGitFileHistoryStore((s) => s.setFollowRenames);
  const registerFileVersionMeta = useGitFileHistoryStore((s) => s.registerFileVersionMeta);

  const relativePath = useMemo(
    () => normalizeRepoRelativePath(projectPath, filePath),
    [projectPath, filePath],
  );

  const rootRef = useRef<HTMLDivElement>(null);
  const inspectorRef = useRef<HTMLElement>(null);
  const commitHeaderRef = useRef<HTMLDivElement>(null);
  const diffContainerRef = useRef<HTMLDivElement>(null);
  const searchInputRef = useRef<InputRef>(null);

  const [containerWidth, setContainerWidth] = useState(1200);
  const [inspectorHeight, setInspectorHeight] = useState(640);
  const [diffContainerWidth, setDiffContainerWidth] = useState(640);
  const [commitHeaderHeight, setCommitHeaderHeight] = useState<number | null>(null);
  const isDark = useMemo(() => {
    if (themeCategory === "system") return systemPrefersDark;
    return themeCategory === "dark";
  }, [themeCategory, lightTheme, darkTheme, systemPrefersDark]);
  const monacoTheme = useMemo(() => getMonacoThemeName(isDark), [isDark]);

  // 筛选与分支状态
  const [branches, setBranches] = useState<GitBranchListItem[]>([]);
  const [selectedBranch, setSelectedBranch] = useState<string | null>(null);
  const [query, setQuery] = useState("");
  const [selectedAuthor, setSelectedAuthor] = useState<string | null>(null);
  const [dateRange, setDateRange] = useState<FileHistoryDateFilter>("all");

  // 提交列表状态
  const [commits, setCommits] = useState<GitFileHistoryCommit[]>([]);
  const [loadingCommits, setLoadingCommits] = useState(false);
  const [loadingMore, setLoadingMore] = useState(false);
  const [hasMore, setHasMore] = useState(false);
  const [historyError, setHistoryError] = useState<string | null>(null);

  // 选中与对比状态
  const [selectedOid, setSelectedOid] = useState<string | null>(null);
  const [compareOid, setCompareOid] = useState<string | null>(null);
  const [inspectorView, setInspectorView] = useState<"diff" | "files">("diff");

  // 右侧详情与内联 Diff 状态
  const [commitDetail, setCommitDetail] = useState<GitGraphCommitDetail | null>(null);
  const [loadingDetail, setLoadingDetail] = useState(false);
  const [detailError, setDetailError] = useState<string | null>(null);
  const [diffContent, setDiffContent] = useState<GitDiffContentResult | null>(null);
  const [loadingDiff, setLoadingDiff] = useState(false);
  const [diffError, setDiffError] = useState<string | null>(null);

  const historyRequestSeqRef = useRef(0);
  const diffRequestSeqRef = useRef(0);
  const detailRequestSeqRef = useRef(0);

  useEffect(() => {
    registerRichCodeTokens();
    const observer = observeMonacoTheme(isDark);
    return () => observer.dispose();
  }, [isDark]);

  useEffect(() => {
    const element = rootRef.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const nextWidth = entries[0]?.contentRect.width;
      if (typeof nextWidth === "number" && nextWidth > 0) {
        setContainerWidth(nextWidth);
      }
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = inspectorRef.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const nextHeight = entries[0]?.contentRect.height;
      if (typeof nextHeight === "number" && nextHeight > 0) {
        setInspectorHeight(nextHeight);
      }
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  useEffect(() => {
    const element = diffContainerRef.current;
    if (!element || typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver((entries) => {
      const nextWidth = entries[0]?.contentRect.width;
      if (typeof nextWidth === "number" && nextWidth > 0) {
        setDiffContainerWidth(nextWidth);
      }
    });
    observer.observe(element);
    return () => observer.disconnect();
  }, []);

  const loadBranches = useCallback(async () => {
    try {
      const list = await gitListBranches(projectPath);
      setBranches(list);
    } catch {
      setBranches([]);
    }
  }, [projectPath]);

  const loadHistory = useCallback(
    async (cursor?: string | null) => {
      const isAppend = Boolean(cursor);
      const seq = ++historyRequestSeqRef.current;
      if (isAppend) {
        setLoadingMore(true);
      } else {
        setLoadingCommits(true);
        setHistoryError(null);
      }
      try {
        const page = await gitFileHistory(projectPath, relativePath, {
          branch: selectedBranch,
          follow: followRenames,
          limit: HISTORY_PAGE_SIZE,
          cursor: cursor ?? null,
        });
        if (seq !== historyRequestSeqRef.current) return;
        setHasMore(page.length >= HISTORY_PAGE_SIZE);
        setCommits((prev) => (isAppend ? [...prev, ...page] : page));
        if (!isAppend) {
          setCompareOid(null);
          setSelectedOid((current) => {
            if (current && page.some((item) => item.oid === current)) {
              return current;
            }
            return page[0]?.oid ?? null;
          });
        }
      } catch (error) {
        if (seq !== historyRequestSeqRef.current) return;
        setHistoryError(error instanceof Error ? error.message : String(error));
      } finally {
        if (seq === historyRequestSeqRef.current) {
          setLoadingCommits(false);
          setLoadingMore(false);
        }
      }
    },
    [projectPath, relativePath, selectedBranch, followRenames],
  );

  useEffect(() => {
    void loadBranches();
  }, [loadBranches]);

  useEffect(() => {
    void loadHistory(null);
  }, [loadHistory]);

  const filteredCommits = useMemo(
    () =>
      filterFileHistoryCommits(commits, {
        query,
        author: selectedAuthor,
        dateRange,
      }),
    [commits, query, selectedAuthor, dateRange],
  );

  // 筛选结果变化时保持选中项有效
  useEffect(() => {
    if (filteredCommits.length === 0) {
      setSelectedOid(null);
      setCompareOid(null);
      return;
    }
    if (!selectedOid || !filteredCommits.some((item) => item.oid === selectedOid)) {
      setSelectedOid(filteredCommits[0].oid);
      setCompareOid(null);
    } else if (compareOid && !filteredCommits.some((item) => item.oid === compareOid)) {
      setCompareOid(null);
    }
  }, [filteredCommits, selectedOid, compareOid]);

  const selectedCommit = useMemo(
    () => filteredCommits.find((item) => item.oid === selectedOid) ?? null,
    [filteredCommits, selectedOid],
  );

  const compareCommit = useMemo(
    () => (compareOid ? filteredCommits.find((item) => item.oid === compareOid) ?? null : null),
    [filteredCommits, compareOid],
  );

  const comparePair = useMemo(() => {
    if (!selectedCommit || !compareCommit || selectedCommit.oid === compareCommit.oid) {
      return null;
    }
    return orderCommitsForComparison(selectedCommit, compareCommit, filteredCommits);
  }, [selectedCommit, compareCommit, filteredCommits]);

  // 加载单条提交详情（完整提交正文 + 同提交改动文件）
  const loadCommitDetail = useCallback(
    async (oid: string) => {
      const seq = ++detailRequestSeqRef.current;
      setLoadingDetail(true);
      setDetailError(null);
      try {
        const detail = await gitGraphCommitDetail(projectPath, oid);
        if (seq !== detailRequestSeqRef.current) return;
        setCommitDetail(detail);
      } catch (error) {
        if (seq !== detailRequestSeqRef.current) return;
        setCommitDetail(null);
        setDetailError(error instanceof Error ? error.message : String(error));
      } finally {
        if (seq === detailRequestSeqRef.current) {
          setLoadingDetail(false);
        }
      }
    },
    [projectPath],
  );

  useEffect(() => {
    if (!selectedCommit || comparePair) {
      setCommitDetail(null);
      setDetailError(null);
      return;
    }
    void loadCommitDetail(selectedCommit.oid);
  }, [selectedCommit, comparePair, loadCommitDetail]);

  // 加载右侧内联 Diff（单提交或双提交对比）
  const loadInlineDiff = useCallback(async () => {
    if (!selectedCommit) {
      setDiffContent(null);
      setDiffError(null);
      return;
    }
    const seq = ++diffRequestSeqRef.current;
    setLoadingDiff(true);
    setDiffError(null);
    try {
      const result = comparePair
        ? await gitCompareFileCommits(
            projectPath,
            comparePair.base.oid,
            comparePair.target.oid,
            comparePair.base.filePath,
            comparePair.target.filePath,
          )
        : await gitGraphFileDiff(
            projectPath,
            selectedCommit.oid,
            selectedCommit.filePath,
            selectedCommit.oldFilePath ?? null,
          );
      if (seq !== diffRequestSeqRef.current) return;
      setDiffContent(result);
    } catch (error) {
      if (seq !== diffRequestSeqRef.current) return;
      setDiffContent(null);
      setDiffError(error instanceof Error ? error.message : String(error));
    } finally {
      if (seq === diffRequestSeqRef.current) {
        setLoadingDiff(false);
      }
    }
  }, [projectPath, selectedCommit, comparePair]);

  useEffect(() => {
    void loadInlineDiff();
  }, [loadInlineDiff]);

  // 打开独立 Git Diff 标签页（支持单提交与双提交对比）
  const handleOpenStandaloneDiff = useCallback(async () => {
    if (!selectedCommit) return;
    try {
      const content =
        diffContent
        ?? (comparePair
          ? await gitCompareFileCommits(
              projectPath,
              comparePair.base.oid,
              comparePair.target.oid,
              comparePair.base.filePath,
              comparePair.target.filePath,
            )
          : await gitGraphFileDiff(
              projectPath,
              selectedCommit.oid,
              selectedCommit.filePath,
              selectedCommit.oldFilePath ?? null,
            ));
      const targetCommit = comparePair ? comparePair.target : selectedCommit;
      const revisionKey = comparePair
        ? `${comparePair.base.shortOid}..${comparePair.target.shortOid}`
        : selectedCommit.oid;
      const modifiedLabel = comparePair
        ? `${comparePair.base.shortOid}..${comparePair.target.shortOid}`
        : selectedCommit.shortOid;
      openGitDiffTab({
        path: targetCommit.filePath,
        oldPath: comparePair ? comparePair.base.filePath : selectedCommit.oldFilePath ?? null,
        name: targetCommit.filePath.split("/").pop() ?? targetCommit.filePath,
        staged: false,
        revision: revisionKey,
        changeKind: targetCommit.changeStatus,
        hunkActionsAvailable: false,
        originalContent: content.originalContent,
        modifiedContent: content.modifiedContent,
        originalLabel: content.originalLabel,
        modifiedLabel,
        isBinary: content.isBinary,
        contentKind: content.contentKind,
        originalImage: content.originalImage ?? null,
        modifiedImage: content.modifiedImage ?? null,
      });
    } catch (error) {
      message.error(
        error instanceof Error ? error.message : t("gitFileHistory.diffLoadFailed"),
      );
    }
  }, [selectedCommit, comparePair, diffContent, projectPath, openGitDiffTab, t]);

  // 只读打开当前提交版本的完整文件标签页
  const handleOpenReadOnlyVersion = useCallback(() => {
    if (!selectedCommit) return;
    const tabId = openGitFileVersionTab({
      oid: selectedCommit.oid,
      shortOid: selectedCommit.shortOid,
      filePath: selectedCommit.filePath,
    });
    if (tabId) {
      registerFileVersionMeta({
        tabId,
        projectPath,
        oid: selectedCommit.oid,
        shortOid: selectedCommit.shortOid,
        filePath: selectedCommit.filePath,
      });
    }
  }, [selectedCommit, openGitFileVersionTab, registerFileVersionMeta, projectPath]);

  // 打开同提交中任意其他文件的独立 Diff
  const handleOpenChangedFileDiff = useCallback(
    async (file: GitGraphChangedFile) => {
      if (!selectedCommit) return;
      try {
        const content = await gitGraphFileDiff(
          projectPath,
          selectedCommit.oid,
          file.path,
          file.oldPath ?? null,
        );
        openGitDiffTab({
          path: file.path,
          oldPath: file.oldPath ?? null,
          name: file.path.split("/").pop() ?? file.path,
          staged: false,
          revision: selectedCommit.oid,
          changeKind: file.status,
          hunkActionsAvailable: false,
          originalContent: content.originalContent,
          modifiedContent: content.modifiedContent,
          originalLabel: content.originalLabel,
          modifiedLabel: selectedCommit.shortOid,
          isBinary: content.isBinary,
          contentKind: content.contentKind,
          originalImage: content.originalImage ?? null,
          modifiedImage: content.modifiedImage ?? null,
        });
      } catch (error) {
        message.error(
          error instanceof Error ? error.message : t("gitFileHistory.diffLoadFailed"),
        );
      }
    },
    [selectedCommit, projectPath, openGitDiffTab, t],
  );

  const handleCopyHash = useCallback(
    async (commit: GitFileHistoryCommit) => {
      try {
        await navigator.clipboard.writeText(commit.oid);
        message.success(t("gitFileHistory.hashCopied", { hash: commit.shortOid }));
      } catch {
        message.error(t("common.copyFailed"));
      }
    },
    [t],
  );

  const handleCommitRowClick = useCallback(
    (commit: GitFileHistoryCommit, event: MouseEvent<HTMLButtonElement>) => {
      if ((event.ctrlKey || event.metaKey) && selectedOid && commit.oid !== selectedOid) {
        setCompareOid((current) => (current === commit.oid ? null : commit.oid));
        setInspectorView("diff");
        return;
      }
      setSelectedOid(commit.oid);
      setCompareOid(null);
    },
    [selectedOid],
  );

  const handleCommitListKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (filteredCommits.length === 0) return;
      const currentIndex = filteredCommits.findIndex((item) => item.oid === selectedOid);
      if (event.key === "ArrowDown") {
        event.preventDefault();
        const nextIndex = Math.min(filteredCommits.length - 1, currentIndex + 1);
        setSelectedOid(filteredCommits[nextIndex].oid);
        setCompareOid(null);
      } else if (event.key === "ArrowUp") {
        event.preventDefault();
        const nextIndex = Math.max(0, currentIndex - 1);
        setSelectedOid(filteredCommits[nextIndex].oid);
        setCompareOid(null);
      } else if (event.key === "Tab" && !event.shiftKey && !comparePair) {
        event.preventDefault();
        setInspectorView((prev) => (prev === "diff" ? "files" : "diff"));
      }
    },
    [filteredCommits, selectedOid, comparePair],
  );

  // 标签页激活时响应 Ctrl+F 聚焦筛选框
  useEffect(() => {
    if (!isActive) return;
    const onKeyDown = (event: globalThis.KeyboardEvent) => {
      if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "f") {
        event.preventDefault();
        searchInputRef.current?.focus();
      }
    };
    window.addEventListener("keydown", onKeyDown);
    return () => window.removeEventListener("keydown", onKeyDown);
  }, [isActive]);

  const localBranches = useMemo(
    () => branches.filter((branch) => !branch.isRemote),
    [branches],
  );
  const remoteBranches = useMemo(
    () => branches.filter((branch) => branch.isRemote),
    [branches],
  );
  const authors = useMemo(() => extractFileHistoryAuthors(commits), [commits]);

  const hasActiveFilters = Boolean(
    query.trim() || selectedAuthor || dateRange !== "all" || selectedBranch,
  );

  const resetFilters = useCallback(() => {
    setQuery("");
    setSelectedAuthor(null);
    setDateRange("all");
    setSelectedBranch(null);
  }, []);

  const branchMenuItems = useMemo<MenuProps["items"]>(() => {
    const items: NonNullable<MenuProps["items"]> = [
      {
        key: "__all__",
        label: t("gitFileHistory.allBranches"),
        icon: !selectedBranch ? <CheckOutlined /> : undefined,
      },
    ];
    if (localBranches.length > 0) {
      items.push({ type: "divider" });
      for (const branch of localBranches) {
        items.push({
          key: branch.name,
          label: branch.name,
          icon: selectedBranch === branch.name ? <CheckOutlined /> : <BranchesOutlined />,
        });
      }
    }
    if (remoteBranches.length > 0) {
      items.push({ type: "divider" });
      for (const branch of remoteBranches) {
        items.push({
          key: branch.name,
          label: branch.name,
          icon: selectedBranch === branch.name ? <CheckOutlined /> : <BranchesOutlined />,
        });
      }
    }
    return items;
  }, [localBranches, remoteBranches, selectedBranch, t]);

  const authorMenuItems = useMemo<MenuProps["items"]>(() => {
    const items: NonNullable<MenuProps["items"]> = [
      {
        key: "__all__",
        label: t("gitFileHistory.all"),
        icon: !selectedAuthor ? <CheckOutlined /> : undefined,
      },
    ];
    for (const author of authors) {
      items.push({
        key: author,
        label: author,
        icon: selectedAuthor === author ? <CheckOutlined /> : undefined,
      });
    }
    return items;
  }, [authors, selectedAuthor, t]);

  const dateMenuItems = useMemo<MenuProps["items"]>(
    () => [
      { key: "all", label: t("gitFileHistory.all"), icon: dateRange === "all" ? <CheckOutlined /> : undefined },
      { key: "7d", label: t("gitFileHistory.date7d"), icon: dateRange === "7d" ? <CheckOutlined /> : undefined },
      { key: "30d", label: t("gitFileHistory.date30d"), icon: dateRange === "30d" ? <CheckOutlined /> : undefined },
      { key: "90d", label: t("gitFileHistory.date90d"), icon: dateRange === "90d" ? <CheckOutlined /> : undefined },
      { key: "1y", label: t("gitFileHistory.date1y"), icon: dateRange === "1y" ? <CheckOutlined /> : undefined },
    ],
    [dateRange, t],
  );

  const moreMenuItems = useMemo<MenuProps["items"]>(
    () => [
      {
        key: "follow",
        label: t("gitFileHistory.followRenames"),
        icon: followRenames ? <CheckOutlined /> : undefined,
      },
      {
        key: "reset",
        label: t("gitFileHistory.resetFilters"),
        disabled: !hasActiveFilters,
      },
    ],
    [followRenames, hasActiveFilters, t],
  );

  const dateFilterLabel = useMemo(() => {
    switch (dateRange) {
      case "7d":
        return t("gitFileHistory.date7d");
      case "30d":
        return t("gitFileHistory.date30d");
      case "90d":
        return t("gitFileHistory.date90d");
      case "1y":
        return t("gitFileHistory.date1y");
      default:
        return t("gitFileHistory.all");
    }
  }, [dateRange, t]);

  const paneWidths = useMemo(
    () =>
      resolveFileHistoryCommitPaneWidth({
        containerWidth,
        commitPaneWidth,
      }),
    [containerWidth, commitPaneWidth],
  );

  const headerLayout = useMemo(
    () =>
      resolveFileHistoryHeaderHeight({
        containerHeight: inspectorHeight,
        headerHeight: commitHeaderHeight,
      }),
    [inspectorHeight, commitHeaderHeight],
  );

  // 左右分栏拖动状态（提交列表栏 | 右侧检视栏）
  const [draggingCommitResizer, setDraggingCommitResizer] = useState(false);
  const commitResizeDragRef = useRef<{
    startX: number;
    startWidth: number;
  } | null>(null);

  const handleCommitResizerPointerDown = useCallback(
    (event: PointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) return;
      event.preventDefault();
      commitResizeDragRef.current = {
        startX: event.clientX,
        startWidth: paneWidths.commitWidth,
      };
      setDraggingCommitResizer(true);
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    [paneWidths.commitWidth],
  );

  const handleCommitResizerPointerMove = useCallback(
    (event: PointerEvent<HTMLDivElement>) => {
      const drag = commitResizeDragRef.current;
      if (!drag) return;
      event.preventDefault();
      const deltaX = event.clientX - drag.startX;
      setCommitPaneWidth(
        clampFileHistoryCommitWidth(drag.startWidth + deltaX, paneWidths.maxCommitWidth),
      );
    },
    [paneWidths.maxCommitWidth, setCommitPaneWidth],
  );

  const finishCommitResizerDrag = useCallback((event: PointerEvent<HTMLDivElement>) => {
    if (!commitResizeDragRef.current) return;
    commitResizeDragRef.current = null;
    setDraggingCommitResizer(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  }, []);

  const handleCommitResizerLostCapture = useCallback(() => {
    commitResizeDragRef.current = null;
    setDraggingCommitResizer(false);
  }, []);

  const handleCommitResizerKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key === "Home") {
        event.preventDefault();
        setCommitPaneWidth(DEFAULT_FILE_HISTORY_COMMIT_WIDTH);
        return;
      }
      if (event.key !== "ArrowLeft" && event.key !== "ArrowRight") return;
      event.preventDefault();
      const delta = event.key === "ArrowRight" ? FILE_HISTORY_RESIZER_STEP : -FILE_HISTORY_RESIZER_STEP;
      setCommitPaneWidth(
        clampFileHistoryCommitWidth(paneWidths.commitWidth + delta, paneWidths.maxCommitWidth),
      );
    },
    [paneWidths.commitWidth, paneWidths.maxCommitWidth, setCommitPaneWidth],
  );

  // 右侧提交详情区上下拖动状态（提交详情 | 操作栏与差异区）
  const [draggingHeaderResizer, setDraggingHeaderResizer] = useState(false);
  const headerResizeDragRef = useRef<{
    startY: number;
    startHeight: number;
  } | null>(null);

  const handleHeaderResizerPointerDown = useCallback(
    (event: PointerEvent<HTMLDivElement>) => {
      if (event.button !== 0) return;
      event.preventDefault();
      const measuredHeight =
        commitHeaderRef.current?.getBoundingClientRect().height
        ?? headerLayout.height
        ?? headerLayout.autoMaxHeight;
      headerResizeDragRef.current = {
        startY: event.clientY,
        startHeight: Math.round(measuredHeight),
      };
      setDraggingHeaderResizer(true);
      event.currentTarget.setPointerCapture(event.pointerId);
    },
    [headerLayout.height, headerLayout.autoMaxHeight],
  );

  const handleHeaderResizerPointerMove = useCallback(
    (event: PointerEvent<HTMLDivElement>) => {
      const drag = headerResizeDragRef.current;
      if (!drag) return;
      event.preventDefault();
      const deltaY = event.clientY - drag.startY;
      setCommitHeaderHeight(
        clampFileHistoryHeaderHeight(drag.startHeight + deltaY, headerLayout.maxHeight),
      );
    },
    [headerLayout.maxHeight],
  );

  const finishHeaderResizerDrag = useCallback((event: PointerEvent<HTMLDivElement>) => {
    if (!headerResizeDragRef.current) return;
    headerResizeDragRef.current = null;
    setDraggingHeaderResizer(false);
    if (event.currentTarget.hasPointerCapture(event.pointerId)) {
      event.currentTarget.releasePointerCapture(event.pointerId);
    }
  }, []);

  const handleHeaderResizerLostCapture = useCallback(() => {
    headerResizeDragRef.current = null;
    setDraggingHeaderResizer(false);
  }, []);

  const handleHeaderResizerKeyDown = useCallback(
    (event: KeyboardEvent<HTMLDivElement>) => {
      if (event.key === "Home") {
        event.preventDefault();
        setCommitHeaderHeight(null);
        return;
      }
      if (event.key !== "ArrowUp" && event.key !== "ArrowDown") return;
      event.preventDefault();
      const delta = event.key === "ArrowDown" ? FILE_HISTORY_RESIZER_STEP : -FILE_HISTORY_RESIZER_STEP;
      const baseHeight =
        headerLayout.height
        ?? commitHeaderRef.current?.getBoundingClientRect().height
        ?? headerLayout.autoMaxHeight;
      setCommitHeaderHeight(
        clampFileHistoryHeaderHeight(baseHeight + delta, headerLayout.maxHeight),
      );
    },
    [headerLayout.height, headerLayout.autoMaxHeight, headerLayout.maxHeight],
  );

  const bodyPaneStyle = useMemo(
    () =>
      ({
        "--file-history-commit-width": `${paneWidths.commitWidth}px`,
      }) as CSSProperties,
    [paneWidths.commitWidth],
  );

  const inspectorStyle = useMemo(
    () =>
      ({
        "--file-history-header-auto-max": `${headerLayout.autoMaxHeight}px`,
        ...(headerLayout.height !== null
          ? { "--file-history-header-height": `${headerLayout.height}px` }
          : {}),
      }) as CSSProperties,
    [headerLayout.autoMaxHeight, headerLayout.height],
  );
  const monacoTypography = useMemo(
    () => getMonacoTypography(Math.max(13, editorFontSize)),
    [editorFontSize],
  );
  const diffLanguage = useMemo(
    () => getMonacoLanguage(diffContent?.filePath ?? relativePath),
    [diffContent?.filePath, relativePath],
  );
  const renderSideBySide = useMemo(
    () =>
      diffContainerWidth >= 700
      && shouldRenderGitDiffSideBySide(
        comparePair ? comparePair.target.changeStatus : selectedCommit?.changeStatus,
      ),
    [diffContainerWidth, comparePair, selectedCommit?.changeStatus],
  );

  return (
    <div ref={rootRef} className="app-file-history-root">
      {/* 顶栏筛选条 */}
      <div className="app-file-history-toolbar">
        <div className="app-file-history-toolbar-left">
          <Input
            ref={searchInputRef}
            size="small"
            allowClear
            className="app-file-history-search"
            prefix={<SearchOutlined className="text-[var(--cs-text-tertiary)]" />}
            placeholder={t("gitFileHistory.searchPlaceholder")}
            value={query}
            onChange={(event) => setQuery(event.target.value)}
          />

          <Dropdown
            trigger={["click"]}
            menu={{
              items: branchMenuItems,
              onClick: ({ key }) => setSelectedBranch(key === "__all__" ? null : key),
            }}
          >
            <button
              type="button"
              className="app-file-history-filter-trigger"
              data-active={selectedBranch ? "true" : "false"}
            >
              <span>{t("gitFileHistory.branchFilter")}</span>
              <span className="app-file-history-filter-value">
                {selectedBranch ?? t("gitFileHistory.all")}
              </span>
              <DownOutlined className="text-[10px]" />
            </button>
          </Dropdown>

          <Dropdown
            trigger={["click"]}
            menu={{
              items: authorMenuItems,
              onClick: ({ key }) => setSelectedAuthor(key === "__all__" ? null : key),
            }}
          >
            <button
              type="button"
              className="app-file-history-filter-trigger"
              data-active={selectedAuthor ? "true" : "false"}
            >
              <span>{t("gitFileHistory.authorFilter")}</span>
              <span className="app-file-history-filter-value">
                {selectedAuthor ?? t("gitFileHistory.all")}
              </span>
              <DownOutlined className="text-[10px]" />
            </button>
          </Dropdown>

          <Dropdown
            trigger={["click"]}
            menu={{
              items: dateMenuItems,
              onClick: ({ key }) => setDateRange(key as FileHistoryDateFilter),
            }}
          >
            <button
              type="button"
              className="app-file-history-filter-trigger"
              data-active={dateRange !== "all" ? "true" : "false"}
            >
              <span>{t("gitFileHistory.dateFilter")}</span>
              <span className="app-file-history-filter-value">{dateFilterLabel}</span>
              <DownOutlined className="text-[10px]" />
            </button>
          </Dropdown>
        </div>

        <div className="app-file-history-toolbar-right">
          <span className="app-file-history-count">
            {t("gitFileHistory.commitCount", { count: filteredCommits.length })}
          </span>

          <Dropdown
            trigger={["click"]}
            menu={{
              items: moreMenuItems,
              onClick: ({ key }) => {
                if (key === "follow") {
                  setFollowRenames(!followRenames);
                } else if (key === "reset") {
                  resetFilters();
                }
              },
            }}
          >
            <Button
              type="text"
              size="small"
              icon={<EllipsisOutlined />}
              aria-label={t("gitFileHistory.moreOptions")}
            />
          </Dropdown>

          <Tooltip title={t("gitFileHistory.refresh")}>
            <Button
              type="text"
              size="small"
              icon={<ReloadOutlined spin={loadingCommits} />}
              aria-label={t("gitFileHistory.refresh")}
              onClick={() => {
                void loadBranches();
                void loadHistory(null);
              }}
            />
          </Tooltip>
        </div>
      </div>

      {/* 两栏主体：提交列表 | 检视区 */}
      <div
        className="app-file-history-body"
        data-resizing={draggingCommitResizer ? "true" : "false"}
        style={bodyPaneStyle}
      >
        {/* 左栏：提交列表 */}
        <section className="app-file-history-commits">
          {loadingCommits && commits.length === 0 ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <Spin size="small" tip={t("gitFileHistory.loadingHistory")} />
            </div>
          ) : historyError ? (
            <div className="p-4">
              <Alert
                type="error"
                showIcon
                message={t("gitFileHistory.loadHistoryFailed")}
                description={historyError}
                action={
                  <Button size="small" onClick={() => void loadHistory(null)}>
                    {t("gitFileHistory.retry")}
                  </Button>
                }
              />
            </div>
          ) : filteredCommits.length === 0 ? (
            <div className="flex flex-1 flex-col items-center justify-center gap-3 p-6 text-center">
              <Empty
                image={Empty.PRESENTED_IMAGE_SIMPLE}
                description={
                  commits.length === 0
                    ? t("gitFileHistory.emptyHistory")
                    : t("gitFileHistory.emptyFiltered")
                }
              />
              {commits.length > 0 && hasActiveFilters ? (
                <Button size="small" onClick={resetFilters}>
                  {t("gitFileHistory.resetFilters")}
                </Button>
              ) : null}
            </div>
          ) : (
            <div
              role="listbox"
              tabIndex={0}
              className="app-file-history-commit-list app-thin-scrollbar"
              onKeyDown={handleCommitListKeyDown}
            >
              {filteredCommits.map((commit) => {
                const isSelected = commit.oid === selectedOid || commit.oid === compareOid;
                const isCompareBase = comparePair?.base.oid === commit.oid;
                const isCompareTarget = comparePair?.target.oid === commit.oid;
                const statusLetter = STATUS_LETTER_MAP[commit.changeStatus] ?? "M";
                return (
                  <button
                    key={commit.oid}
                    type="button"
                    role="option"
                    aria-selected={isSelected}
                    className="app-file-history-commit-row"
                    data-selected={isSelected ? "true" : "false"}
                    onClick={(event) => handleCommitRowClick(commit, event)}
                    onDoubleClick={() => void handleOpenStandaloneDiff()}
                  >
                    <span
                      className="app-file-history-status-badge"
                      data-status={commit.changeStatus}
                    >
                      {statusLetter}
                    </span>

                    <span className="app-file-history-commit-summary" title={commit.summary}>
                      {commit.summary}
                    </span>

                    {isCompareBase ? (
                      <span className="app-file-history-compare-pill">
                        {t("gitFileHistory.compareBaseTag")}
                      </span>
                    ) : isCompareTarget ? (
                      <span className="app-file-history-compare-pill">
                        {t("gitFileHistory.compareTargetTag")}
                      </span>
                    ) : null}

                    <span className="app-file-history-commit-meta">
                      <span className="max-w-[72px] truncate" title={commit.authorName}>
                        {commit.authorName}
                      </span>
                      <span className="app-file-history-commit-time">
                        {formatCompactCommitDate(commit.timestampMs)}
                      </span>
                    </span>
                  </button>
                );
              })}

              {hasMore ? (
                <div className="flex justify-center py-2">
                  <Button
                    size="small"
                    loading={loadingMore}
                    onClick={() => void loadHistory(commits[commits.length - 1]?.oid ?? null)}
                  >
                    {t("gitFileHistory.loadMore")}
                  </Button>
                </div>
              ) : null}
            </div>
          )}
        </section>

        <div
          className="app-file-history-resizer"
          data-dragging={draggingCommitResizer ? "true" : "false"}
          role="separator"
          aria-orientation="vertical"
          aria-label={t("gitFileHistory.resizeCommitPane")}
          aria-valuemin={MIN_FILE_HISTORY_COMMIT_WIDTH}
          aria-valuemax={paneWidths.maxCommitWidth}
          aria-valuenow={paneWidths.commitWidth}
          title={t("gitFileHistory.resizePaneHint")}
          tabIndex={0}
          onPointerDown={handleCommitResizerPointerDown}
          onPointerMove={handleCommitResizerPointerMove}
          onPointerUp={finishCommitResizerDrag}
          onPointerCancel={finishCommitResizerDrag}
          onLostPointerCapture={handleCommitResizerLostCapture}
          onDoubleClick={() => setCommitPaneWidth(DEFAULT_FILE_HISTORY_COMMIT_WIDTH)}
          onKeyDown={handleCommitResizerKeyDown}
        />

        {/* 右栏：可拉伸提交头 + 内联 Diff / 同提交文件 */}
        <section
          ref={inspectorRef}
          className="app-file-history-inspector"
          data-resizing={draggingHeaderResizer ? "true" : "false"}
          style={inspectorStyle}
        >
          {!selectedCommit ? (
            <div className="flex flex-1 items-center justify-center p-6">
              <Empty
                image={Empty.PRESENTED_IMAGE_SIMPLE}
                description={t("gitFileHistory.emptyHistory")}
              />
            </div>
          ) : (
            <>
              {/* 顶部：双提交对比横幅 OR 上下可拉伸的提交详情头 */}
              {comparePair ? (
                <div
                  className="app-file-history-commit-header"
                  data-custom-height="false"
                  data-has-resizer="false"
                >
                  <div className="app-file-history-commit-title-row">
                    <div className="flex min-w-0 items-center gap-2">
                      <SwapOutlined className="text-[var(--cs-primary)] shrink-0" />
                      <h3 className="app-file-history-commit-title">
                        {t("gitFileHistory.compareBanner")}
                      </h3>
                    </div>
                    <div className="flex items-center gap-1.5 shrink-0">
                      <Button
                        size="small"
                        icon={<ExportOutlined />}
                        onClick={() => void handleOpenStandaloneDiff()}
                      >
                        {t("gitFileHistory.openStandaloneDiff")}
                      </Button>
                      <Button
                        size="small"
                        icon={<CloseOutlined />}
                        onClick={() => setCompareOid(null)}
                      >
                        {t("gitFileHistory.exitCompare")}
                      </Button>
                    </div>
                  </div>
                  <div className="app-file-history-commit-submeta">
                    <span className="app-file-history-hash-btn">{comparePair.base.shortOid}</span>
                    <span className="max-w-[240px] truncate">{comparePair.base.summary}</span>
                    <span className="text-[var(--cs-text-tertiary)]">→</span>
                    <span className="app-file-history-hash-btn">{comparePair.target.shortOid}</span>
                    <span className="max-w-[240px] truncate">{comparePair.target.summary}</span>
                  </div>
                </div>
              ) : (
                <>
                  <div
                    ref={commitHeaderRef}
                    className="app-file-history-commit-header app-thin-scrollbar"
                    data-custom-height={headerLayout.height !== null ? "true" : "false"}
                    data-has-resizer="true"
                  >
                    <div className="app-file-history-commit-title-row">
                      <h3 className="app-file-history-commit-title">{selectedCommit.summary}</h3>
                      <Tooltip title={t("gitFileHistory.copyHash")}>
                        <button
                          type="button"
                          className="app-file-history-hash-btn shrink-0"
                          onClick={() => void handleCopyHash(selectedCommit)}
                        >
                          <span>{selectedCommit.shortOid}</span>
                          <CopyOutlined className="text-[11px]" />
                        </button>
                      </Tooltip>
                    </div>

                    <div className="app-file-history-commit-submeta">
                      <span className="inline-flex items-center gap-1.5">
                        <span className="font-medium text-[var(--cs-text-primary)]">
                          {selectedCommit.authorName}
                        </span>
                        {selectedCommit.authorEmail ? (
                          <span className="text-[var(--cs-text-tertiary)]">
                            {selectedCommit.authorEmail}
                          </span>
                        ) : null}
                      </span>

                      <span className="app-file-history-commit-time">
                        {formatFullTimestamp(selectedCommit.timestampMs)}
                      </span>

                      {selectedCommit.oldFilePath ? (
                        <span className="font-mono text-[11px] text-[var(--cs-primary)]">
                          {t("gitFileHistory.renamedFrom", { oldPath: selectedCommit.oldFilePath })}
                        </span>
                      ) : null}
                    </div>

                    {commitDetail?.body ? (
                      <div className="app-file-history-message-body">
                        <GitGraphCommitMarkdown source={commitDetail.body} />
                      </div>
                    ) : null}
                  </div>

                  <div
                    className="app-file-history-row-resizer"
                    data-dragging={draggingHeaderResizer ? "true" : "false"}
                    role="separator"
                    aria-orientation="horizontal"
                    aria-label={t("gitFileHistory.resizeCommitHeader")}
                    aria-valuemin={MIN_FILE_HISTORY_HEADER_HEIGHT}
                    aria-valuemax={headerLayout.maxHeight}
                    aria-valuenow={headerLayout.height ?? headerLayout.autoMaxHeight}
                    title={t("gitFileHistory.resizeHeaderHint")}
                    tabIndex={0}
                    onPointerDown={handleHeaderResizerPointerDown}
                    onPointerMove={handleHeaderResizerPointerMove}
                    onPointerUp={finishHeaderResizerDrag}
                    onPointerCancel={finishHeaderResizerDrag}
                    onLostPointerCapture={handleHeaderResizerLostCapture}
                    onDoubleClick={() => setCommitHeaderHeight(null)}
                    onKeyDown={handleHeaderResizerKeyDown}
                  />
                </>
              )}

              {/* 操作与视图切换栏 */}
              {!comparePair ? (
                <div className="app-file-history-action-bar">
                  <div className="app-file-history-segment" role="tablist">
                    <button
                      type="button"
                      role="tab"
                      aria-selected={inspectorView === "diff"}
                      className="app-file-history-segment-btn"
                      data-active={inspectorView === "diff" ? "true" : "false"}
                      onClick={() => setInspectorView("diff")}
                    >
                      <DiffOutlined />
                      <span>{t("gitFileHistory.tabDiff")}</span>
                    </button>
                    <button
                      type="button"
                      role="tab"
                      aria-selected={inspectorView === "files"}
                      className="app-file-history-segment-btn"
                      data-active={inspectorView === "files" ? "true" : "false"}
                      onClick={() => setInspectorView("files")}
                    >
                      <UnorderedListOutlined />
                      <span>{t("gitFileHistory.tabChangedFiles")}</span>
                      {commitDetail ? (
                        <span className="font-mono text-[11px] text-[var(--cs-text-tertiary)]">
                          {commitDetail.changedFiles}
                        </span>
                      ) : null}
                    </button>
                  </div>

                  <div className="flex items-center gap-1.5">
                    <Button
                      size="small"
                      icon={<FileTextOutlined />}
                      disabled={selectedCommit.changeStatus === "deleted"}
                      onClick={handleOpenReadOnlyVersion}
                    >
                      {t("gitFileHistory.openVersion")}
                    </Button>
                    <Button
                      size="small"
                      icon={<ExportOutlined />}
                      onClick={() => void handleOpenStandaloneDiff()}
                    >
                      {t("gitFileHistory.openStandaloneDiff")}
                    </Button>
                  </div>
                </div>
              ) : null}

              {/* 主视区：内联 Diff 或 同提交文件列表 */}
              {inspectorView === "files" && !comparePair ? (
                <div className="app-file-history-changed-files app-thin-scrollbar">
                  {loadingDetail ? (
                    <div className="flex flex-1 items-center justify-center p-6">
                      <Spin size="small" tip={t("gitFileHistory.loadingCommitFiles")} />
                    </div>
                  ) : detailError ? (
                    <Alert
                      type="error"
                      showIcon
                      message={t("gitFileHistory.commitFilesFailed")}
                      description={detailError}
                      action={
                        <Button size="small" onClick={() => void loadCommitDetail(selectedCommit.oid)}>
                          {t("gitFileHistory.retry")}
                        </Button>
                      }
                    />
                  ) : (
                    (commitDetail?.files ?? []).map((file) => {
                      const fileName = file.path.split("/").pop() ?? file.path;
                      const visual = getFileIconByName(fileName);
                      const isCurrentFile = file.path === selectedCommit.filePath;
                      return (
                        <button
                          key={`${file.status}:${file.path}`}
                          type="button"
                          className="app-file-history-changed-file-row"
                          data-current={isCurrentFile ? "true" : "false"}
                          onClick={() => void handleOpenChangedFileDiff(file)}
                        >
                          <span className="inline-flex text-xs shrink-0">{visual.icon}</span>
                          <span className="font-mono text-xs truncate flex-1">{file.path}</span>
                          {isCurrentFile ? (
                            <span className="text-[11px] text-[var(--cs-primary)] shrink-0">
                              {t("gitFileHistory.currentFileBadge")}
                            </span>
                          ) : null}
                        </button>
                      );
                    })
                  )}
                </div>
              ) : (
                <div ref={diffContainerRef} className="app-file-history-diff-stage">
                  {loadingDiff ? (
                    <div className="flex flex-1 items-center justify-center p-6">
                      <Spin size="small" tip={t("gitFileHistory.loadingDiff")} />
                    </div>
                  ) : diffError ? (
                    <div className="p-4">
                      <Alert
                        type="error"
                        showIcon
                        message={t("gitFileHistory.diffLoadFailed")}
                        description={diffError}
                        action={
                          <Button size="small" onClick={() => void loadInlineDiff()}>
                            {t("gitFileHistory.retry")}
                          </Button>
                        }
                      />
                    </div>
                  ) : !diffContent ? null : diffContent.contentKind === "image" ? (
                    <div className="grid flex-1 grid-cols-2 gap-4 overflow-auto p-4">
                      <div className="flex flex-col items-center gap-2 rounded-lg border border-[var(--cs-border-card)] bg-[var(--cs-bg-card)] p-3">
                        <span className="font-mono text-xs text-[var(--cs-text-secondary)]">
                          {diffContent.originalLabel}
                        </span>
                        {diffContent.originalImage ? (
                          <Image src={diffContent.originalImage} alt={diffContent.originalLabel} />
                        ) : (
                          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} />
                        )}
                      </div>
                      <div className="flex flex-col items-center gap-2 rounded-lg border border-[var(--cs-border-card)] bg-[var(--cs-bg-card)] p-3">
                        <span className="font-mono text-xs text-[var(--cs-text-secondary)]">
                          {diffContent.modifiedLabel}
                        </span>
                        {diffContent.modifiedImage ? (
                          <Image src={diffContent.modifiedImage} alt={diffContent.modifiedLabel} />
                        ) : (
                          <Empty image={Empty.PRESENTED_IMAGE_SIMPLE} />
                        )}
                      </div>
                    </div>
                  ) : diffContent.isBinary ? (
                    <div className="flex flex-1 items-center justify-center p-6">
                      <Empty
                        image={Empty.PRESENTED_IMAGE_SIMPLE}
                        description={t("gitFileHistory.binaryFileNotice")}
                      />
                    </div>
                  ) : diffContent.originalContent === diffContent.modifiedContent ? (
                    <div className="flex flex-1 items-center justify-center p-6">
                      <Empty
                        image={Empty.PRESENTED_IMAGE_SIMPLE}
                        description={t("gitFileHistory.noTextDiff")}
                      />
                    </div>
                  ) : (
                    <MonacoDiffEditor
                      isActive={isActive}
                      height="100%"
                      width="100%"
                      original={diffContent.originalContent}
                      modified={diffContent.modifiedContent}
                      language={diffLanguage}
                      theme={monacoTheme}
                      onMount={(editor) => {
                        disableMonacoCommandPalette(editor.getOriginalEditor(), monaco);
                        disableMonacoCommandPalette(editor.getModifiedEditor(), monaco);
                      }}
                      options={{
                        readOnly: true,
                        renderSideBySide,
                        fontFamily: monacoTypography.fontFamily,
                        fontSize: monacoTypography.fontSize,
                        lineHeight: monacoTypography.lineHeight,
                        minimap: { enabled: false },
                        scrollBeyondLastLine: false,
                        automaticLayout: true,
                        renderOverviewRuler: true,
                        diffWordWrap: "off",
                      }}
                    />
                  )}
                </div>
              )}
            </>
          )}
        </section>
      </div>
    </div>
  );
}
