import { describe, expect, test } from "vitest";
import {
  COLLAPSE_SIDEBAR_THRESHOLD,
  DEFAULT_SIDEBAR_WIDTH,
  MAX_SIDEBAR_WIDTH,
  MIN_SIDEBAR_WIDTH,
  clampSidebarWidth,
  evaluateSidebarResize,
} from "./sidebarResize";

describe("sidebarResize", () => {
  test("clamps sidebar width within allowed bounds and falls back to default", () => {
    expect(clampSidebarWidth(undefined)).toBe(DEFAULT_SIDEBAR_WIDTH);
    expect(clampSidebarWidth(null)).toBe(DEFAULT_SIDEBAR_WIDTH);
    expect(clampSidebarWidth(0)).toBe(DEFAULT_SIDEBAR_WIDTH);
    expect(clampSidebarWidth(100)).toBe(MIN_SIDEBAR_WIDTH);
    expect(clampSidebarWidth(320.6)).toBe(321);
    expect(clampSidebarWidth(900)).toBe(MAX_SIDEBAR_WIDTH);
  });

  test("resizes normally within min and max bounds", () => {
    expect(evaluateSidebarResize(248, 52)).toEqual({
      width: 300,
      shouldCollapse: false,
      collapsePending: false,
    });

    expect(evaluateSidebarResize(248, -28)).toEqual({
      width: MIN_SIDEBAR_WIDTH,
      shouldCollapse: false,
      collapsePending: false,
    });

    expect(evaluateSidebarResize(500, 300)).toEqual({
      width: MAX_SIDEBAR_WIDTH,
      shouldCollapse: false,
      collapsePending: false,
    });
  });

  test("enters collapse-pending state when dragged narrower than minimum width before threshold", () => {
    const result = evaluateSidebarResize(248, -60);
    expect(result).toEqual({
      width: MIN_SIDEBAR_WIDTH,
      shouldCollapse: false,
      collapsePending: true,
    });
  });

  test("collapses at or below threshold while preserving pre-drag width for reopen", () => {
    const atThreshold = evaluateSidebarResize(300, COLLAPSE_SIDEBAR_THRESHOLD - 300);
    expect(atThreshold).toEqual({
      width: 300,
      shouldCollapse: true,
      collapsePending: false,
    });

    const belowThreshold = evaluateSidebarResize(300, -240);
    expect(belowThreshold).toEqual({
      width: 300,
      shouldCollapse: true,
      collapsePending: false,
    });
  });
});
