import { create } from "zustand";
import { persist } from "zustand/middleware";

export interface GitFileVersionTabMeta {
  tabId: string;
  projectPath: string;
  oid: string;
  shortOid: string;
  filePath: string;
}

interface GitFileHistoryStore {
  branchPaneCollapsed: boolean;
  followRenames: boolean;
  fileVersionsByTabId: Record<string, GitFileVersionTabMeta>;
  setBranchPaneCollapsed: (collapsed: boolean) => void;
  toggleBranchPaneCollapsed: () => void;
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
      branchPaneCollapsed: false,
      followRenames: true,
      fileVersionsByTabId: {},
      setBranchPaneCollapsed: (collapsed) => set({ branchPaneCollapsed: collapsed }),
      toggleBranchPaneCollapsed: () =>
        set((state) => ({ branchPaneCollapsed: !state.branchPaneCollapsed })),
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
        branchPaneCollapsed: state.branchPaneCollapsed,
        followRenames: state.followRenames,
      }),
    },
  ),
);
