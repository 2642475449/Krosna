import { highlightingFor, syntaxTree } from "@codemirror/language";
import { EditorView, ViewPlugin, type ViewUpdate } from "@codemirror/view";
import { highlightTree } from "@lezer/highlight";

const headers = new Set([
  "ClassDeclaration", "ClassDefinition", "InterfaceDeclaration", "EnumDeclaration",
  "RecordDeclaration", "ConstructorDeclaration", "MethodDeclaration", "MethodDefinition",
  "FunctionDeclaration", "FunctionDefinition", "FunctionExpression", "ArrowFunction",
  "FunctionItem", "TraitItem", "ImplItem", "StructItem", "EnumItem", "ModItem",
  "NamespaceDefinition", "NamespaceDeclaration", "StructSpecifier", "ClassSpecifier",
  "TypeDeclaration", "Element", "JSXElement", "RuleSet",
]);

interface Header {
  from: number;
  to: number;
  number: number;
  shift: number;
}

// Probe only the rows a header would cover. In a merge those rows can contain
// spacer/deletion widgets, so always use CodeMirror's measured block geometry.
export function stickyHeaders(view: EditorView, top: number, height: number, limit: number) {
  const tree = syntaxTree(view.state);
  const rows: Header[] = [];
  if (top <= 0 || !tree.length || height <= 0) return rows;
  const doc = view.state.doc;
  for (let level = 0; level < Math.min(3, limit); level++) {
    const y = top + level * height;
    const block = view.lineBlockAtHeight(y);
    if (y >= block.bottom) break;
    const leading = doc.sliceString(block.from, Math.min(block.to, block.from + 128)).match(/^[ \t]*/)?.[0].length ?? 0;
    let node = tree.resolveInner(block.from + leading, 1);
    let candidate: Header | undefined;
    for (let depth = 0; node.parent && depth < 64; depth++, node = node.parent!) {
      if (!headers.has(node.name) || node.to <= node.from) continue;
      // Java and TypeScript declarations may start with one or more decorators.
      const start = node.name.endsWith("Declaration")
        ? node.getChild("Definition")?.from ?? node.getChild("PropertyDefinition")?.from ?? node.from
        : node.from;
      const line = doc.lineAt(start);
      if (line.number <= (rows[level - 1]?.number ?? 0) || line.to >= node.to) continue;
      const opening = view.lineBlockAt(line.from);
      if (opening.top >= y - 0.5) continue;
      const closing = view.lineBlockAt(node.to - 1);
      if (opening.from === closing.from) continue; // folded
      const bottom = closing.bottom;
      if (bottom <= y) continue;
      candidate = {
        from: line.from, to: Math.min(line.to, line.from + 512), number: line.number,
        shift: Math.min(0, bottom - y - height),
      };
    }
    if (!candidate) break;
    rows.push(candidate);
    if (candidate.shift < 0) break;
  }
  return rows;
}

function headerButton(view: EditorView, row: Header) {
  const doc = view.dom.ownerDocument;
  const button = doc.createElement("button");
  button.type = "button";
  const number = button.appendChild(doc.createElement("span"));
  number.className = "cm-scope-number";
  number.textContent = String(row.number);
  const label = button.appendChild(doc.createElement("span"));
  label.className = "cm-scope-label";
  let offset = row.from;
  const text = (end: number) => {
    if (end > offset) label.append(view.state.sliceDoc(offset, end));
  };
  highlightTree(syntaxTree(view.state), { style: tags => highlightingFor(view.state, tags) }, (from, to, classes) => {
    text(from);
    const token = label.appendChild(doc.createElement("span"));
    token.className = classes;
    token.textContent = view.state.sliceDoc(from, to);
    offset = to;
  }, row.from, row.to);
  text(row.to);
  button.title = label.textContent.trim();
  button.onclick = () => {
    if (row.from > view.state.doc.length) return;
    view.dispatch({
      selection: { anchor: row.from },
      effects: EditorView.scrollIntoView(row.from, { y: "start", yMargin: 0 }),
    });
    view.focus();
  };
  return button;
}

class StickyScroll {
  readonly layer: HTMLElement;
  readonly scroll: HTMLElement;
  private key = "";
  private disposed = false;
  covered = 0;

  constructor(readonly view: EditorView) {
    this.layer = view.dom.ownerDocument.createElement("div");
    this.layer.className = "cm-scope-headers";
    view.scrollDOM.before(this.layer);
    this.scroll = view.dom.closest<HTMLElement>(".cm-mergeView") ?? view.scrollDOM;
    this.scroll.addEventListener("scroll", this.schedule, { passive: true });
    // In a standalone editor, wheel events over this sibling miss the scroller.
    if (this.scroll === view.scrollDOM) this.layer.addEventListener("wheel", this.wheel, { passive: false });
    this.schedule();
  }

