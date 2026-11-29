import type { Terminal } from "@xterm/xterm";

/** 仅在应用接管链接手势期间抑制 PTY 鼠标上报，普通 TUI 点击由 xterm 处理。 */
export function installTerminalLinkMouseSuppression(term: Pick<Terminal, "element" | "options">): () => void {
  const element = term.element;
  const document = element?.ownerDocument;
  const window = document?.defaultView;
  const capture = { capture: true };
  let previous: boolean | undefined;
  let generation = 0;
  const restore = () => {
    generation += 1;
    if (previous !== undefined) term.options.mouseEventsRequireAlt = previous;
    previous = undefined;
    document?.removeEventListener("mouseup", queueRestore, capture);
    window?.removeEventListener("blur", restore);
  };
  const queueRestore = () => {
    const request = generation;
    // mouseup 仍需保持抑制；待 xterm 的链接激活和鼠标监听器执行完再恢复。
    queueMicrotask(() => { if (request === generation) restore(); });
  };
  const down = (event: MouseEvent) => {
    restore();
    const screen = element?.querySelector(".xterm-screen");
    // xterm Linkifier 统一为 OSC 8、网页及文件链接维护此状态，随链接失效清除。
    // Alt 保留为将链接位置的鼠标手势直接交给 CLI 的入口。
    if (event.button !== 0 || event.altKey || !screen?.classList.contains("xterm-cursor-pointer")
      || !screen.contains(event.target as Node)) return;
    previous = Boolean(term.options.mouseEventsRequireAlt);
    term.options.mouseEventsRequireAlt = true;
    document?.addEventListener("mouseup", queueRestore, capture);
    window?.addEventListener("blur", restore);
  };
  element?.addEventListener("mousedown", down, capture);
  return () => {
    restore();
    element?.removeEventListener("mousedown", down, capture);
  };
}
