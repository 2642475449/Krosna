import { useId, useLayoutEffect, useRef, useState } from "react";
import { gitWidgets, type GitWidget } from "@/lib/workspaceGit";
import type { SidebarHover } from "@/lib/workspaceSidebarInput";
import { sidebarSources, SIDEBAR_ROWS_CHANGED, type RowSource } from "@/lib/workspaceRows";
import { useWorkspaceChromeStore } from "@/store/slices/workspaceChrome";

// 每次提交后更新读取函数。数据变化即使不触发 DOM 属性变化也能通知宿主。
export function useWorkspaceRows(source: RowSource | null, container?: React.RefObject<HTMLDivElement | null>) {
  const id = useId();
  const own = useRef<HTMLDivElement>(null);
  const ref = container ?? own;
  const [hover, setHover] = useState<SidebarHover>();
  const interactive = useWorkspaceChromeStore((state) => state.inputs.includes(id));
  const ready = useWorkspaceChromeStore((state) => state.lists.includes(id));
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !("__KROSNA_GPUI__" in window)) return;
    if (source) sidebarSources.set(element, { ...source, id, hover, setHover, action: ready ? source.action : undefined });
    element.dispatchEvent(new Event(SIDEBAR_ROWS_CHANGED, { bubbles: true }));
    return () => { sidebarSources.delete(element); };
  });
  const native = !!source && ready;
  return { ref, native, interactive: native && interactive, hover: native && interactive ? hover : undefined };
}

// 保留原有焦点和事件目标。宿主确认第一帧后再卸下网页内的图标和文字。
export function useGitWidget<T extends HTMLElement = HTMLDivElement>(read: (el: HTMLElement) => GitWidget) {
  const id = useId();
  const ref = useRef<T>(null);
  const native = useWorkspaceChromeStore(state => state.lists.includes(id));
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !("__KROSNA_GPUI__" in window)) return;
    gitWidgets.set(element, { id, read });
    element.dispatchEvent(new Event(SIDEBAR_ROWS_CHANGED, { bubbles: true }));
    return () => { gitWidgets.delete(element); };
  });
  return { ref, native };
}