  private wheel = (event: WheelEvent) => {
    if (event.ctrlKey || event.metaKey) return;
    const factor = event.deltaMode === 1 ? this.view.defaultLineHeight : event.deltaMode === 2 ? this.scroll.clientHeight : 1;
    this.scroll.scrollTop += event.deltaY * factor;
    this.scroll.scrollLeft += event.deltaX * factor;
    event.preventDefault();
  };

  private schedule = () => {
    this.view.requestMeasure({
      key: this,
      read: view => {
        if (this.disposed || !this.scroll.clientHeight || !this.scroll.scrollTop) return null;
        const panel = this.scroll === view.scrollDOM ? 0 : view.dom.querySelector<HTMLElement>(".cm-panels-top")?.offsetHeight ?? 0;
        const top = this.scroll.getBoundingClientRect().top + panel - view.documentTop;
        const height = view.defaultLineHeight;
        const rows = stickyHeaders(view, top, height, Math.floor((this.scroll.clientHeight - panel) / (height * 4)));
        if (!rows.length) return null;
        const gutter = view.scrollDOM.querySelector<HTMLElement>(".cm-gutters")?.offsetWidth ?? 0;
        const padding = view.contentDOM.querySelector(".cm-line");
        const inset = padding ? parseFloat(getComputedStyle(padding).paddingLeft) || 0 : 0;
        return { rows, panel, height, gutter, inset, left: view.scrollDOM.scrollLeft, width: this.scroll === view.scrollDOM ? view.scrollDOM.clientWidth : view.dom.clientWidth };
      },
      write: result => {
        if (this.disposed) return;
        if (!result) {
          this.key = "";
          this.covered = 0;
          if (this.layer.childElementCount) this.layer.replaceChildren();
          return;
        }
        const { rows, height, gutter, panel, inset, left, width } = result;
        const key = rows.map(row => row.from).join(",");
        if (key !== this.key) {
          this.layer.replaceChildren(...rows.map(row => headerButton(this.view, row)));
          this.key = key;
        }
        const style = this.layer.style;
        style.top = panel + "px";
        style.width = width + "px";
        style.setProperty("--scope-height", height + "px");
        style.setProperty("--scope-gutter", gutter + "px");
        style.setProperty("--scope-indent", inset - left + "px");
        style.setProperty("--scope-tabs", String(this.view.state.tabSize));
        this.covered = rows.length * height + rows[rows.length - 1].shift;
        rows.forEach((row, index) => {
          const button = this.layer.children[index] as HTMLElement;
          button.style.transform = "translateY(" + row.shift + "px)";
          button.style.clipPath = row.shift < 0 ? "inset(" + (-row.shift) + "px 0 0)" : "";
        });
      },
    });
  };

  update(update: ViewUpdate) {
    const changed = update.docChanged || syntaxTree(update.state) !== syntaxTree(update.startState);
    if (changed) this.key = "";
    if (changed || update.geometryChanged || update.viewportChanged || update.transactions.some(tr => tr.reconfigured)) this.schedule();
  }

  destroy() {
    this.disposed = true;
    this.scroll.removeEventListener("scroll", this.schedule);
    this.layer.removeEventListener("wheel", this.wheel);
    this.layer.remove();
  }
}

const plugin = ViewPlugin.fromClass(StickyScroll);
export const stickyScroll = [
  plugin,
  EditorView.scrollMargins.of(view => ({ top: view.plugin(plugin)?.covered ?? 0 })),
  EditorView.theme({
    ".cm-scope-headers": {
      position: "sticky", top: "0", height: "0", flexShrink: "0", zIndex: "4",
      fontFamily: "var(--font-mono)", userSelect: "none",
    },
    ".cm-scope-headers button": {
      width: "100%", height: "var(--scope-height)", display: "flex", alignItems: "center",
      textAlign: "left", font: "inherit", lineHeight: "var(--scope-height)", color: "inherit",
      cursor: "pointer", background: "var(--cs-bg-card-solid)", padding: "0", border: "none",
    },
    ".cm-scope-headers button:last-child": {
      boxShadow: "0 1px var(--cs-border-sidebar), 0 3px 6px rgb(0 0 0 / 8%)",
    },
    ".cm-scope-headers button:hover": {
      background: "color-mix(in srgb, var(--cs-bg-card-solid) 80%, var(--cs-primary))",
    },
    ".cm-scope-headers button:focus-visible": { outline: "2px solid var(--cs-primary)", outlineOffset: "-2px" },
    ".cm-scope-number": {
      flex: "0 0 var(--scope-gutter)", textAlign: "right", paddingRight: "10px", boxSizing: "border-box",
      color: "var(--cs-text-tertiary)", borderRight: "1px solid var(--cs-border-sidebar)",
    },
    ".cm-scope-label": {
      whiteSpace: "pre", overflow: "hidden", textOverflow: "ellipsis",
      textIndent: "var(--scope-indent)", tabSize: "var(--scope-tabs)",
    },
  }),
];
