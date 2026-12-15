import { useState } from "react";
import { App, Dropdown, type MenuProps } from "antd";
import { DownOutlined, EllipsisOutlined, FileSearchOutlined, FolderOpenOutlined, ReloadOutlined } from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store";

interface Props {
  path?: string;
  split: boolean;
  wrap: boolean;
  collapse: boolean;
  ignoreTrim: boolean;
  onIgnoreTrim: () => void;
  onSplit: () => void;
  onWrap: () => void;
  onCollapse: () => void;
  onFind: () => void;
  onRefresh?: () => Promise<void>;
  onOpenFile?: () => void;
}

const button = "size-6 shrink-0 cursor-pointer items-center justify-center rounded-[var(--cs-radius-control)] text-sm hover:bg-[var(--cs-bg-hover)] hover:text-[var(--cs-text-primary)] focus-visible:outline-2 focus-visible:outline-[var(--cs-focus-ring)] aria-pressed:bg-[var(--cs-bg-active)] aria-pressed:text-[var(--cs-primary)] disabled:cursor-default disabled:opacity-50";

export function DiffTools(props: Props) {
  const { t } = useTranslation();
  const { message } = App.useApp();
  const [busy, setBusy] = useState(false);
  const [menu, setMenu] = useState<"more" | "git" | null>(null);
  const shown = useAppStore(s => s.activeSidebarSection === "git" && !s.sidebarCollapsed && s.sidebarGitGraphCollapsed);
  const { path, split, wrap, collapse, onRefresh, onOpenFile } = props;

  async function refresh() {
    if (busy || !onRefresh) return;
    setBusy(true);
    try { await onRefresh(); }
    catch (error) { void message.error(t("diffTools.failed") + " " + String(error)); }
    finally { setBusy(false); }
  }

  function toggleFiles() {
    const store = useAppStore.getState();
    if (!shown) {
      if (!store.sidebarGitGraphCollapsed) store.toggleGitGraphCollapsed();
      store.setActiveSidebarSection("git");
    }
    store.setSidebarCollapsed(shown);
  }

  const tools = [
    { key: "find", label: t("diffTools.find"), run: props.onFind, icon: <FileSearchOutlined /> },
    ...(onRefresh ? [{ key: "refresh", label: t("diffTools.refresh"), run: refresh, icon: <ReloadOutlined spin={busy} /> }] : []),
    { key: "wrap", label: t("diffTools.wrap"), active: wrap, run: props.onWrap,
      icon: <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round">
        <path d="M2 3h12M2 7h9a2.5 2.5 0 0 1 0 5H8m2-2-2 2 2 2M2 12h3" />
      </svg> },
    { key: "collapse", label: t("diffTools.collapse"), active: collapse, run: props.onCollapse,
      icon: <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round">
        <path d="M2 8h12M8 1v5m-2-2 2 2 2-2M8 15v-5m-2 2 2-2 2 2" />
      </svg> },
    { key: "layout", label: split ? t("diffTools.unified") : t("diffTools.split"), run: props.onSplit,
      icon: <svg width="16" height="16" viewBox="0 0 16 16" fill="none">
        <rect x="1.5" y="2" width="13" height="12" rx="2" stroke="currentColor" />
        <g transform={split ? "rotate(-90 8 8)" : undefined}>
          <rect x="3" y="4" width="10" height="3" rx=".7" fill="var(--cs-danger)" opacity=".65" />
          <rect x="3" y="9" width="10" height="3" rx=".7" fill="var(--cs-success)" opacity=".75" />
        </g>
      </svg> },
  ];
  const git: MenuProps["items"] = [
    ...(onOpenFile ? [{ key: "file", label: t("sidebar.gitContextOpenFile"), onClick: onOpenFile }] : []),
    ...(path ? [{ key: "history", label: t("sidebar.gitFileHistory"), onClick: () => useAppStore.getState().openGitFileHistoryTab(path) }] : []),
    { key: "files", label: t("diffTools.files"), onClick: toggleFiles },
  ];
  const more: MenuProps["items"] = [
    ...tools.map(tool => ({ key: tool.key, label: tool.label, icon: tool.icon, disabled: busy && tool.key === "refresh", onClick: tool.run })),
    { key: "trim", label: t("sidebar.gitDiffIgnoreWhitespace"), onClick: props.onIgnoreTrim },
    { type: "divider" }, ...git,
    ...(path ? [{ key: "copy", label: t("diffTools.copy"), onClick: async () => {
      try { await navigator.clipboard.writeText(path); }
      catch { void message.error(t("common.copyFailed")); }
    } }] : []),
  ];
  function dropdown(key: "more" | "git", items: MenuProps["items"]) {
    const label = key === "git" ? "Git" : t("diffTools.more");
    return (
      <Dropdown trigger={["click"]} placement="bottomRight" open={menu === key}
        onOpenChange={open => setMenu(open ? key : null)}
        menu={{ items, selectedKeys: [props.ignoreTrim ? "trim" : "", wrap ? "wrap" : "", collapse ? "collapse" : "", shown ? "files" : ""],
          onClick: () => setMenu(null) }}>
        <button type="button" title={label} aria-label={label} aria-haspopup="menu" aria-expanded={menu === key}
          className={button + (key === "git" ? " hidden !w-auto gap-1 border border-[var(--cs-border-sidebar)] px-2 !text-xs @[1020px]:inline-flex" : " inline-flex")}>
          {key === "git" ? <>Git <DownOutlined style={{ fontSize: 9 }} /></> : <EllipsisOutlined />}
        </button>
      </Dropdown>
    );
  }

  return (
    <>
      <span aria-hidden className="mx-1 h-4 w-px bg-[var(--cs-border-sidebar)]" />
      {dropdown("more", more)}
      {tools.map(tool => (
        <button key={tool.key} type="button" aria-label={tool.label} title={tool.label}
          aria-pressed={"active" in tool ? tool.active : undefined} disabled={tool.key === "refresh" && busy}
          className={button + " hidden @[1020px]:inline-flex"} onClick={tool.run}>
          {tool.icon}
        </button>
      ))}
      {dropdown("git", git)}
      <button type="button" title={t("diffTools.files")} aria-label={t("diffTools.files")} aria-pressed={shown}
        className={button + " hidden @[1020px]:inline-flex"} onClick={toggleFiles}>
        <FolderOpenOutlined />
      </button>
    </>
  );
}
