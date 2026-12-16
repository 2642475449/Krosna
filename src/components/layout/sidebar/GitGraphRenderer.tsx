/**
 * Git Graph Renderer - 对齐 VS Code SCM History 的泳道模型与节点几何
 * 参考: vscode-main/src/vs/workbench/contrib/scm/browser/scmHistory.ts
 *
 * 使用虚拟滚动优化：只渲染可见区域的提交记录，大幅减少DOM节点数量
 */

import { useMemo, useState, useRef, useCallback, useEffect } from "react";
import { Dropdown, Tooltip } from "antd";
import { useTranslation } from "react-i18next";
import { useWorkspaceRows } from "@/hooks/useWorkspaceRows";
import { nearGraphEnd } from "@/lib/gitGraphViewport";
import { getVirtualRange } from "@/lib/virtualList";
import { getFileVisual } from "@/lib/fileIcon";
import { chromeColor } from "@/lib/workspaceColor";
import { graphBadgeColors, graphColor, graphGeometry, graphPath, graphSlot, type GraphRow } from "@/lib/workspaceGit";
import type { MenuProps } from "antd";
import type {
  GitGraphChangedFile,
  GitGraphCommit,
  GitGraphRef,
} from "@/types";
import {
  GIT_GRAPH_FILE_ROW_HEIGHT, STATUS_BADGE, splitGitPath,
  getGitGraphExpansionRowCount,
  GitGraphChangedFiles,
} from "./GitGraphChangedFiles";
import { splitWorktreeReferences } from "./gitGraphReferences";

const SWIMLANE_HEIGHT = GIT_GRAPH_FILE_ROW_HEIGHT;
const SWIMLANE_WIDTH = 11;
const ROW_HORIZONTAL_INSET = 4;
const SWIMLANE_CURVE_RADIUS = 5;
const CIRCLE_RADIUS = 4;
const CIRCLE_STROKE_WIDTH = 2;

const HISTORY_ITEM_REF_COLOR = "#59a4f9";
const HISTORY_ITEM_REMOTE_REF_COLOR = "#B180D7";
const HISTORY_ITEM_BASE_REF_COLOR = "#EA5C00";

const COLOR_REGISTRY = [
  "#FFB000",
  "#DC267F",
  "#994F00",
  "#40B0A6",
  "#B66DFF",
];

interface GraphNode {
  readonly id: string;
  readonly color: string;
}

interface GraphRowLayout {
  kind: "HEAD" | "node";
  inputSwimlanes: GraphNode[];
  outputSwimlanes: GraphNode[];
}

interface ReferenceBadge {
  key: string;
  name: string;
  color?: string;
  worktreeCount?: number;
  worktreeNames?: string[];
}

function rot(index: number, modulo: number): number {
  return ((index % modulo) + modulo) % modulo;
}

function getRefColor(ref: GitGraphRef, branchColorMap: Map<string, string>): string | undefined {
  switch (ref.kind) {
    case "head":
      return HISTORY_ITEM_REF_COLOR;
    case "remote":
      return HISTORY_ITEM_REMOTE_REF_COLOR;
    case "tag":
      return HISTORY_ITEM_BASE_REF_COLOR;
    case "branch":
    case "ref":
      return branchColorMap.get(ref.name);
    default:
      return undefined;
  }
}

function getCommitLabelColor(commit: GitGraphCommit | undefined, branchColorMap: Map<string, string>): string | undefined {
  if (!commit) {
    return undefined;
  }

  for (const ref of commit.refs) {
    const color = getRefColor(ref, branchColorMap);
    if (color) {
      return color;
    }
  }

  return undefined;
}

function getReferenceBadges(
  commit: GitGraphCommit,
  branchColorMap: Map<string, string>,
  fallbackColor: string,
  worktreeLabel: (count: number) => string,
): ReferenceBadge[] {
  const { regular, worktrees } = splitWorktreeReferences(commit.refs);
  const badges: ReferenceBadge[] = [...regular]
    .sort((a, b) => {
      const rank = (kind: string) => {
        switch (kind) {
          case "head":
            return 0;
          case "branch":
            return 1;
          case "remote":
            return 2;
          case "tag":
            return 3;
          default:
            return 4;
        }
      };

      return rank(a.kind) - rank(b.kind) || a.name.localeCompare(b.name);
    })
    .map((ref) => ({
      key: `${ref.kind}:${ref.name}`,
      name: ref.name,
      color: getRefColor(ref, branchColorMap) ?? fallbackColor,
    }));

  if (worktrees.length > 0) {
    badges.push({
      key: "worktrees",
      name: worktreeLabel(worktrees.length),
      worktreeCount: worktrees.length,
      worktreeNames: worktrees.map((ref) => ref.name),
    });
  }

  return badges;
}

