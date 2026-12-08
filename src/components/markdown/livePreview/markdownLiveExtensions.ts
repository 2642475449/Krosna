import { EditorSelection, EditorState, StateEffect, StateField, type Range, type StateCommand } from "@codemirror/state";
import { Decoration, EditorView, ViewPlugin, keymap, type DecorationSet, type ViewUpdate, type KeyBinding } from "@codemirror/view";
import { syntaxTree } from "@codemirror/language";
import { defaultKeymap, history, historyKeymap, indentWithTab } from "@codemirror/commands";
import { deleteMarkupBackward, insertNewlineContinueMarkupCommand, markdown, markdownLanguage } from "@codemirror/lang-markdown";
import { languages } from "@codemirror/language-data";
import { search, searchKeymap } from "@codemirror/search";
import { IterMode, type SyntaxNode } from "@lezer/common";
import { supportedTarget, touchesRange, type MarkdownFormat } from "./markdownLiveHelpers";
import { LiveWidget, livePreviewConfigFacet, openLiveLink } from "./markdownLiveWidgets";

export const focusLivePreview = StateEffect.define<boolean>();
const focused = StateField.define({
  create: () => false,
  update: (value, tr) => tr.effects.find(effect => effect.is(focusLivePreview))?.value ?? value,
});
function touches(state: EditorState, from: number, to: number) {
  return state.field(focused) && touchesRange(state.selection.ranges, from, to);
}
const raw = (state: EditorState, node: SyntaxNode | null) => node ? state.sliceDoc(node.from, node.to) : "";
function imageWidget(state: EditorState, node: SyntaxNode, below = false) {
  const url = node.getChild("URL");
  const marks = node.getChildren("LinkMark");
  if (!url || marks.length < 2) return;
  return new LiveWidget("image", raw(state, url), state.sliceDoc(marks[0].to, marks[1].from), below ? "below" : "");
}

function fenceBody(state: EditorState, node: SyntaxNode) {
  const first = state.doc.lineAt(node.from), last = state.doc.lineAt(node.to);
  const closed = node.lastChild?.name === "CodeMark" && first.number !== last.number;
  return state.sliceDoc(Math.min(first.to + 1, node.to), closed ? Math.max(first.to + 1, last.from - 1) : node.to);
}

function blockDecorations(state: EditorState) {
  const ranges: Range<Decoration>[] = [];
  const config = state.facet(livePreviewConfigFacet);
  syntaxTree(state).iterate({ mode: IterMode.IgnoreMounts, enter(ref) {
    const { from, to, name } = ref;
    if (name === "Document" || /^(BulletList|OrderedList|ListItem|Blockquote|Paragraph)$/.test(name)) return;
    const active = touches(state, from, to);
    let widget: LiveWidget | undefined;
    if (!active && (name === "HTMLBlock" || name === "Table")) {
      widget = new LiveWidget(name === "Table" ? "table" : "html", state.sliceDoc(from, to), "", config.t("fileTabs.markdownEditSource"));
    } else if (!active && name === "FencedCode" && raw(state, ref.node.getChild("CodeInfo")).trim().toLowerCase() === "mermaid") {
      widget = new LiveWidget("diagram", fenceBody(state, ref.node), config.t("fileTabs.markdownEditSource"), String(config.dark));
    } else if (name === "Image" && active) {
      const line = state.doc.lineAt(from);
      if (line.text.trim() === state.sliceDoc(from, to)) {
        const preview = imageWidget(state, ref.node, true);
        if (preview) ranges.push(Decoration.widget({ widget: preview, block: true, side: 1 }).range(line.to));
      }
    }
    if (widget) ranges.push(Decoration.replace({ widget, block: true, inclusive: false }).range(from, to));
    return false;
  } });
  return Decoration.set(ranges, true);
}

export const livePreviewBlockField = StateField.define<DecorationSet>({
  create: blockDecorations,
  update: (value, tr) => tr.docChanged || tr.selection || tr.reconfigured ||
    tr.startState.field(focused) !== tr.state.field(focused) || syntaxTree(tr.startState) !== syntaxTree(tr.state)
    ? blockDecorations(tr.state) : value,
  provide: field => EditorView.decorations.from(field),
});

