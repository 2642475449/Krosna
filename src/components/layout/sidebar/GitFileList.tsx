import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useState,
  type ReactNode,
} from "react";
import { Button, Dropdown, Tooltip } from "antd";
import type { MenuProps } from "antd";
import {
  CheckOutlined,
  DownOutlined,
  MinusOutlined,
} from "@ant-design/icons";
import type { GitFileStatus, GitStatusType } from "@/types";
import { useWorkspaceRows } from "@/hooks/useWorkspaceRows";
import { chromeColor } from "@/lib/workspaceColor";
import { getFileIconByName, getFileVisual } from "@/lib/fileIcon";
import { getVirtualRange } from "@/lib/virtualList";

const FILE_ROW_HEIGHT = 28;
const FILE_ROW_OVERSCAN = 8;
const INITIAL_RENDERED_ROWS = 40;

/** 文件状态徽章标签 */
const STATUS_LABEL: Record<GitStatusType, string> = {
  modified: "M",
  added: "A",
  deleted: "D",
  untracked: "U",
  renamed: "R",
  typechange: "T",
  conflicted: "C",
};

/** 分割 Git 路径为文件名和父路径 */
function splitGitPath(path: string) {
  const normalized = path.replace(/\\/g, "/");
  const parts = normalized.split("/");
  const fileName = parts.pop() ?? normalized;
  return {
    fileName,
    parentPath: parts.join("\\"),
  };
}

function renderDiffStat(value: number | null | undefined, prefix: "+" | "-") {
  if (typeof value !== "number" || value <= 0) {
    return null;
  }

  return `${prefix}${value}`;
}

interface GitFileListProps {
  projectPath: string;
  /** 文件列表 */
  files: GitFileStatus[];
  /** 是否为已暂存文件 */
  staged: boolean;
  /** 分组标题 */
  sectionTitle: string;
  /** 操作按钮提示文本（暂存/取消暂存） */
  actionText: string;
  /** 是否折叠 */
  collapsed: boolean;
  /** 切换折叠状态 */
  onToggleCollapse: () => void;
  /** 当前正在打开差异的文件路径 */
  openingDiffPath: string | null;
  activeDiffKey: string | null;
  /** 查看差异回调 */
  onViewDiff: (
    filePath: string,
    staged: boolean,
    oldFilePath?: string | null,
    hunkActionsAvailable?: boolean,
    preview?: boolean,
    changeKind?: GitStatusType,
  ) => void;
  /** 暂存/取消暂存单个文件 */
  onToggleFile: (file: GitFileStatus) => void;
  /** 暂存/取消暂存所有文件 */
  onToggleAll: () => void;
  /** 丢弃更改回调（仅 unstaged） */
  onDiscard?: (filePath: string) => void;
  /** 构建右键菜单 */
  buildFileMenu: (file: GitFileStatus, staged: boolean) => MenuProps;
  /** 当前 Git 操作不允许常规暂存/取消暂存 */
  actionsDisabled?: boolean;
  /** 额外的操作按钮（如 discard all） */
  extraActions?: ReactNode;
}

/**
 * Git 文件列表组件
 *
 * 复用于显示已暂存和未暂存的文件列表。
 */
