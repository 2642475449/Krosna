import { useLayoutEffect, useMemo, useRef, useState } from "react";
import { createPortal } from "react-dom";
import { App, Dropdown } from "antd";
import { useTranslation } from "react-i18next";
import { invoke } from "@tauri-apps/api/core";
import { gitDiffContent } from "@/lib/api";
import { requestGitStatusRefresh } from "@/lib/gitStatusEvents";
import type { HunkAction, HunkHandler, HunkRange } from "@/lib/nativeDiff";
import { useAppStore } from "@/store";
import type { GitDiffDocumentState as Snapshot } from "@/store/types";

type Selection = { snapshot: Snapshot; range: HunkRange; project: string };
type Menu = Selection & { x: number; y: number };
type Mutation = Exclude<HunkAction, "menu"> | "undo";

function eligible(doc: Snapshot) {
  return doc.hunkActionsAvailable && !doc.revision && !doc.isBinary &&
    (!doc.oldPath || doc.oldPath === doc.path) && doc.changeKind === "modified" &&
    (!doc.contentKind || doc.contentKind === "text") &&
    !/\r(?!\n)/.test(doc.originalContent) && !/\r(?!\n)/.test(doc.modifiedContent);
}

function normalized(path: string) {
  const p = path.replace(/\\/g, "/").replace(/^\/\/\?\//, "");
  return /^[a-z]:\//i.test(p) ? p.toLowerCase() : p;
}

export function copyHunkText(doc: Snapshot, [a, n, b, m]: HunkRange) {
  function lines(text: string, start: number, count: number, prefix: string) {
    if (!count) return "";
    const source = text.split(/\r?\n/);
    const body = source.slice(start, start + count).map(line => prefix + line + "\n").join("");
    return body + (start + count === source.length && !text.endsWith("\n") ? "\\ No newline at end of file\n" : "");
  }
  return "@@ -" + (n ? a + 1 : a) + "," + n + " +" + (m ? b + 1 : b) + "," + m + " @@\n" +
    lines(doc.originalContent, a, n, "-") + lines(doc.modifiedContent, b, m, "+");
}

async function refresh(project: string, snapshot: Snapshot) {
  const diff = await gitDiffContent(project, snapshot.path, snapshot.staged, snapshot.oldPath);
  useAppStore.setState(state => {
    if (state.currentProject?.path !== project || state.gitDiffDocuments[snapshot.tabId] !== snapshot) return state;
    return { gitDiffDocuments: { ...state.gitDiffDocuments, [snapshot.tabId]: { ...snapshot, ...diff } } };
  });
}

export function useDiffHunks(doc: Snapshot | undefined, project: string | undefined, active: boolean) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [menu, setMenu] = useState<Menu>();
  const [undo, setUndo] = useState<Selection>();
  const busy = useRef(false);
  const enabled = useMemo(() => !!doc && eligible(doc), [doc]);
  useLayoutEffect(() => { setMenu(undefined); }, [active, doc, project]);
  useLayoutEffect(() => { setUndo(undefined); }, [project, doc?.tabId, doc?.path]);

  async function apply(action: Mutation, selection: Selection) {
    const { snapshot, range, project: root } = selection;
    const state = useAppStore.getState();
    if (busy.current || !active || !doc || !enabled || root !== state.currentProject?.path ||
        state.gitDiffDocuments[doc.tabId] !== doc || snapshot.path !== doc.path ||
        (action !== "undo" && snapshot !== doc) || doc.staged !== (action === "unstage")) return;
    if (action === "revert" || action === "undo") {
      const target = normalized(root.replace(/[\\/]$/, "") + "/" + doc.path);
      if (Object.values(state.tabsById).some(tab => tab.kind === "file" && tab.dirty &&
        [target, normalized(doc.path)].includes(normalized(tab.resourceId)))) {
        void message.warning(t("diffTools.dirty"));
        return;
      }
    }
    busy.current = true;
    try {
      await invoke("git_apply_diff_range", {
        projectPath: root, filePath: snapshot.path, action, range,
        original: snapshot.originalContent, modified: snapshot.modifiedContent,
      });
      setUndo(action === "revert" ? selection : undefined);
      void message.success(t("diffTools." + action + "Done"));
      requestGitStatusRefresh(root);
      // An index change affects both working-tree and staged comparisons.
      const current = useAppStore.getState();
      if (current.currentProject?.path !== root) return;
      const affected = Object.values(current.gitDiffDocuments).filter(item =>
        !item.revision && item.path === doc.path && (!item.staged || action === "stage" || action === "unstage"));
      const results = await Promise.allSettled(affected.map(item => refresh(root, item)));
      if (results.some(result => result.status === "rejected")) void message.warning(t("sidebar.gitDiffRefreshFailed"));
    } catch (error) {
      void message.error(String(error));
    } finally {
      busy.current = false;
    }
  }

  const onHunk: HunkHandler = (action, range, x, y) => {
    if (!active || !doc || !project || !enabled || busy.current) return;
    const selection = { snapshot: doc, project, range };
    if (action === "menu") setMenu({ ...selection, x, y });
    else void apply(action, selection);
  };
  const canUndo = undo && doc && !doc.staged && undo.project === project && undo.snapshot.path === doc.path;
  const popup = menu && active && menu.snapshot === doc && menu.project === project && createPortal(
    <Dropdown open trigger={["click"]} placement="bottomLeft" onOpenChange={open => { if (!open) setMenu(undefined); }}
      menu={{
        items: [
          ...(doc.staged ? [{ key: "unstage", label: t("diffTools.unstage") }] : [
            { key: "stage", label: t("diffTools.stage") },
            { key: "revert", label: t("diffTools.revert") + "   Ctrl+Alt+Z" },
          ]),
          { key: "copy", label: t("diffTools.copyHunk") },
        ],
        onClick: ({ key }) => {
          setMenu(undefined);
          if (key === "copy") {
            void navigator.clipboard.writeText(copyHunkText(doc, menu.range)).catch(() => message.error(t("common.copyFailed")));
          } else if (key === "revert" || key === "stage" || key === "unstage") void apply(key, menu);
        },
      }}>
      <span style={{ position: "fixed", left: menu.x, top: menu.y, width: 1, height: 1 }} />
    </Dropdown>, document.body);
  return {
    popup,
    props: {
      onRefresh: doc && project && !doc.revision ? () => refresh(project, doc) : undefined,
      onHunk,
      hunkStaged: doc && project && enabled ? doc.staged : undefined,
      onUndo: canUndo ? () => void apply("undo", undo) : undefined,
    },
  };
}
