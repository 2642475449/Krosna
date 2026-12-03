export const DEFAULT_SIDEBAR_WIDTH = 248;
export const MIN_SIDEBAR_WIDTH = 220;
export const MAX_SIDEBAR_WIDTH = 600;
export const COLLAPSE_SIDEBAR_THRESHOLD = 140;

export interface SidebarResizeEvaluation {
  width: number;
  shouldCollapse: boolean;
  collapsePending: boolean;
}

export function clampSidebarWidth(width: number | null | undefined): number {
  return Math.min(
    MAX_SIDEBAR_WIDTH,
    Math.max(MIN_SIDEBAR_WIDTH, Math.round(width || DEFAULT_SIDEBAR_WIDTH)),
  );
}

export function evaluateSidebarResize(
  startWidth: number,
  deltaX: number,
): SidebarResizeEvaluation {
  const safeStartWidth = clampSidebarWidth(startWidth);
  const rawWidth = safeStartWidth + deltaX;
  const shouldCollapse = rawWidth <= COLLAPSE_SIDEBAR_THRESHOLD;
  const collapsePending = !shouldCollapse && rawWidth < MIN_SIDEBAR_WIDTH;
  const width = shouldCollapse
    ? safeStartWidth
    : Math.min(MAX_SIDEBAR_WIDTH, Math.max(MIN_SIDEBAR_WIDTH, Math.round(rawWidth)));

  return {
    width,
    shouldCollapse,
    collapsePending,
  };
}