const emphasis: Record<string, string> = { StrongEmphasis: "bold", Emphasis: "italic", InlineCode: "code", Strikethrough: "strike" };
function inlineDecorations(view: EditorView) {
  const state = view.state, tree = syntaxTree(state);
  const ranges: Range<Decoration>[] = [];
  const replacements: { from: number; to: number }[] = [];
  const seen = new Set<string>();
  function mark(from: number, to: number, kind: string, attributes?: Record<string, string>) {
    if (from < to) ranges.push(Decoration.mark({ class: "app-live-" + kind, attributes }).range(from, to));
  }
  function replace(from: number, to: number, widget?: LiveWidget) {
    if (from >= to || state.doc.lineAt(from).number !== state.doc.lineAt(to).number ||
        replacements.some(r => from < r.to && to > r.from)) return;
    replacements.push({ from, to });
    ranges.push(Decoration.replace({ widget }).range(from, to));
  }
  function marker(from: number, to: number, active: boolean, widget?: LiveWidget) {
    if (active) mark(from, to, "syntax");
    else replace(from, to, widget);
  }
  const lineStyle = (from: number, kind: string) => ranges.push(Decoration.line({ class: "app-live-" + kind }).range(from));
  for (const visible of view.visibleRanges) {
    tree.iterate({ ...visible, mode: IterMode.IgnoreMounts, enter(ref) {
      const { from, to, name } = ref;
      if (name === "Document") return;
      const node = ref.node;
      // 跨行替换仅由 StateField 提供。视口边界可能正好接触替换的端点。
      if (name === "HTMLBlock" || name === "Table") return false;
      const key = name + ":" + from;
      if (seen.has(key) && name !== "FencedCode") return;
      seen.add(key);
      const line = state.doc.lineAt(from);
      const onLine = touches(state, line.from, line.to);
      const active = touches(state, from, to);
      const markerEnd = (pos: number) => pos + (state.doc.sliceString(pos, pos + 1) === " " ? 1 : 0);
      if (/^ATXHeading[1-6]$/.test(name)) {
        lineStyle(line.from, "h" + name.slice(-1));
        for (const hash of node.getChildren("HeaderMark")) marker(hash.from, markerEnd(hash.to), onLine);
      } else if (emphasis[name]) {
        mark(from, to, emphasis[name]);
        if (node.firstChild && node.lastChild) {
          marker(node.firstChild.from, node.firstChild.to, active);
          marker(node.lastChild.from, node.lastChild.to, active);
        }
      } else if (name === "QuoteMark") {
        lineStyle(line.from, "quote");
        marker(from, markerEnd(to), onLine);
      } else if (name === "ListMark") {
        const task = node.nextSibling?.getChild("TaskMarker");
        if (task && !onLine) {
          replace(from, task.from);
          replace(task.from, task.to, new LiveWidget("task", raw(state, task), state.sliceDoc(task.to, line.to).trim()));
          if (/x/i.test(raw(state, task))) mark(task.to, line.to, "done");
        } else if (/\d/.test(raw(state, node))) mark(from, to, onLine ? "syntax" : "list-number");
        else {
          let depth = 0;
          for (let item = node.parent; item; item = item.parent) if (item.name === "BulletList") depth++;
          marker(from, to, onLine, new LiveWidget("bullet", ["•", "◦", "▪"][Math.max(0, depth - 1) % 3]));
        }
      } else if (name === "HorizontalRule") {
        marker(from, to, onLine, new LiveWidget("rule", ""));
      } else if (name === "Image") {
        if (!active) {
          const img = imageWidget(state, node);
          if (img) replace(from, to, img);
        }
        return false;
      } else if (name === "Link" || name === "Autolink") {
        const url = node.getChild("URL");
        const delimiters = node.getChildren("LinkMark");
        if (!url || delimiters.length < 2) return;
        const href = supportedTarget(raw(state, url));
        if (href) mark(delimiters[0].to, delimiters[1].from, "link", {
          "data-live-href": href, title: state.facet(livePreviewConfigFacet).t("fileTabs.markdownFollowLink") + " · " + href,
        });
        marker(from, delimiters[0].to, active);
        marker(delimiters[1].from, to, active);
      } else if (name === "URL" && node.parent?.name === "Paragraph") {
        const href = supportedTarget(raw(state, node));
        if (href) mark(from, to, "link", { "data-live-href": href, title: href });
      } else if (name === "FencedCode") {
        const language = raw(state, node.getChild("CodeInfo"));
        if (language.trim().toLowerCase() === "mermaid" && !active) return false;
        const last = state.doc.lineAt(to);
        const firstVisible = Math.max(line.number, state.doc.lineAt(visible.from).number);
        const lastVisible = Math.min(last.number, state.doc.lineAt(visible.to).number);
        for (let i = firstVisible; i <= lastVisible; i++) {
          const codeLine = state.doc.line(i);
          lineStyle(codeLine.from, "code-line");
          if (i === line.number) {
            lineStyle(codeLine.from, "code-start");
            marker(from, codeLine.to, onLine, new LiveWidget("fence", fenceBody(state, node), language));
          } else if (i === last.number && node.lastChild?.name === "CodeMark") {
            lineStyle(codeLine.from, "code-end");
            marker(node.lastChild.from, to, touches(state, codeLine.from, to));
          }
        }
        return false;
      }
    } });
  }
  return Decoration.set(ranges, true);
}

