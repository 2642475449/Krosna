import { Facet } from "@codemirror/state";
import { EditorView, WidgetType } from "@codemirror/view";
import { syntaxTree, syntaxTreeAvailable } from "@codemirror/language";
import type { SyntaxNode } from "@lezer/common";
import { GFM, parser } from "@lezer/markdown";
import DOMPurify from "dompurify";
import { readProjectImage } from "@/lib/api";
import { createHeadingAnchorId, isBadgeImage, resolveMarkdownLink } from "../markdownResources";
import { supportedTarget, tableAlignments } from "./markdownLiveHelpers";

interface LiveConfig {
  projectPath: string;
  filePath: string;
  dark: boolean;
  t: (key: string) => string;
  save: () => void;
  openExternal: (url: string) => void;
  openProject: (path: string) => void;
  previewImage: (src: string, alt: string) => void;
}

export const livePreviewConfigFacet = Facet.define<LiveConfig, LiveConfig>({
  combine: values => values[0],
});

function cached<K, V>(cache: Map<K, Promise<V>>, key: K, limit: number, load: () => Promise<V>) {
  const hit = cache.get(key);
  if (hit) return hit;
  if (cache.size >= limit) cache.delete(cache.keys().next().value!);
  const request = load().catch((error: unknown) => {
    if (cache.get(key) === request) cache.delete(key);
    throw error;
  });
  cache.set(key, request);
  return request;
}

const images = new Map<string, Promise<string>>();
const diagrams = new Map<string, Promise<{ src: string; width: number }>>();
let diagramSequence = 0;
let diagramQueue = Promise.resolve();

function renderDiagram(code: string, dark: boolean) {
  return cached(diagrams, JSON.stringify([dark, code]), 24, () => {
    const request = diagramQueue.then(async () => {
      const { default: mermaid } = await import("mermaid");
      mermaid.initialize({ startOnLoad: false, securityLevel: "strict", suppressErrorRendering: true, theme: dark ? "dark" : "default" });
      const { svg } = await mermaid.render(`live-diagram-${++diagramSequence}`, code);
      // 独立的 SVG 图像也隔离分屏中相同图表的内部 ID。
      const root = new DOMParser().parseFromString(svg, "image/svg+xml").documentElement;
      const width = Number(root.getAttribute("viewBox")?.split(/\s+/)[2]);
      return { src: "data:image/svg+xml;charset=utf-8," + encodeURIComponent(svg), width };
    });
    diagramQueue = request.then(() => undefined, () => undefined);
    return request;
  });
}

