import { create } from "zustand";
import { persist } from "zustand/middleware";
import {
  DEFAULT_FILE_HISTORY_COMMIT_WIDTH,
  MIN_FILE_HISTORY_COMMIT_WIDTH,
} from "@/lib/gitFileHistory";

export interface GitFileVersionTabMeta {
  tabId: string;
  projectPath: string;
  oid: string;
  shortOid: string;
  filePath: string;
}

interface GitFileHistoryStore {
  commitPaneWidth: number;
  followRenames: boolean;
  fileVersionsByTabId: Record<string, GitFileVersionTabMeta>;
  setCommitPaneWidth: (width: number) => void;
  setFollowRenames: (follow: boolean) => void;
  registerFileVersionMeta: (meta: GitFileVersionTabMeta) => void;
  removeFileVersionMeta: (tabId: string) => void;
}

export function parseFileVersionTabId(
  tabId: string,
): { oid: string; filePath: string; shortOid: string } | null {
  const prefix = "git-file-version:";
  if (!tabId.startsWith(prefix)) return null;
  const rest = tabId.slice(prefix.length);
  const separatorIndex = rest.indexOf(":");
  if (separatorIndex <= 0) return null;
  const oid = rest.slice(0, separatorIndex);
  const filePath = rest.slice(separatorIndex + 1);
  if (!oid || !filePath) return null;
  return { oid, filePath, shortOid: oid.slice(0, 7) };
}

export const useGitFileHistoryStore = create<GitFileHistoryStore>()(
  persist(
    (set) => ({
      commitPaneWidth: DEFAULT_FILE_HISTORY_COMMIT_WIDTH,
      followRenames: true,
      fileVersionsByTabId: {},
      setCommitPaneWidth: (width) =>
        set({
          commitPaneWidth: Number.isFinite(width)
            ? Math.max(MIN_FILE_HISTORY_COMMIT_WIDTH, Math.round(width))
            : DEFAULT_FILE_HISTORY_COMMIT_WIDTH,
        }),
      setFollowRenames: (follow) => set({ followRenames: follow }),
      registerFileVersionMeta: (meta) =>
        set((state) => ({
          fileVersionsByTabId: {
            ...state.fileVersionsByTabId,
            [meta.tabId]: meta,
          },
        })),
      removeFileVersionMeta: (tabId) =>
        set((state) => {
          if (!state.fileVersionsByTabId[tabId]) return state;
          const next = { ...state.fileVersionsByTabId };
          delete next[tabId];
          return { fileVersionsByTabId: next };
        }),
    }),
    {
      name: "krosna:git-file-history:v1",
      partialize: (state) => ({
        commitPaneWidth: state.commitPaneWidth,
        followRenames: state.followRenames,
      }),
    },
  ),
);
