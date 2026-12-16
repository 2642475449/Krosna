import { sidebarSources, type SidebarList } from "./workspaceRows";

export type SidebarPart = "graph" | "git" | "toggle" | "file" | "session" | "title" | "pin" | "archive";
export interface SidebarInput {
  route: number;
  view: number;
  top: number;
  limit: number;
  ack: number;
}
export interface SidebarEvent {
  phase: "scroll" | "hover" | "leave" | "click" | "context" | "drag" | "marquee" | "move" | "drop" | "cancel";
  route: number;
  slot: number;
  part: SidebarPart;
  x: number;
  y: number;
  ctrl: boolean;
  shift: boolean;
  double: boolean;
  view: number;
  top: number;
  serial: number;
}
export interface SidebarHover {
  key: string;
  index: number;
  part: SidebarPart;
}
interface Position { clientX: number; clientY: number }
export interface SidebarDrag {
  move: (event: Position) => void;
  drop: (event: Position) => void;
  cancel: () => void;
}
export type SidebarAction = (index: number, event: SidebarEvent & Position) => SidebarDrag | void;
interface View {
  id: number;
  viewport: HTMLElement;
  ack: number;
}
interface Target {
  route: number;
  element: HTMLElement;
  id: string;
  view: View;
  scale: number;
  first: number;
  keys: string[];
}

// 每个工作台独立编号。路径和会话 ID 仅供本地核对，原生层只收到短期编号。
export class SidebarRouter {
  private serial = 0;
  private views = new WeakMap<HTMLElement, View>();
  private current = new Map<number, Target>();
  private next = new Map<number, Target>();
  private drag?: { route: number; scale: number; handler: SidebarDrag };

  bind(element: HTMLElement, list: SidebarList, first: number, scale: number) {
    const source = sidebarSources.get(element);
    if (!source?.keyAt || !source.action) return;
    const viewport = element.closest<HTMLElement>(".app-project-tree-scroll");
    if (!viewport) return;
    const keys = list.rows.map((_, i) => source.keyAt?.(first + i) ?? "");
    const limit = Math.max(0, Math.round((viewport.scrollHeight - viewport.clientHeight) * scale));
    if (limit > 200_000_000 || keys.some((key) => !key)) return;
    let view = this.views.get(viewport);
    if (!view) {
      view = { id: ++this.serial, viewport, ack: 0 };
      this.views.set(viewport, view);
    }
    const previous = [...this.current.values()].find((target) => target.element === element &&
      target.view === view && target.first === first && target.scale === scale && target.id === source.id &&
      keys.length === target.keys.length && keys.every((key, i) => key === target.keys[i]));
    const route = previous?.route ?? ++this.serial;
    this.next.set(route, { route, element, id: source.id, view, scale, first, keys });
    list.input = {
      route, view: view.id, ack: view.ack, limit,
      top: Math.max(0, Math.min(limit, Math.round(viewport.scrollTop * scale))),
    };
  }

  publish(lists: readonly SidebarList[]) {
    const included = new Set(lists.map((list) => list.input?.route));
    for (const route of this.next.keys()) {
      if (!included.has(route)) this.next.delete(route);
    }
    for (const [route, target] of this.current) {
      if (!this.next.has(route)) sidebarSources.get(target.element)?.setHover?.();
    }
    this.current = this.next;
    this.next = new Map();
    return [...this.current.values()].map((target) => target.id);
  }

  cancel() {
    this.drag?.handler.cancel();
    this.drag = undefined;
  }

  receive(event: SidebarEvent) {
    if (event.phase === "scroll") {
      const target = [...this.current.values()].find(({ view }) => view.id === event.view);
      if (!target || !target.element.isConnected || !Number.isSafeInteger(event.top) ||
          event.top < 0 || !Number.isSafeInteger(event.serial) || event.serial <= target.view.ack) return;
      target.view.ack = event.serial;
      target.view.viewport.scrollTop = event.top / target.scale;
      return;
    }
    if (!Number.isFinite(event.x) || !Number.isFinite(event.y)) return;
    if (event.phase === "move" || event.phase === "drop" || event.phase === "cancel") {
      const drag = this.drag;
      if (!drag || event.route !== drag.route) return;
      if (event.phase !== "move") this.drag = undefined;
      if (event.phase === "cancel") drag.handler.cancel();
      else drag.handler[event.phase]({ clientX: event.x / drag.scale, clientY: event.y / drag.scale });
      return;
    }
    const target = this.current.get(event.route);
    if (!target || !target.element.isConnected) return;
    const source = sidebarSources.get(target.element);
    if (!source || source.id !== target.id) return;
    if (event.phase === "leave") {
      source.setHover?.();
      return;
    }
    const index = target.first + event.slot;
    const key = target.keys[event.slot];
    if (!key || source.keyAt?.(index) !== key) return;
    if (event.phase === "hover") {
      source.setHover?.({ key, index, part: event.part });
      return;
    }
    const clientX = event.x / target.scale;
    const clientY = event.y / target.scale;
    if (event.phase === "context") {
      // AntD 从原触发节点读取菜单坐标和焦点。仅右键菜单走这条兼容路径。
      const row = target.element.querySelector<HTMLElement>('[data-gpui-index="' + index + '"]');
      row?.dispatchEvent(new MouseEvent("contextmenu", { clientX, clientY, button: 2, bubbles: true, cancelable: true }));
      return;
    }
    if (event.phase !== "drag" && event.phase !== "marquee" && event.phase !== "click") return;
    this.cancel();
    const handler = source.action?.(index, { ...event, clientX, clientY });
    if (handler) this.drag = { route: event.route, scale: target.scale, handler };
  }
}