function buildBranchColorMap(commits: GitGraphCommit[]): Map<string, string> {
  const colorMap = new Map<string, string>();
  let colorIndex = -1;

  for (const commit of commits) {
    for (const ref of commit.refs) {
      if ((ref.kind !== "branch" && ref.kind !== "ref") || colorMap.has(ref.name)) {
        continue;
      }

      colorIndex = rot(colorIndex + 1, COLOR_REGISTRY.length);
      colorMap.set(ref.name, COLOR_REGISTRY[colorIndex]);
    }
  }

  return colorMap;
}

function computeGraphRows(commits: GitGraphCommit[]): {
  rows: GraphRowLayout[];
  branchColorMap: Map<string, string>;
} {
  const rows: GraphRowLayout[] = [];
  const commitsByOid = new Map(commits.map((commit) => [commit.oid, commit]));
  const branchColorMap = buildBranchColorMap(commits);
  let colorIndex = -1;

  for (const commit of commits) {
    const previousRow = rows.length > 0 ? rows[rows.length - 1] : undefined;
    // 泳道只读，相邻行共享边界，避免为每条历史记录重复复制节点。
    const inputSwimlanes = previousRow?.outputSwimlanes ?? [];
    const outputSwimlanes: GraphNode[] = [];
    let firstParentAdded = false;

    // 一个分支到达根提交时，其它分支的泳道仍应继续。
    for (const node of inputSwimlanes) {
      if (node.id !== commit.oid) {
        outputSwimlanes.push(node);
      } else if (!firstParentAdded && commit.parentOids.length > 0) {
        outputSwimlanes.push({
          id: commit.parentOids[0],
          color: getCommitLabelColor(commit, branchColorMap) ?? node.color,
        });
        firstParentAdded = true;
      }
    }

    for (let i = firstParentAdded ? 1 : 0; i < commit.parentOids.length; i += 1) {
      let color =
        i === 0
          ? getCommitLabelColor(commit, branchColorMap)
          : getCommitLabelColor(commitsByOid.get(commit.parentOids[i]), branchColorMap);

      if (!color) {
        colorIndex = rot(colorIndex + 1, COLOR_REGISTRY.length);
        color = COLOR_REGISTRY[colorIndex];
      }

      outputSwimlanes.push({
        id: commit.parentOids[i],
        color,
      });
    }

    rows.push({
      kind: commit.refs.some((ref) => ref.kind === "head") ? "HEAD" : "node",
      inputSwimlanes,
      outputSwimlanes,
    });
  }

  return { rows, branchColorMap };
}

