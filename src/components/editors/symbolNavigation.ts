import { EditorView, keymap } from "@codemirror/view";

export const SYMBOL_REQUEST = "krosna:symbol-request";
export type SymbolQuery = {
  line: number;
  column: number;
  symbol: string;
  references: boolean;
  content?: string;
  tooLarge?: boolean;
};

export function navigationPath(project: string, source: string, target: string) {
  if (!target || target.split(/[\\/]/).some(part => !part || part === ".." || part === "." || part.includes(":"))) return null;
  if (!/^(?:[A-Za-z]:|[\\/])/.test(source)) return target;
  const sep = project.includes("\\") ? "\\" : "/";
  return project.replace(/[\\/]+$/, "") + sep + target.replace(/[\\/]/g, sep);
}

export function symbolAt(text: string, offset: number) {
  const left = text.slice(0, offset).match(/[\p{L}\p{N}_$]+$/u)?.[0] ?? "";
  const right = text.slice(offset).match(/^[\p{L}\p{N}_$]+/u)?.[0] ?? "";
  const symbol = left + right;
  if (!symbol || /^\p{N}/u.test(symbol)) return null;
  return { symbol, column: offset - left.length + 1 };
}

export function symbolNavigation(path: string) {
  function request(view: EditorView, references: boolean, at = view.state.selection.main.head) {
    const doc = view.state.doc;
    const tooLarge = doc.length > 2 * 1024 * 1024;
    const line = tooLarge ? null : doc.lineAt(at);
    const word = line && symbolAt(line.text, at - line.from);
    if (!tooLarge && !word) return false;
    const content = tooLarge ? undefined : doc.toString();
    window.dispatchEvent(new CustomEvent(SYMBOL_REQUEST, { detail: { path, query: {
      ...word, line: line?.number, references, content,
      tooLarge: tooLarge || new TextEncoder().encode(content).length > 2 * 1024 * 1024,
    } } }));
    return true;
  }
  return [
    keymap.of([
      { key: "F12", run: view => request(view, false), preventDefault: true },
      { key: "Shift-F12", run: view => request(view, true), preventDefault: true },
    ]),
    EditorView.domEventHandlers({
      mousedown(event, view) {
        if (event.button || !(event.ctrlKey || event.metaKey) || event.altKey) return false;
        const at = view.posAtCoords({ x: event.clientX, y: event.clientY });
        if (at == null || !request(view, event.shiftKey, at)) return false;
        event.preventDefault();
        return true;
      },
    }),
  ];
}
