import { create } from "zustand";
import { createJSONStorage, persist, type StateStorage } from "zustand/middleware";

export type GitDiffViewMode = "side-by-side" | "inline";

export interface GitDiffViewPreferences {
  hideUnchangedRegions: boolean;
  viewMode: GitDiffViewMode;
  wordWrap: boolean;
  ignoreTrimWhitespace: boolean;
}

export interface GitDiffViewStore extends GitDiffViewPreferences {
  setHideUnchangedRegions: (enabled: boolean) => void;
  toggleHideUnchangedRegions: () => void;
  setViewMode: (mode: GitDiffViewMode) => void;
  toggleViewMode: () => void;
  setWordWrap: (enabled: boolean) => void;
  toggleWordWrap: () => void;
  setIgnoreTrimWhitespace: (enabled: boolean) => void;
  toggleIgnoreTrimWhitespace: () => void;
  resetPreferences: () => void;
}

export const DEFAULT_GIT_DIFF_VIEW_PREFERENCES: GitDiffViewPreferences = {
  hideUnchangedRegions: false,
  viewMode: "side-by-side",
  wordWrap: false,
  ignoreTrimWhitespace: false,
};

export function normalizeGitDiffViewMode(value: unknown): GitDiffViewMode {
  return value === "inline" ? "inline" : "side-by-side";
}

const memoryStorage: StateStorage = {
  getItem: () => null,
  setItem: () => {},
  removeItem: () => {},
};

function resolveDiffViewStorage(): StateStorage {
  if (typeof window !== "undefined" && window.localStorage) {
    return window.localStorage;
  }
  return memoryStorage;
}

export const useGitDiffViewStore = create<GitDiffViewStore>()(
  persist(
    (set) => ({
      ...DEFAULT_GIT_DIFF_VIEW_PREFERENCES,
      setHideUnchangedRegions: (enabled) => set({ hideUnchangedRegions: Boolean(enabled) }),
      toggleHideUnchangedRegions: () =>
        set((state) => ({ hideUnchangedRegions: !state.hideUnchangedRegions })),
      setViewMode: (mode) => set({ viewMode: normalizeGitDiffViewMode(mode) }),
      toggleViewMode: () =>
        set((state) => ({
          viewMode: state.viewMode === "side-by-side" ? "inline" : "side-by-side",
        })),
      setWordWrap: (enabled) => set({ wordWrap: Boolean(enabled) }),
      toggleWordWrap: () => set((state) => ({ wordWrap: !state.wordWrap })),
      setIgnoreTrimWhitespace: (enabled) => set({ ignoreTrimWhitespace: Boolean(enabled) }),
      toggleIgnoreTrimWhitespace: () =>
        set((state) => ({ ignoreTrimWhitespace: !state.ignoreTrimWhitespace })),
      resetPreferences: () => set({ ...DEFAULT_GIT_DIFF_VIEW_PREFERENCES }),
    }),
    {
      name: "krosna-git-diff-view-v1",
      storage: createJSONStorage(resolveDiffViewStorage),
      partialize: (state) => ({
        hideUnchangedRegions: state.hideUnchangedRegions,
        viewMode: state.viewMode,
        wordWrap: state.wordWrap,
        ignoreTrimWhitespace: state.ignoreTrimWhitespace,
      }),
    },
  ),
);
