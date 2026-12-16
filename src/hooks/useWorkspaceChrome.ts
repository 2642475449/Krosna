import { useEffect, useRef } from "react";
import { collectScene } from "@/lib/workspaceScene";
import { SIDEBAR_ROWS_CHANGED, type SidebarCapture } from "@/lib/workspaceRows";
import { SidebarRouter } from "@/lib/workspaceSidebarInput";
import { chromeColor } from "@/lib/workspaceColor";
import { acceptsWorkspaceControls, activateWorkspaceControl, workspacePet, workspaceTheme } from "@/lib/workspaceControls";
import { connectWorkspaceTerminals } from "@/lib/workspaceTerminalSync";
import { workspaceViewport, type ClientSize } from "@/lib/workspaceViewport";
import { useAppStore } from "@/store";
import { useWorkspaceChromeStore } from "@/store/slices/workspaceChrome";
import {
  onWorkspaceClientSize, onWorkspaceSidebarInput, onWorkspaceControl, onWorkspacePresented, reportWorkspaceRender, syncWorkspaceChrome,
  type WorkspaceControl, type WorkspaceControls, type WorkspaceRegion, type WorkspaceRegionKind,
} from "@/lib/api";

export function chromeRect(rect: Pick<DOMRect, "left" | "right" | "top" | "bottom">, scale: number,
  client?: ClientSize): WorkspaceRegion["rect"] {
  const left = Math.round(rect.left * scale);
  const top = Math.round(rect.top * scale);
  const edge = (css: number, physical?: number) =>
    physical !== undefined && Math.abs(css - physical / scale) <= 0.51 ? physical : Math.round(css * scale);
  return [left, top, edge(rect.right, client?.width) - left, edge(rect.bottom, client?.height) - top];
}

const roots = [
  [".app-titlebar", "Title"],
  [".app-statusbar", "Status"],
  [".app-sidebar-rail", "Rail"],
  [".app-sidebar-frame", "Sidebar"],
  [".app-tabbar, .app-settings-topbar", "Tabs"],
  ["[data-file-document-toolbar]", "EditorToolbar"],
  ["[data-diff-toolbar]", "DiffToolbar"],
] as const;
const selector = roots.map(([name]) => name).join(",");

const floats = [
  ".app-git-graph-hover-card", ".xterm-hover", ".xterm-decoration", ".app-terminal-link-dialog",
  ".ant-popover", ".ant-tooltip", ".ant-dropdown", ".ant-select-dropdown", ".ant-message-notice",
  ".ant-notification-notice", "[role=dialog]", ".ant-drawer", ".ant-modal-root", ".ant-menu-submenu-popup",
].join(",");

export function intersects(rect: DOMRect, popup: DOMRect): boolean {
  return popup.width > 0 && popup.height > 0 && rect.left < popup.right && rect.right > popup.left &&
    rect.top < popup.bottom && rect.bottom > popup.top;
}

function readRegion(root: HTMLElement, kind: WorkspaceRegionKind, scale: number, width: number, height: number,
  rect: WorkspaceRegion["rect"], native: boolean, listIds: string[], router?: SidebarRouter): WorkspaceRegion | undefined {
  const [x, y, w, h] = rect;
  if (w < 1 || h < 1 || x < 0 || y < 0 || x + w > width || y + h > height ||
      // 文件树通过 aria-activedescendant 标明活动项，焦点框由 GPUI 随该行绘制。
      root.querySelector("[data-gpui-web],input:focus,textarea:focus,[contenteditable=true]:focus,:focus-visible:not(.app-project-tree-scroll[role=tree][aria-activedescendant])")) return;
  const style = getComputedStyle(root);
  const content = kind === "Tabs" || kind === "EditorToolbar" || kind === "DiffToolbar";
  const bg = chromeColor(style.getPropertyValue(content ? "--cs-bg-content" : "--cs-bg-app"));
  if (bg === undefined || style.visibility === "hidden") return;
  const sidebar: SidebarCapture | undefined = kind === "Sidebar" || kind === "Tabs" ? { ids: [], lists: [], router } : undefined;
  const items = collectScene(root, scale, native, sidebar);
  if (sidebar) listIds.push(...sidebar.ids);
  items.unshift({ rect, clip: rect, color: bg * 256 + 255, font: 0, radius: 0, weight: 400,
    italic: false, text: "", icon: "" });
  return { kind, rect, items, lists: sidebar?.lists, widgets: sidebar?.widgets };
}

