import { Prec, type Extension, type Text } from "@codemirror/state";
import { EditorView, keymap, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { getChunks, getOriginalDoc, mergeViewSiblings, type Chunk } from "@codemirror/merge";

type Side = "a" | "b" | "unified";
type Action = "stage" | "unstage" | "revert" | "menu";
type LineRange = [number, number, number, number];
type Run = (action: Action, range: LineRange, x: number, y: number) => void;

// CM chunks end one unit past their final line, possibly beyond EOF. A
// trailing newline terminates the last Git line, it doesn't create another.
function lines(doc: Text, from: number, to: number): [number, number] {
  const start = doc.lineAt(Math.min(from, doc.length)).number - 1;
  if (from >= to || from >= doc.length) return [start, 0];
  return [start, doc.lineAt(Math.min(to, doc.length) - 1).number - start];
}

function rangeFor(view: EditorView, side: Side, chunk: Chunk): LineRange | null {
  const pair = side === "unified" ? null : mergeViewSiblings(view);
  if (!pair && side !== "unified") return null;
  const a = pair ? pair.a.state.doc : getOriginalDoc(view.state);
  const b = pair ? pair.b.state.doc : view.state.doc;
  return [...lines(a, chunk.fromA, chunk.toA), ...lines(b, chunk.fromB, chunk.toB)];
}

function chunkAt(view: EditorView, side: Side, pos: number, spacer = false) {
  const chunks = getChunks(view.state)?.chunks;
  if (!chunks?.length) return;
  const from = side === "a" ? "fromA" : "fromB";
  const to = side === "a" ? "toA" : "toB";
  let low = 0, high = chunks.length;
  while (low < high) {
    const mid = (low + high) >>> 1;
    if (chunks[mid][from] <= pos) low = mid + 1;
    else high = mid;
  }
  const found = chunks[low - 1];
  if (!found) return;
  // Spacers may also be inserted for unrelated wrapping or panel alignment.
  if (spacer) return Math.min(found[to], view.state.doc.length) === pos ? found : undefined;
  if (pos < found[to] || pos === found[from]) return found;
}

const icons: Record<Action, string> = {
  stage: "M3 8h10M8 3v10",
  unstage: "M3 8h10",
  revert: "M3 3l5 5-5 5M9 3l5 5-5 5",
  menu: "M3 8h.1M8 8h.1M13 8h.1",
};

function control(action: Action, label: string) {
  const button = document.createElement("button");
  button.type = "button";
  button.dataset.action = action;
  button.title = label + (action === "revert" ? " (Ctrl+Alt+Z)" : "");
  button.setAttribute("aria-label", label);
  if (action === "revert") button.setAttribute("aria-keyshortcuts", "Control+Alt+Z");
  const svg = document.createElementNS("http://www.w3.org/2000/svg", "svg");
  svg.setAttribute("viewBox", "0 0 16 16");
  svg.setAttribute("aria-hidden", "true");
  const path = document.createElementNS(svg.namespaceURI, "path");
  path.setAttribute("d", icons[action]);
  path.setAttribute("stroke-width", action === "menu" ? "2.8" : "1.8");
  svg.append(path);
  button.append(svg);
  return button;
}

const theme = EditorView.theme({
  ".cm-hunk-controls": {
    position: "absolute", display: "flex", zIndex: "201", alignItems: "stretch",
    background: "var(--cs-bg-card-solid)", color: "var(--cs-text-secondary)", userSelect: "none",
  },
  ".cm-hunk-controls button": {
    display: "grid", placeItems: "center", border: "none", borderRadius: "3px",
    background: "transparent", color: "inherit", padding: "0", flex: "1", minWidth: "0", cursor: "pointer",
  },
  ".cm-hunk-controls svg": {
    width: "13px", height: "13px", fill: "none", stroke: "currentColor",
    strokeLinecap: "round", strokeLinejoin: "round",
  },
  ".cm-hunk-controls button[data-action=stage]": { color: "var(--cs-success)" },
  ".cm-hunk-controls button[data-action=revert]": { color: "var(--cs-danger)" },
  ".cm-hunk-controls button:hover": { background: "var(--cs-bg-hover)" },
  ".cm-hunk-controls button:focus-visible": { outline: "2px solid var(--cs-primary)", outlineOffset: "-2px" },
});

export function diffHunkControls(
  staged: boolean, side: Side, run: Run, t: (key: string) => string,
): Extension {
  const primary = staged ? "unstage" : "stage";
  const plugin = ViewPlugin.define(view => {
    const scroller = view.scrollDOM;
    const outer = view.dom.closest(".cm-mergeView");
    const overlay = document.createElement("div");
    overlay.className = "cm-hunk-controls";
    overlay.setAttribute("role", "group");
    overlay.setAttribute("aria-label", t("diffTools.menu"));
    let active: Chunk | undefined;
    const hide = () => {
      active = undefined;
      overlay.remove();
    };
    function invoke(action: Action, chunk: Chunk, x: number, y: number) {
      const range = rangeFor(view, side, chunk);
      hide();
      if (range) run(action, range, x, y);
    }
    const actions: Action[] = staged ? [primary, "menu"] : ["revert", primary, "menu"];
    for (const action of actions) {
      const button = control(action, t("diffTools." + action));
      button.onmousedown = event => event.preventDefault();
      button.onclick = event => {
        if (!active) return;
        event.stopPropagation();
        const rect = button.getBoundingClientRect();
        invoke(action, active, event.clientX || rect.left, event.clientY || rect.bottom);
      };
      overlay.append(button);
    }

    function hit(event: MouseEvent) {
      if (!(event.target instanceof Element)) return;
      if (overlay.contains(event.target)) return active;
      const line = event.target.closest(".cm-changedLine, .cm-deletedChunk, .cm-mergeSpacer");
      if (line) return chunkAt(view, side, view.posAtDOM(line), line.classList.contains("cm-mergeSpacer"));
      if (!event.target.closest(".cm-gutters")) return;
      const block = view.elementAtHeight(event.clientY - view.documentTop);
      if (event.clientY < view.documentTop + block.top || event.clientY >= view.documentTop + block.bottom) return;
      const chunk = chunkAt(view, side, block.from);
      if (chunk && (side === "a" ? chunk.fromA === chunk.toA : chunk.fromB === chunk.toB)
        && !event.target.closest(".cm-deletedLineGutter")) return;
      return chunk;
    }

    function hover(event: MouseEvent) {
      if (overlay.contains(event.target as Node)) return;
      const chunk = !event.buttons && hit(event);
      const gutter = chunk && scroller.querySelector<HTMLElement>(".cm-gutters-before");
      if (!chunk || !gutter) return hide();
      const row = (event.target as Element).closest(".cm-line, .cm-deletedLine, .cm-mergeSpacer, .cm-gutterElement");
      const rect = row?.getBoundingClientRect();
      const box = scroller.getBoundingClientRect();
      const height = view.defaultLineHeight;
      const offset = rect ? Math.max(0, Math.floor((event.clientY - rect.top) / height)) : 0;
      const top = rect ? rect.top + offset * height : event.clientY - height / 2;
      active = chunk;
      overlay.style.top = top - box.top + scroller.scrollTop + "px";
      overlay.style.left = scroller.scrollLeft + "px";
      overlay.style.width = gutter.offsetWidth + "px";
      overlay.style.height = height + "px";
      if (!overlay.parentNode) scroller.append(overlay);
    }

    function menu(event: MouseEvent) {
      const chunk = hit(event);
      if (!chunk) return;
      event.preventDefault();
      event.stopPropagation();
      invoke("menu", chunk, event.clientX, event.clientY);
    }
    const events = new AbortController();
    const { signal } = events;
    scroller.addEventListener("keydown", event => {
      if (event.repeat && event.ctrlKey && event.altKey && event.key.toLowerCase() === "z") {
        event.preventDefault();
        event.stopPropagation();
      }
    }, { capture: true, signal });
    scroller.addEventListener("mousemove", hover, { signal });
    scroller.addEventListener("mouseleave", hide, { signal });
    scroller.addEventListener("scroll", hide, { signal });
    outer?.addEventListener("scroll", hide, { signal });
    scroller.addEventListener("contextmenu", menu, { capture: true, signal });
    return {
      update(update: ViewUpdate) {
        if (update.docChanged || update.geometryChanged || update.viewportChanged ||
          getChunks(update.state)?.chunks !== getChunks(update.startState)?.chunks) hide();
      },
      destroy() {
        events.abort();
        hide();
      },
    };
  });

  return [theme, plugin, staged ? [] : Prec.highest(keymap.of([{
    key: "Ctrl-Alt-z",
    run(view) {
      const pos = view.state.selection.main.head;
      const chunk = chunkAt(view, side, pos);
      const range = chunk && rangeFor(view, side, chunk);
      if (!range) return false;
      const rect = view.coordsAtPos(pos) ?? view.scrollDOM.getBoundingClientRect();
      run("revert", range, rect.left, rect.bottom);
      return true;
    },
  }]))];
}
