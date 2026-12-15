import { beforeEach, expect, it } from "vitest";
import {
  DEFAULT_GIT_DIFF_VIEW_PREFERENCES,
  normalizeGitDiffViewMode,
  useGitDiffViewStore,
} from "./gitDiffView";

beforeEach(() => {
  useGitDiffViewStore.getState().resetPreferences();
});

it("defaults to folding unchanged regions in side-by-side mode", () => {
  const state = useGitDiffViewStore.getState();
  expect(state.hideUnchangedRegions).toBe(true);
  expect(state.viewMode).toBe("side-by-side");
  expect(state.wordWrap).toBe(false);
  expect(state.ignoreTrimWhitespace).toBe(false);
});

it("toggles all diff review preferences cleanly", () => {
  const store = useGitDiffViewStore.getState();
  store.toggleHideUnchangedRegions();
  store.toggleViewMode();
  store.toggleWordWrap();
  store.toggleIgnoreTrimWhitespace();

  const updated = useGitDiffViewStore.getState();
  expect(updated.hideUnchangedRegions).toBe(false);
  expect(updated.viewMode).toBe("inline");
  expect(updated.wordWrap).toBe(true);
  expect(updated.ignoreTrimWhitespace).toBe(true);

  store.resetPreferences();
  expect(useGitDiffViewStore.getState()).toMatchObject(DEFAULT_GIT_DIFF_VIEW_PREFERENCES);
});

it("normalizes unexpected view mode values back to side-by-side", () => {
  expect(normalizeGitDiffViewMode("inline")).toBe("inline");
  expect(normalizeGitDiffViewMode("side-by-side")).toBe("side-by-side");
  expect(normalizeGitDiffViewMode("compact")).toBe("side-by-side");
  expect(normalizeGitDiffViewMode(undefined)).toBe("side-by-side");
});