export function useWorkspaceChrome(isMaximized: boolean) {
  const maximized = useRef(isMaximized);
  const refresh = useRef<(() => void) | null>(null);
  useEffect(() => {
    maximized.current = isMaximized;
    refresh.current?.();
  }, [isMaximized]);

  useEffect(() => {
    if (!("__KROSNA_GPUI__" in window)) return;
    const root = document.querySelector<HTMLElement>(".app-shell");
    const reported = new Set<string>();
    function report(stage: string, error?: unknown) {
      if (reported.has(stage)) return;
      reported.add(stage);
      const detail = error instanceof Error ? error.name : Array.isArray(error) || typeof error === "number" ? String(error) : "";
      void reportWorkspaceRender(stage + " " + detail).catch(console.warn);
    }
    if (!root) { report("missing-shell"); return; }
    const shell = root;
    const stop = new AbortController();
    const { signal } = stop;
    let client: ClientSize | undefined;
    const measure = (scale: number) => workspaceViewport(scale, client);
    const updateTerminals = connectWorkspaceTerminals(shell, signal, measure);
    let pending = 0;
    let retry = 0;
    let attempts = 0;
    let generation = 0;
    let last = "";
    const painted = new Set<HTMLElement>();
    let requested: HTMLElement[] = [];
    let requestedLists: string[] = [];
    let requestedInputs: string[] = [];
    const sidebar = new SidebarRouter();
    let ready = false;
    let controlsFailed = false;
    let petConfig = useAppStore.getState().pixelPetConfig;
    let petIcon = workspacePet(petConfig, useAppStore.getState().pixelPetVisible);
    let requestedControls: WorkspaceControls | null = null;
    let hover: WorkspaceControl | null = null;
    let delay = 0;
    const clearHover = () => {
      clearTimeout(delay);
      hover = null;
      useWorkspaceChromeStore.getState().setTooltip(null);
    };
    const cleanups: (() => void)[] = [];
    const reset = (keep: HTMLElement[] = []) => {
      if (!keep.length) {
        clearHover();
        useWorkspaceChromeStore.getState().setPresented(null);
        sidebar.publish([]);
        useWorkspaceChromeStore.getState().setLists([]);
      }
      for (const node of painted) {
        if (!keep.includes(node)) {
          node.removeAttribute("data-native-paint");
          painted.delete(node);
        }
      }
    };
    const schedule = () => {
      if (ready && !signal.aborted && !pending) pending = requestAnimationFrame(draw);
    };
    refresh.current = schedule;
    shell.addEventListener(SIDEBAR_ROWS_CHANGED, schedule, { signal });
    cleanups.push(useAppStore.subscribe((next, prev) => {
      if (next.activeSidebarSection !== prev.activeSidebarSection || next.gitChangeCount !== prev.gitChangeCount ||
          next.pixelPetConfig !== prev.pixelPetConfig || next.pixelPetVisible !== prev.pixelPetVisible) schedule();
    }));
    const sizing = new ResizeObserver(schedule);
    const observed = new Set<Element>();
    function draw() {
      pending = 0;
      if (signal.aborted) return;
      const scale = devicePixelRatio;
      const viewport = measure(scale);
      const { width, height } = viewport;
      if (!width || !height) return;
      const regions: WorkspaceRegion[] = [];
      let controls: WorkspaceControls | null = null;
      const blocked = !viewport.synced || document.hidden || Array.from(
        document.querySelectorAll(".ant-modal-mask, .ant-drawer-mask, [role=dialog][aria-modal=true]"),
      ).some((node) => node.getClientRects().length && getComputedStyle(node).visibility !== "hidden");
      for (const element of observed) {
        if (!element.isConnected) {
          sizing.unobserve(element);
          observed.delete(element);
        }
      }
      const next: HTMLElement[] = [];
      const listIds: string[] = [];
      if (blocked) updateTerminals(true, []);
      if (!blocked) {
        const floating = Array.from(document.querySelectorAll<HTMLElement>(floats))
          .filter((node) => node.getClientRects().length && getComputedStyle(node).visibility !== "hidden");
        const popups = floating.map((node) => node.getBoundingClientRect());
        updateTerminals(false, popups);
        // 菜单需要收到浏览器的外部点击。悬浮提示不拦截原生控件。
        const dismissable = floating.some((node) => node.matches(".ant-popover,.ant-dropdown,.ant-select-dropdown,.ant-menu-submenu-popup"));
        const style = getComputedStyle(shell);
        const theme = !dismissable && !controlsFailed ? workspaceTheme((key) => style.getPropertyValue(key)) : undefined;
        const state = useAppStore.getState();
        if (theme) controls = { scaleMilli: Math.round(scale * 1000), theme };
        if (state.pixelPetConfig !== petConfig || (petIcon && state.pixelPetVisible !== petIcon.visible)) {
          petConfig = state.pixelPetConfig;
          petIcon = workspacePet(petConfig, state.pixelPetVisible);
        }
        const displayed = useWorkspaceChromeStore.getState();
        for (const [name, kind] of roots) {
          for (const element of shell.querySelectorAll<HTMLElement>(name)) {
            if (!observed.has(element)) { observed.add(element); sizing.observe(element); }
            try {
              const bounds = element.getBoundingClientRect();
              if (popups.some((popup) => intersects(bounds, popup))) continue;
              const rect = chromeRect(bounds, scale, viewport);
              const fixed = controls && acceptsWorkspaceControls(kind, rect, width, height, scale);
              const native = !!fixed && (kind !== "Status" || !!petIcon);
              // 图标还未挂回时不采集空白按钮。恢复后由原有的变更监听重新采集。
              if (!native && ((kind === "Title" && displayed.title) || (kind === "Rail" && displayed.rail) ||
                  (kind === "Status" && displayed.pet))) continue;
              const region = readRegion(element, kind, scale, width, height, rect, native, listIds, controls ? sidebar : undefined);
              if (!region) continue;
              if (native && controls) {
                if (kind === "Title") controls.maximized = maximized.current;
                if (kind === "Rail") controls.rail = {
                  active: state.activeSidebarSection,
                  changes: Math.min(100, Math.max(0, Math.trunc(state.gitChangeCount))),
                };
                if (kind === "Status") controls.pet = petIcon;
              }
              regions.push(region);
              next.push(element);
            } catch (error) {
              report("collect-" + kind, error);
            }
          }
        }
      }
      if (controls && controls.maximized === undefined && !controls.rail && !controls.pet) controls = null;
      const inputs = sidebar.publish(regions.flatMap((region) => region.lists ?? []));
      const key = JSON.stringify([width, height, regions, controls, listIds]);
      if (key === last && requested.length === next.length && requested.every((node, i) => node === next[i])) return;
      last = key;
      requested = next;
      requestedControls = controls;
      requestedLists = listIds;
      requestedInputs = inputs;
      useWorkspaceChromeStore.getState().setLists(requestedLists, true, requestedInputs);
      if (hover && !(hover === "pet" ? controls?.pet : controls?.rail)) clearHover();
      useWorkspaceChromeStore.getState().setPresented(controls, true);
      reset(next);
      const id = ++generation;
      report("submit", [id, width, height, ...regions.map((r) => r.kind + ":" + r.items.length)]);
      void syncWorkspaceChrome(width, height, controls, id, regions).then((mounted) => {
        if (signal.aborted || generation !== id) return;
        if (mounted) { attempts = 0; return; }
        reset();
        if (++attempts <= 40) {
          last = "";
          retry = window.setTimeout(schedule, 150);
        }
      }).catch((error) => {
        if (signal.aborted || generation !== id) return;
        reset();
        if (controls) {
          controlsFailed = true;
          schedule();
        }
        last = "";
        report("publish", error); console.warn("GPUI chrome", error);
      });
    }
    const bind = (off: () => void) => {
      if (signal.aborted) off();
      else cleanups.push(off);
    };
    void Promise.all([
      onWorkspaceClientSize((size) => {
        if (signal.aborted || (client?.width === size.width && client.height === size.height)) return;
        client = size;
        reset();
        controlsFailed = false;
        last = "";
        schedule();
      }).then(bind),
      onWorkspaceSidebarInput((event) => {
        if (!signal.aborted) sidebar.receive(event);
      }).then(bind),
      onWorkspaceControl((event) => {
        if (signal.aborted) return;
        if (event.phase === "fallback") {
          controlsFailed = true;
          requestedControls = null;
          last = "";
          reset();
          schedule();
          return;
        }
        const { action, phase } = event;
        const { rail, pet, setTooltip } = useWorkspaceChromeStore.getState();
        if (phase === "leave") {
          if (hover === action) clearHover();
          return;
        }
        if (phase === "click") {
          clearHover();
          if (requestedControls && (action === "pet" ? requestedControls.pet : requestedControls.rail)) {
            activateWorkspaceControl(useAppStore.getState(), action);
          }
          return;
        }
        if (phase === "enter" && (action === "pet" ? pet : rail)) {
          clearHover();
          hover = action;
          delay = window.setTimeout(() => {
            if (hover === action && !signal.aborted) setTooltip(action);
          }, action === "pet" ? 100 : 400);
        }
      }).then(bind),
      onWorkspacePresented((id) => {
        if (signal.aborted || id !== generation || !last) return;
        report("presented", id);
        useWorkspaceChromeStore.getState().setPresented(requestedControls);
        useWorkspaceChromeStore.getState().setLists(requestedLists, false, requestedInputs);
        for (const node of requested) {
          if (!painted.has(node)) {
            node.setAttribute("data-native-paint", "");
            painted.add(node);
          }
        }
      }).then(bind),
    ]).then(() => { ready = true; report("ready"); schedule(); }).catch((error) => report("controls", error));

    const observer = new MutationObserver((changes) => {
      if (changes.some(({ target, type, removedNodes }) => {
        const node = target instanceof Element ? target : target.parentElement;
        return node === document.documentElement || node === document.body || node === shell ||
          node?.closest(selector + "," + floats) ||
          (type === "childList" && (node?.querySelector(selector + "," + floats) ||
            Array.from(removedNodes).some((child) => child instanceof Element &&
              (child.matches(floats + ",[data-voice-trigger]") || child.querySelector(floats)))));
      })) schedule();
    });
    observer.observe(document.documentElement, {
      childList: true, characterData: true, subtree: true, attributes: true,
      attributeFilter: ["data-theme", "data-maximized", "class", "style", "aria-pressed", "data-active", "data-state", "data-open", "data-collapsed", "src", "d"],
    });
    const update = (event: Event) => {
      if (event.target instanceof Element && event.target.closest(selector + "," + floats)) schedule();
    };
    for (const type of ["pointerover","pointerout","pointerdown","pointerup","scroll","load","transitionend","animationend","animationstart","transitionstart"]) {
      document.addEventListener(type, update, { capture: true, signal });
    }
    for (const type of ["focusin","focusout","visibilitychange"]) document.addEventListener(type, schedule, { signal });
    window.addEventListener("blur", () => { clearHover(); sidebar.cancel(); }, { signal });
    document.addEventListener("pointerover", clearHover, { signal, capture: true });
    window.addEventListener("resize", () => { reset(); controlsFailed = false; last = ""; schedule(); }, { signal });
    return () => {
      stop.abort();
      sidebar.cancel();
      refresh.current = null;
      observer.disconnect();
      sizing.disconnect();
      cancelAnimationFrame(pending);
      clearTimeout(retry);
      cleanups.forEach((off) => off());
      reset();
      if (generation) void syncWorkspaceChrome(1, 1, null, ++generation, []).catch((error) => console.warn("GPUI reset", error));
    };
  }, []);
}