const livePreviewInlinePlugin = ViewPlugin.fromClass(class {
  decorations: DecorationSet;
  constructor(view: EditorView) { this.decorations = inlineDecorations(view); }
  update(update: ViewUpdate) {
    if (update.docChanged || update.selectionSet || update.viewportChanged || update.focusChanged ||
        syntaxTree(update.startState) !== syntaxTree(update.state) ||
        update.startState.field(livePreviewBlockField) !== update.state.field(livePreviewBlockField))
      this.decorations = inlineDecorations(update.view);
  }
}, { decorations: plugin => plugin.decorations });

export function applyLiveMarkdownFormat(format: MarkdownFormat): StateCommand {
  return ({ state, dispatch }) => {
    if (state.readOnly) return false;
    const { from, to } = state.selection.main;
    const marks: Partial<Record<MarkdownFormat, string>> = { bold: "**", italic: "*", code: "`", strike: "~~" };
    const marker = marks[format];
    if (marker) {
      const tree = syntaxTree(state);
      for (let node: SyntaxNode | null = tree.resolveInner(from, 1); node; node = node.parent) {
        if (emphasis[node.name] !== format || node.to < to || !node.firstChild || !node.lastChild) continue;
        const start = node.firstChild, end = node.lastChild;
        dispatch(state.update({ changes: [{ from: start.from, to: start.to }, { from: end.from, to: end.to }],
          userEvent: "input.format" }));
        return true;
      }
      if (from === to && from >= marker.length && state.sliceDoc(from - marker.length, from + marker.length) === marker + marker) {
        dispatch(state.update({ changes: { from: from - marker.length, to: from + marker.length }, userEvent: "input.format" }));
        return true;
      }
      dispatch(state.update({ changes: { from, to, insert: marker + state.sliceDoc(from, to) + marker },
        selection: EditorSelection.range(from + marker.length, to + marker.length), userEvent: "input.format" }));
    } else if (format === "link") {
      const selected = state.sliceDoc(from, to);
      const isUrl = /^https?:\/\//i.test(selected);
      const label = isUrl || !selected ? state.facet(livePreviewConfigFacet).t("fileTabs.markdownLink") : selected;
      const destination = isUrl ? selected : "url";
      const anchor = isUrl ? from + 1 : from + label.length + 3;
      dispatch(state.update({ changes: { from, to, insert: `[${label}](${destination})` },
        selection: EditorSelection.range(anchor, anchor + (isUrl ? label.length : destination.length)), userEvent: "input.format" }));
    } else {
      const first = state.doc.lineAt(from).number, last = state.doc.lineAt(Math.max(from, to - 1)).number;
      const changes = [];
      for (let i = first; i <= last; i++) {
        const line = state.doc.line(i);
        const pos = line.from + (/^\s*/.exec(line.text)?.[0].length ?? 0);
        const prefix = ({ heading: "# ", bullet: "- ", ordered: `${i - first + 1}. `, task: "- [ ] ", quote: "> " } as Record<string, string>)[format];
        changes.push({ from: pos, insert: prefix });
      }
      dispatch(state.update({ changes, userEvent: "input.format" }));
    }
    return true;
  };
}

const bindings: KeyBinding[] = [
  { key: "Mod-s", run: view => { view.state.facet(livePreviewConfigFacet).save(); return true; } },
  ...([["Mod-b","bold"],["Mod-i","italic"],["Mod-e","code"],["Mod-Shift-x","strike"],["Mod-k","link"]] as const)
    .map(([key, format]) => ({ key, run: applyLiveMarkdownFormat(format) })),
  { key: "Enter", run: insertNewlineContinueMarkupCommand({ nonTightLists: false }) },
  { key: "Backspace", run: deleteMarkupBackward },
  indentWithTab, ...searchKeymap, ...historyKeymap, ...defaultKeymap,
];

export const livePreviewExtensions = [
  markdown({ base: markdownLanguage, codeLanguages: languages, addKeymap: false }), history(), search({ top: true }),
  focused, EditorView.focusChangeEffect.of((_state, value) => focusLivePreview.of(value)),
  livePreviewBlockField, livePreviewInlinePlugin, keymap.of(bindings), EditorView.lineWrapping,
  EditorView.domEventHandlers({ mousedown(event, view) {
    if (event.button !== 0 || !(event.ctrlKey || event.metaKey) || !(event.target instanceof Element)) return false;
    const link = event.target.closest<HTMLElement>("[data-live-href]");
    if (!link?.dataset.liveHref || link.closest(".app-live-widget")) return false;
    event.preventDefault();
    openLiveLink(view, link.dataset.liveHref);
    return true;
  } }),
];