export function openLiveLink(view: EditorView, raw: string) {
  const href = supportedTarget(raw);
  if (!href) return;
  const config = view.state.facet(livePreviewConfigFacet);
  if (href.startsWith("#")) {
    let id = href.slice(1);
    try { id = decodeURIComponent(id); } catch { return; }
    let position: number | undefined;
    const tree = syntaxTreeAvailable(view.state, view.state.doc.length)
      ? syntaxTree(view.state) : cellParser.parse(view.state.doc.toString());
    tree.iterate({ enter(node) {
      if (position !== undefined || !/^(?:ATX|Setext)Heading/.test(node.name)) return;
      const title = view.state.doc.lineAt(node.from).text.replace(/^\s*#+\s+|\s+#+\s*$/g, "").trim();
      if (createHeadingAnchorId(title) === id) position = node.from;
    } });
    if (position !== undefined) {
      view.dispatch({ selection: { anchor: position }, effects: EditorView.scrollIntoView(position, { y: "start" }) });
      view.focus();
    }
  } else {
    const link = resolveMarkdownLink(href, config.filePath, config.projectPath);
    if (link.projectPath) config.openProject(link.projectPath);
    else config.openExternal(link.displayUrl);
  }
}

function loadImage(img: HTMLImageElement, raw: string, view: EditorView) {
  img.removeAttribute("src");
  const url = supportedTarget(raw, true);
  if (!url) return;
  const cfg = view.state.facet(livePreviewConfigFacet);
  const { projectPath: localPath, displayUrl } = resolveMarkdownLink(url, cfg.filePath, cfg.projectPath);
  img.classList.toggle("app-html-badge-image", isBadgeImage(url, img.alt));
  img.classList.toggle("app-html-inline-image", /^(abs)?middle$/i.test(img.getAttribute("align") ?? ""));
  if (!img.classList.contains("app-html-badge-image") && !img.closest("a")) {
    img.tabIndex = 0;
    img.setAttribute("role", "button");
    img.setAttribute("aria-label", img.alt || cfg.t("fileTabs.markdownViewImage"));
    img.onkeydown = event => {
      if (event.key === "Enter" || event.key === " ") {
        event.preventDefault();
        img.click();
      }
    };
  }
  if (localPath) {
    void cached(images, JSON.stringify([cfg.projectPath, localPath]), 16, async () =>
      (await readProjectImage(cfg.projectPath, localPath)).dataUrl
    ).then(src => { img.src = src; view.requestMeasure(); }, () => {
      img.alt = [img.alt, cfg.t("markdownImage.readFailed")].filter(Boolean).join(" · ");
    });
  } else {
    img.src = displayUrl;
  }
  img.onload = () => view.requestMeasure();
}

function bindLink(anchor: HTMLAnchorElement, raw: string) {
  const url = supportedTarget(raw);
  anchor.removeAttribute("href");
  if (url) {
    anchor.href = "#";
    anchor.dataset.liveHref = url;
    anchor.title = url;
  }
}

const cellParser = parser.configure(GFM);
function renderCell(cell: HTMLElement, source: string, view: EditorView) {
  const text = "x " + source;
  const root = cellParser.parse(text).topNode.firstChild;
  if (!root) return;
  const append = (parent: HTMLElement, node: SyntaxNode, from: number, to: number) => {
    let cursor = from;
    for (let child = node.firstChild; child; child = child.nextSibling) {
      if (child.to <= from || child.from >= to) continue;
      parent.append(text.slice(cursor, child.from));
      const raw = text.slice(child.from, child.to);
      const first = child.firstChild, last = child.lastChild;
      const tag = ({ StrongEmphasis: "strong", Emphasis: "em", InlineCode: "code", Strikethrough: "del" } as Record<string, string>)[child.name];
      if (tag && first && last) {
        const element = document.createElement(tag);
        append(element, child, first.to, last.from);
        parent.append(element);
      } else if (child.name === "Link" || child.name === "Image") {
        const url = child.getChild("URL");
        const close = child.getChildren("LinkMark")[1];
        if (!url || !first || !close) parent.append(raw);
        else if (child.name === "Image") {
          const img = document.createElement("img");
          img.alt = text.slice(first.to, close.from);
          loadImage(img, text.slice(url.from, url.to), view);
          parent.append(img);
        } else {
          const a = document.createElement("a");
          bindLink(a, text.slice(url.from, url.to));
          append(a, child, first.to, close.from);
          parent.append(a);
        }
      } else parent.append(child.name === "Escape" ? raw.slice(1) : raw);
      cursor = child.to;
    }
    parent.append(text.slice(cursor, to));
  };
  append(cell, root, 2, text.length);
}

function buildTable(source: string, view: EditorView) {
  const table = document.createElement("table");
  const lines = source.split("\n");
  const align = tableAlignments(lines[1] ?? "");
  const body = table.createTBody();
  lines.forEach((line, index) => {
    if (index === 1) return;
    const row = (index === 0 ? table.createTHead() : body).insertRow();
    row.dataset.sourceLine = String(index);
    const cells = line.trim().replace(/^\||(?<!\\)\|$/g, "").split(/(?<!\\)\|/);
    align.forEach((alignment, i) => {
      const cell = document.createElement(index === 0 ? "th" : "td");
      cell.className = "app-live-align-" + alignment;
      renderCell(cell, (cells[i] ?? "").trim().replace(/\\\|/g, "|"), view);
      row.append(cell);
    });
  });
  return table;
}

function buildHtml(source: string, view: EditorView) {
  const fragment = DOMPurify.sanitize(source, {
    RETURN_DOM_FRAGMENT: true, ALLOW_DATA_ATTR: false, ALLOW_ARIA_ATTR: false,
    ALLOWED_TAGS: ["a","img","p","div","span","h1","h2","h3","h4","h5","h6","br","hr","b","strong","i","em","del","s","sub","sup","code","pre","blockquote","ul","ol","li","table","thead","tbody","tr","th","td","details","summary","kbd"],
    ALLOWED_ATTR: ["href","src","alt","title","align","width","height","colspan","rowspan","open"],
  });
  if (!fragment) return document.createTextNode(source);
  fragment.querySelectorAll("a").forEach(a => bindLink(a, a.getAttribute("href") ?? ""));
  fragment.querySelectorAll("img").forEach(img => loadImage(img, img.getAttribute("src") ?? "", view));
  return fragment;
}

export type LiveWidgetKind = "table" | "html" | "diagram" | "image" | "task" | "bullet" | "rule" | "fence";

export class LiveWidget extends WidgetType {
  constructor(readonly kind: LiveWidgetKind, readonly source: string, readonly label = "", readonly variant = "") { super(); }
  eq(other: LiveWidget) {
    return this.kind === other.kind && this.source === other.source && this.label === other.label && this.variant === other.variant;
  }

  toDOM(view: EditorView) {
    const { kind, source, label } = this;
    const cfg = view.state.facet(livePreviewConfigFacet);
    const host = document.createElement(["table", "html", "diagram"].includes(kind) ? "div" : "span");
    host.className = "app-live-widget app-live-" + kind;
    const sourcePosition = () => {
      const pos = view.posAtDOM(host);
      return kind === "image" && this.variant === "below" ? view.state.doc.lineAt(pos).from : pos;
    };
    const edit = (offset = 0) => {
      const anchor = Math.min(sourcePosition() + offset, view.state.doc.length);
      view.dispatch({ selection: { anchor }, scrollIntoView: true });
      view.focus();
    };
    const button = (key: string, action: () => void) => {
      const b = document.createElement("button");
      b.type = "button";
      b.textContent = cfg.t(key);
      b.onclick = event => { event.stopPropagation(); action(); };
      host.append(b);
      return b;
    };
    // 保持文档选区直到 click 完成，避免 mousedown 提前展开并移除按钮。
    host.onmousedown = e => { if (e.button === 0) e.preventDefault(); };
    if (kind === "task") {
      const box = document.createElement("input");
      box.type = "checkbox";
      box.checked = /x/i.test(source);
      box.disabled = view.state.readOnly;
      box.setAttribute("aria-label", label || cfg.t("fileTabs.markdownTaskList"));
      box.onclick = () => {
        const pos = sourcePosition() + 1;
        if (!view.state.readOnly) view.dispatch({ changes: { from: pos, to: pos + 1, insert: box.checked ? "x" : " " }, userEvent: "input" });
      };
      host.append(box);
    } else if (kind === "fence") {
      host.append(label);
      const copy = button("common.copy", () => {
        void navigator.clipboard.writeText(source).then(() => {
          copy.textContent = cfg.t("common.copied");
          window.setTimeout(() => { copy.textContent = cfg.t("common.copy"); }, 1600);
        }, () => { copy.textContent = cfg.t("fileTabs.markdownCopyFailed"); });
      });
    } else if (kind === "bullet") {
      host.textContent = source;
    } else if (kind === "rule") {
      host.append(document.createElement("hr"));
    } else {
      host.classList.add("app-markdown-preview");
      if (kind === "html") host.append(buildHtml(source, view));
      if (kind === "table") host.append(buildTable(source, view));
      if (kind === "diagram") {
        const diagram = document.createElement("img");
        diagram.alt = "Mermaid";
        const preview = document.createElement("pre");
        preview.textContent = source;
        host.append(preview);
        void renderDiagram(source, cfg.dark).then(({ src, width }) => {
          diagram.onload = () => view.requestMeasure();
          if (width > 0) diagram.width = Math.ceil(width);
          diagram.src = src;
          preview.replaceWith(diagram);
          view.requestMeasure();
        }, () => { preview.prepend(cfg.t("fileTabs.mermaidRenderFailed") + "\n"); view.requestMeasure(); });
      }
      if (kind === "image") {
        const img = document.createElement("img");
        img.alt = label;
        loadImage(img, source, view);
        host.append(img);
      }
      const editButton = button("fileTabs.markdownEditSource", () => edit());
      editButton.className = "app-live-edit-source";
    }
    host.onclick = event => {
      const target = event.target instanceof Element ? event.target : host;
      if (target.closest("button, input, summary")) return;
      event.preventDefault();
      const link = target.closest<HTMLElement>("[data-live-href]") ?? host.parentElement?.closest<HTMLElement>("[data-live-href]");
      if (link?.dataset.liveHref) { openLiveLink(view, link.dataset.liveHref); return; }
      if (target instanceof HTMLImageElement && kind !== "diagram" && target.getAttribute("src") && !target.classList.contains("app-html-badge-image")) {
        cfg.previewImage(target.src, target.alt);
        return;
      }
      const row = target.closest<HTMLElement>("[data-source-line]");
      const offset = row ? source.split("\n").slice(0, Number(row.dataset.sourceLine)).reduce((n, line) => n + line.length + 1, 0) : 0;
      edit(offset);
    };
    return host;
  }
}