export function GitFileList({
  projectPath,
  files,
  staged,
  sectionTitle,
  actionText,
  collapsed,
  onToggleCollapse,
  openingDiffPath,
  activeDiffKey,
  onViewDiff,
  onToggleFile,
  onToggleAll,
  buildFileMenu,
  actionsDisabled = false,
  extraActions,
}: GitFileListProps) {
  const fileKey = (file: GitFileStatus) => (staged ? "staged-" : "unstaged-") + file.path;
  const selected = (file: GitFileStatus) => activeDiffKey === fileKey(file) || openingDiffPath === file.path;
  const openDiff = (file: GitFileStatus, preview: boolean) => {
    const hunks = !["conflicted", "deleted", "typechange", "untracked"].includes(file.statusType);
    onViewDiff(file.path, staged, file.oldPath, hunks, preview, file.statusType);
  };
  const keyAt = (index: number) => {
    const file = files[index];
    return file && JSON.stringify([projectPath, staged, file.path, file.oldPath, file.statusType, actionsDisabled]);
  };
  const { ref: listRef, native, interactive, hover } = useWorkspaceRows(collapsed || !files.length ? null : {
    count: files.length,
    rowHeight: FILE_ROW_HEIGHT,
    keyAt,
    read(index, theme) {
      const file = files[index];
      const { fileName, parentPath } = splitGitPath(file.path);
      const visual = getFileVisual(fileName);
      return {
        kind: "git", name: fileName, parent: parentPath, old: file.oldPath || undefined,
        change: STATUS_LABEL[file.statusType] ?? "M",
        added: renderDiffStat(file.insertions, "+") ?? undefined,
        removed: renderDiffStat(file.deletions, "-") ?? undefined,
        selected: selected(file), staged, disabled: actionsDisabled,
        icon: visual.svg, tint: chromeColor(visual.color) ?? theme.muted,
      };
    },
    action(index, event) {
      const file = files[index];
      if (!file || event.phase !== "click") return;
      if (event.part === "git") openDiff(file, !event.double);
      if (event.part === "toggle" && !event.double && !actionsDisabled) onToggleFile(file);
    },
  });
  const [tooltip, setTooltip] = useState<typeof hover>();
  useEffect(() => {
    if (hover?.part !== "toggle" || actionsDisabled) return;
    const timer = window.setTimeout(() => setTooltip(hover), 400);
    return () => window.clearTimeout(timer);
  }, [hover, actionsDisabled]);
  const [renderedRange, setRenderedRange] = useState({
    start: 0,
    end: Math.min(files.length, INITIAL_RENDERED_ROWS),
  });

  const updateRenderedRange = useCallback(() => {
    const list = listRef.current;
    const scrollContainer = list?.closest<HTMLElement>(".app-project-tree-scroll");
    if (!list || !scrollContainer) {
      setRenderedRange({ start: 0, end: Math.min(files.length, INITIAL_RENDERED_ROWS) });
      return;
    }

    const listRect = list.getBoundingClientRect();
    const scrollRect = scrollContainer.getBoundingClientRect();
    const nextRange = getVirtualRange(
      files.length,
      FILE_ROW_HEIGHT,
      Math.max(0, scrollRect.top - listRect.top),
      Math.max(0, scrollRect.bottom - listRect.top),
      FILE_ROW_OVERSCAN,
    );
    setRenderedRange((current) =>
      current.start === nextRange.start && current.end === nextRange.end ? current : nextRange,
    );
  }, [files.length]);

  useLayoutEffect(() => {
    updateRenderedRange();
  }, [collapsed, updateRenderedRange]);

  useEffect(() => {
    const list = listRef.current;
    const scrollContainer = list?.closest<HTMLElement>(".app-project-tree-scroll");
    if (!list || !scrollContainer || collapsed) return;

    scrollContainer.addEventListener("scroll", updateRenderedRange, { passive: true });
    const resizeObserver = new ResizeObserver(updateRenderedRange);
    resizeObserver.observe(scrollContainer);
    resizeObserver.observe(list);
    return () => {
      scrollContainer.removeEventListener("scroll", updateRenderedRange);
      resizeObserver.disconnect();
    };
  }, [collapsed, updateRenderedRange]);

  if (files.length === 0) {
    return null;
  }

  return (
    <div className="git-file-list mb-1">
      {/* 分组标题 */}
      <div className="git-file-section-header group">
        <button
          type="button"
          className="flex min-w-0 items-center gap-1.5 text-left text-[12px] font-semibold text-[var(--cs-text-secondary)] hover:text-[var(--cs-text-primary)]"
          onClick={onToggleCollapse}
        >
          <DownOutlined className="app-disclosure-chevron text-[9px]" data-open={!collapsed} />
          <span className="truncate">{sectionTitle}</span>
        </button>
        <div className="flex shrink-0 items-center gap-1">
          <div className="hidden items-center gap-0.5 group-hover:flex group-focus-within:flex">
            <Tooltip title={actionText} mouseEnterDelay={0.4}>
              <Button
                type="text"
                size="small"
                aria-label={actionText}
                icon={staged ? <MinusOutlined /> : <CheckOutlined />}
                disabled={actionsDisabled}
                className="h-5 w-5 min-w-5 p-0 text-[var(--cs-text-secondary)]"
                onClick={onToggleAll}
              />
            </Tooltip>
            {extraActions}
          </div>
          <span
            key={files.length}
            className="app-badge-pop inline-flex min-w-[18px] items-center justify-center rounded-full bg-[color-mix(in_srgb,var(--cs-text-secondary)_10%,transparent)] px-1.5 font-mono text-[10px] font-medium leading-[16px] tabular-nums text-[var(--cs-text-secondary)]"
          >
            {files.length}
          </span>
        </div>
      </div>

      {/* 文件列表 */}
      {!collapsed && (
        <div
          ref={listRef}
          className="relative"
          style={{ height: files.length * FILE_ROW_HEIGHT }}
        >
          {files.slice(renderedRange.start, renderedRange.end).map((file, visibleIndex) => {
            const index = renderedRange.start + visibleIndex;
            const path = native ? null : splitGitPath(file.path);
            const fileVisual = path && getFileIconByName(path.fileName);
            const addedText = !native && renderDiffStat(file.insertions, "+");
            const removedText = !native && renderDiffStat(file.deletions, "-");
            const isDeletedUnstaged = !staged && file.statusType === "deleted";
            const showTooltip = !!hover && hover === tooltip && hover.index === index && hover.key === keyAt(index);

            return (
              <div
                key={fileKey(file)}
                className="absolute inset-x-0"
                style={{ top: index * FILE_ROW_HEIGHT }}
              >
                <Dropdown trigger={["contextMenu"]} menu={buildFileMenu(file, staged)}>
                  <div
                    className="git-file-row group"
                    data-gpui-index={index}
                    aria-label={native ? file.path : undefined}
                    data-selected={selected(file) ? "true" : "false"}
                    onClick={() => openDiff(file, true)}
                    onDoubleClick={() => openDiff(file, false)}
                  >
                    {path && fileVisual && (
                      <>
                        <span
                          className="inline-flex shrink-0 text-[14px]"
                          style={{ color: fileVisual.color }}
                        >
                          {fileVisual.icon}
                        </span>
                        <span
                          className={`min-w-0 flex-1 truncate text-[13px] leading-[22px] text-[var(--cs-text-primary)] ${
                            isDeletedUnstaged ? "line-through opacity-50" : ""
                          }`}
                        >
                          {file.oldPath ? (
                            <span className="mr-1 text-[11px] text-[var(--cs-text-tertiary)]">
                              {file.oldPath} →
                            </span>
                          ) : null}
                          {path.fileName}
                          {path.parentPath ? (
                            <span className="ml-1.5 text-[11px] text-[var(--cs-text-tertiary)]">
                              {path.parentPath}
                            </span>
                          ) : null}
                        </span>
                      </>
                    )}
                    <div className="ml-auto flex shrink-0 items-center gap-1.5">
                      {!native && <span className="git-file-diff-stats">
                        {addedText ? <span className="git-file-diff-added">{addedText}</span> : null}
                        {removedText ? <span className="git-file-diff-removed">{removedText}</span> : null}
                      </span>}
                      <div className="git-file-trailing">
                        {!native && <span
                          className="git-status-badge git-file-status-badge"
                          data-status={file.statusType}
                        >
                          {STATUS_LABEL[file.statusType] ?? "M"}
                        </span>}
                        <Tooltip
                          title={actionText}
                          mouseEnterDelay={0.4}
                          {...(interactive ? {
                            open: showTooltip, trigger: [], placement: "right" as const,
                            align: { offset: [32, 0] }, autoAdjustOverflow: false,
                          } : {})}
                        >
                          <Button
                            type="text"
                            size="small"
                            aria-label={actionText}
                            icon={native ? undefined : staged ? <MinusOutlined /> : <CheckOutlined />}
                            disabled={actionsDisabled}
                            className="git-file-action-button h-5 w-5 min-w-5 p-0 text-[var(--cs-text-secondary)]"
                            onDoubleClick={(e) => e.stopPropagation()}
                            onClick={(e) => {
                              e.stopPropagation();
                              if (actionsDisabled) return;
                              onToggleFile(file);
                            }}
                          />
                        </Tooltip>
                      </div>
                    </div>
                  </div>
                </Dropdown>
              </div>
            );
          })}
        </div>
      )}
    </div>
  );
}