interface GitGraphRendererProps {
  projectPath?: string | null;
  fileHistoryPath?: string | null;
  commits: GitGraphCommit[];
  selectedCommitOid?: string | null;
  expandedCommitOid?: string | null;
  expandedFiles?: GitGraphChangedFile[];
  expandedFilesLoading?: boolean;
  expandedFilesError?: boolean;
  selectedFileKey?: string | null;
  openingFileKey?: string | null;
  onLoadMore?: () => void;
  onCommitSelect?: (commit: GitGraphCommit) => void;
  onFileSelect?: (
    commit: GitGraphCommit,
    file: GitGraphChangedFile,
  ) => void;
  buildCommitMenu?: (commit: GitGraphCommit) => MenuProps;
  onCommitHover?: (commit: GitGraphCommit, rect: DOMRect) => void;
  onCommitLeave?: () => void;
}
export function GitGraphRenderer({
  projectPath,
  fileHistoryPath,
  commits,
  selectedCommitOid,
  expandedCommitOid,
  expandedFiles = [],
  expandedFilesLoading = false,
  expandedFilesError = false,
  selectedFileKey = null,
  openingFileKey = null,
  onLoadMore,
  onCommitSelect,
  onFileSelect,
  buildCommitMenu,
  onCommitHover,
  onCommitLeave,
}: GitGraphRendererProps) {
  const { t } = useTranslation();
  const worktreeLabel = (count: number) => t("sidebar.gitGraphWorktreeCount", { count });
  const { rows, branchColorMap } = useMemo(() => computeGraphRows(commits), [commits]);
  const [hoveredCommitOid, setHoveredCommitOid] = useState<string | null>(null);
  const expandedCommitIndex = expandedCommitOid
    ? commits.findIndex((commit) => commit.oid === expandedCommitOid)
    : -1;
  const expansionRowCount = expandedCommitIndex >= 0
    ? getGitGraphExpansionRowCount(
        expandedFiles,
        expandedFilesLoading,
        expandedFilesError,
      )
    : 0;
  const rowCount = commits.length + expansionRowCount;
  const totalHeight = rowCount * SWIMLANE_HEIGHT;

  // 虚拟滚动相关
  const containerRef = useRef<HTMLDivElement>(null);
  const [scrollTop, setScrollTop] = useState(0);
  const [containerHeight, setContainerHeight] = useState(0);

  // 展开列表也按物理行取窗口。滚动时不再重新扫描之前所有提交。
  const view = getVirtualRange(rowCount, SWIMLANE_HEIGHT, scrollTop, scrollTop + containerHeight, 5);
  const slotAt = (slot: number) => graphSlot(slot, expandedCommitIndex, expansionRowCount);
  const fileKey = (commit: GitGraphCommit, file: GitGraphChangedFile) => commit.oid + ":" + file.path;
  const geometry = (idx: number) => {
    const row = rows[idx];
    return graphGeometry(commits[idx], row.inputSwimlanes, row.outputSwimlanes, HISTORY_ITEM_REF_COLOR);
  };
  const expanded = expandedCommitIndex >= 0 ? geometry(expandedCommitIndex) : null;
  const fileLinks = expanded ? rows[expandedCommitIndex].outputSwimlanes.map((item, i) =>
    ({ kind: "line" as const, from: i, to: i, color: graphColor(item.color) })) : [];
  const keyAt = (slot: number) => {
    const { commit: idx, file } = slotAt(slot);
    const commit = commits[idx];
    if (!commit) return;
    const identity = [projectPath, fileHistoryPath, commit.oid];
    if (file < 0) return JSON.stringify(identity);
    const item = expandedFiles[file];
    return JSON.stringify([...identity, expandedFilesLoading || expandedFilesError || !item
      ? null : [item.path, item.oldPath, item.status]]);
  };
  const { ref: graphRef, native, hover } = useWorkspaceRows(rowCount ? {
    count: rowCount,
    rowHeight: SWIMLANE_HEIGHT,
    keyAt,
    action(slot, event) {
      if (event.phase !== "click" || event.part !== "graph") return;
      const { commit: idx, file } = slotAt(slot);
      const commit = commits[idx];
      if (!commit) return;
      if (file < 0) onCommitSelect?.(commit);
      else if (!expandedFilesLoading && !expandedFilesError && expandedFiles[file]) {
        onFileSelect?.(commit, expandedFiles[file]);
      }
    },
    read(slot, theme): GraphRow {
      const { commit: idx, file: fileIndex } = slotAt(slot);
      const commit = commits[idx];
      if (fileIndex < 0 || !expanded) {
        const { lane, color, columns, links } = geometry(idx);
        if (columns > 256 || links.length > 512) throw new RangeError("Graph too wide for native painting");
        return {
          kind: "graph", name: commit.summary, columns, selected: selectedCommitOid === commit.oid,
          links: links.map(link => ({ ...link, color: graphColor(link.color) })),
          node: {
            lane, color: graphColor(color), head: rows[idx].kind === "HEAD",
            merge: commit.parentOids.length > 1, oid: commit.shortOid,
            badges: getReferenceBadges(commit, branchColorMap, color, worktreeLabel)
              .slice(0, 128)
              .map(ref => ({ name: ref.name, ...(ref.color && graphBadgeColors(ref.color, theme)) })),
          },
        };
      }
      const base = {
        kind: "graph" as const, columns: expanded.columns, selected: false, links: fileLinks,
      };
      const file = expandedFiles[fileIndex];
      if (expandedFilesLoading || expandedFilesError || !file) {
        if (expandedFilesLoading) return { ...base, name: t("sidebar.gitGraphFilesLoading"), note: "loading" };
        if (expandedFilesError) return { ...base, name: t("sidebar.gitGraphFilesLoadFailed"), note: "error" };
        return { ...base, name: t("sidebar.gitGraphFilesEmpty"), note: "empty" };
      }
      const { fileName, parentPath } = splitGitPath(file.path);
      const key = fileKey(commit, file);
      const visual = getFileVisual(fileName);
      const badge = STATUS_BADGE[file.status] ?? STATUS_BADGE.modified;
      return {
        ...base, name: fileName, selected: selectedFileKey === key,
        file: {
          parent: parentPath, old: file.oldPath || undefined, opening: openingFileKey === key,
          icon: visual.svg, tint: chromeColor(visual.color) ?? theme.muted,
          badge: badge.label, ink: chromeColor(badge.color) ?? (file.status === "added" ? theme.green : theme.danger),
        },
      };
    },
  } : null);

  const pointed = hover?.part === "graph" && keyAt(hover.index) === hover.key
    ? slotAt(hover.index) : undefined;
  const nativeCommit = pointed?.file === -1 ? commits[pointed.commit] : undefined;
  const [tooltip, setTooltip] = useState<typeof hover>();
  useEffect(() => {
    if (!hover || nativeCommit) return;
    const timer = window.setTimeout(() => setTooltip(hover), 400);
    return () => window.clearTimeout(timer);
  }, [hover, nativeCommit]);
  useEffect(() => {
    if (!nativeCommit || !onCommitHover || !graphRef.current) return;
    const row = graphRef.current.querySelector<HTMLElement>('[data-gpui-index="' + hover?.index + '"]');
    if (!row) return;
    onCommitHover(nativeCommit, row.getBoundingClientRect());
    return () => onCommitLeave?.();
  }, [nativeCommit, hover?.index, graphRef, onCommitHover, onCommitLeave]);

  const handleScroll = useCallback(() => {
    if (containerRef.current) {
      setScrollTop(containerRef.current.scrollTop);
    }
  }, []);

  useEffect(() => {
    const container = containerRef.current;
    if (!container) return;

    // 初始获取容器高度
    setContainerHeight(container.clientHeight);

    // 监听滚动
    container.addEventListener("scroll", handleScroll, { passive: true });

    // 监听容器尺寸变化
    const resizeObserver = new ResizeObserver((entries) => {
      const entry = entries[0];
      if (entry) {
        setContainerHeight(entry.contentRect.height);
      }
    });
    resizeObserver.observe(container);

    return () => {
      container.removeEventListener("scroll", handleScroll);
      resizeObserver.disconnect();
    };
  }, [handleScroll]);

  useEffect(() => {
    if (onLoadMore && nearGraphEnd(scrollTop, containerHeight, totalHeight)) onLoadMore();
  }, [onLoadMore, scrollTop, containerHeight, totalHeight]);

  const offsetY = SWIMLANE_HEIGHT * view.start;
  const visible = Array.from({ length: view.end - view.start }, (_, i) => slotAt(view.start + i));

  const selectedBackground = "color-mix(in srgb, var(--cs-primary) 12%, var(--cs-bg-card-solid, var(--cs-bg-sidebar)) 88%)";

  // 保留原窗口和弹窗覆盖时的回退内容，原生帧无需创建 SVG 或计算第二份连线。
  function webCommit(idx: number) {
    const commit = commits[idx];
    const row = rows[idx];
    const isHead = row.kind === "HEAD";
    const isMerge = commit.parentOids.length > 1;
    const isHovered = hoveredCommitOid === commit.oid;
    const isSelected = selectedCommitOid === commit.oid;
    const baseBackdrop = "var(--cs-bg-card-solid, var(--cs-bg-sidebar))";
    const nodeInnerBackdrop = isSelected
      ? selectedBackground
      : isHovered
        ? "var(--cs-bg-hover)"
        : baseBackdrop;
    const outerNodeStroke = isSelected || isHovered ? "transparent" : baseBackdrop;
    const regularNodeStroke = isSelected ? selectedBackground : isHovered ? "var(--cs-bg-hover)" : baseBackdrop;

    const { lane: circleIndex, columns, color: circleColor, links } = geometry(idx);
    const rowGraphWidth = SWIMLANE_WIDTH * (columns + 1);
    const referenceBadges = getReferenceBadges(commit, branchColorMap, circleColor, worktreeLabel);
    const svgElements: React.ReactNode[] = links.map((link, index) => (
      <path key={index} d={graphPath(link, SWIMLANE_WIDTH, SWIMLANE_CURVE_RADIUS)}
        fill="none" stroke={link.color} strokeWidth={1} strokeLinecap="round" />
    ));

    const cx = SWIMLANE_WIDTH * (circleIndex + 1);
    const cy = SWIMLANE_WIDTH;

    if (isHead) {
      svgElements.push(
        <circle
          key="outer"
          cx={cx}
          cy={cy}
          r={CIRCLE_RADIUS + 3}
          fill={circleColor}
          stroke={outerNodeStroke}
          strokeWidth={CIRCLE_STROKE_WIDTH}
        />,
        <circle
          key="inner"
          cx={cx}
          cy={cy}
          r={CIRCLE_STROKE_WIDTH}
          fill={nodeInnerBackdrop}
          stroke={nodeInnerBackdrop}
          strokeWidth={CIRCLE_RADIUS}
        />
      );
    } else if (isMerge) {
      svgElements.push(
        <circle
          key="outer"
          cx={cx}
          cy={cy}
          r={CIRCLE_RADIUS + 2}
          fill={circleColor}
          stroke={outerNodeStroke}
          strokeWidth={CIRCLE_STROKE_WIDTH}
        />,
        <circle
          key="inner"
          cx={cx}
          cy={cy}
          r={CIRCLE_RADIUS - 1}
          fill={circleColor}
          stroke={nodeInnerBackdrop}
          strokeWidth={CIRCLE_STROKE_WIDTH}
        />
      );
    } else {
      svgElements.push(
        <circle
          key="node"
          cx={cx}
          cy={cy}
          r={CIRCLE_RADIUS + 1}
          fill={circleColor}
          stroke={regularNodeStroke}
          strokeWidth={CIRCLE_STROKE_WIDTH}
        />
      );
    }

    return (
      <>
        <div className="shrink-0" style={{ width: rowGraphWidth, height: SWIMLANE_HEIGHT }}>
          <svg
            width={rowGraphWidth}
            height={SWIMLANE_HEIGHT}
            viewBox={`0 0 ${rowGraphWidth} ${SWIMLANE_HEIGHT}`}
          >
            {svgElements}
          </svg>
        </div>

        <div className="flex items-center min-w-0 flex-1 gap-1.5" style={{ paddingLeft: 8 }}>
          {referenceBadges.length > 0 ? (
            <div className="flex shrink-0 items-center gap-1 max-w-[140px] min-w-0">
              {referenceBadges.map((ref) => {
                if (ref.worktreeCount) {
                  return (
                    <span
                      key={ref.key}
                      title={ref.worktreeNames?.join("\n")}
                      className="inline-flex shrink-0 items-center rounded-[10px] border px-1.5 text-[10px] font-medium"
                      style={{
                        borderColor: "color-mix(in srgb, var(--cs-text-secondary) 28%, transparent)",
                        color: "var(--cs-text-secondary)",
                        lineHeight: "16px",
                      }}
                    >
                      {ref.name}
                    </span>
                  );
                }

                const isColored = Boolean(ref.color);
                const badgeBackground = isColored
                  ? ref.color
                  : "color-mix(in srgb, var(--cs-text-secondary) 18%, transparent)";
                const badgeForeground = isColored
                  ? nodeInnerBackdrop
                  : "var(--cs-text-primary)";

                return (
                  <span
                    key={ref.key}
                    className="inline-flex min-w-0 max-w-[100px] items-center rounded-[10px]"
                    style={{
                      background: badgeBackground,
                      color: badgeForeground,
                      lineHeight: "18px",
                      transition: "background-color 140ms ease, color 140ms ease",
                    }}
                  >
                    <span
                      className="truncate"
                      style={{
                        fontSize: 11,
                        paddingLeft: 6,
                        paddingRight: 6,
                        fontWeight: 500,
                      }}
                    >
                      {ref.name}
                    </span>
                  </span>
                );
              })}
            </div>
          ) : null}
          <span
            className="truncate flex-1 min-w-0"
            style={{
              fontSize: 12,
              lineHeight: "15px",
              color: "var(--cs-text-primary)",
              fontWeight: isHead ? 600 : 400,
            }}
          >
            {commit.summary}
          </span>
          <span
            className="shrink-0"
            style={{
              fontSize: 11,
              lineHeight: "14px",
              color: "var(--cs-text-tertiary)",
              fontFamily: "var(--font-mono)",
            }}
          >
            {commit.shortOid}
          </span>
        </div>
      </>
    );
  }

  return (
    <div
      ref={containerRef}
      className="flex flex-col flex-1 min-h-0 overflow-y-auto app-project-tree-scroll px-1"
      style={{ position: "relative" }}
    >
      {/* 占位元素，撑开滚动高度 */}
      <div ref={graphRef} className="shrink-0" style={{ height: totalHeight, position: "relative" }}>
        {/* 可见区域容器 */}
        <div style={{ position: "absolute", top: offsetY, left: 0, right: 0 }}>
          {visible.map(({ commit: idx, file: fileIndex }, localIdx) => {
            const commit = commits[idx];
            if (fileIndex >= 0 && expanded) {
              if (!native) {
                // 兼容视图也只挂载视口内的文件，连续的文件共用一幅泳道图。
                if (fileIndex > 0 && localIdx > 0) return null;
                return (
                  <GitGraphChangedFiles
                    key={commit.oid + ":files"}
                    files={expandedFiles.slice(fileIndex, fileIndex + visible.length - localIdx)}
                    loading={expandedFilesLoading}
                    error={expandedFilesError}
                    graphWidth={SWIMLANE_WIDTH * (expanded.columns + 1)}
                    graphInset={ROW_HORIZONTAL_INSET}
                    laneLines={rows[idx].outputSwimlanes.map((node, index) => ({
                      x: SWIMLANE_WIDTH * (index + 1),
                      color: node.color,
                    }))}
                    selectedFileKey={selectedFileKey}
                    openingFileKey={openingFileKey}
                    getFileKey={(file) => fileKey(commit, file)}
                    onFileSelect={(file) => onFileSelect?.(commit, file)}
                  />
                );
              }
              const file = expandedFiles[fileIndex];
              if (expandedFilesLoading || expandedFilesError || !file) {
                return <div className="h-[22px]" key={commit.oid + ":note"} />;
              }
              const label = file.oldPath ? file.oldPath + " → " + file.path : file.path;
              const button = (
                <button key={fileKey(commit, file)} type="button"
                  className="block h-[22px] w-full" title={label} aria-label={label}
                  data-gpui-index={view.start + localIdx}
                  onClick={() => onFileSelect?.(commit, file)} />
              );
              if (hover && hover === tooltip && pointed?.file === fileIndex) {
                return (
                  <Tooltip key={fileKey(commit, file)} title={label} open trigger={[]} placement="right"
                    align={{ offset: [32, 0] }} autoAdjustOverflow={false}>
                    {button}
                  </Tooltip>
                );
              }
              return button;
            }
            const isHovered = hoveredCommitOid === commit.oid;
            const isSelected = selectedCommitOid === commit.oid;
            const rowBackground = isSelected
              ? selectedBackground
              : isHovered
                ? "var(--cs-bg-hover)"
                : "transparent";
            return (
              <div key={commit.oid}>
                <Dropdown
                  trigger={["contextMenu"]}
                  menu={buildCommitMenu?.(commit)}
                  disabled={!buildCommitMenu}
                >
                  <div
                    className="group flex items-center gap-0 cursor-pointer"
                    data-gpui-index={native ? view.start + localIdx : undefined}
                    aria-label={native ? commit.summary + " " + commit.shortOid : undefined}
                    style={{
                      height: SWIMLANE_HEIGHT,
                      flexShrink: 0,
                      background: rowBackground,
                      paddingInline: ROW_HORIZONTAL_INSET,
                    }}
                    onClick={() => onCommitSelect?.(commit)}
                    onMouseEnter={(e) => {
                      setHoveredCommitOid(commit.oid);
                      if (onCommitHover) {
                        const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
                        onCommitHover(commit, rect);
                      }
                    }}
                    onMouseLeave={() => {
                      setHoveredCommitOid((current) => (current === commit.oid ? null : current));
                      if (onCommitLeave) {
                        onCommitLeave();
                      }
                    }}
                  >
                    {!native && webCommit(idx)}
                  </div>
                </Dropdown>
              </div>
            );
          })}
        </div>
      </div>
    </div>
  );
}

export default GitGraphRenderer;
