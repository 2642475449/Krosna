import type { IBufferLine, IBufferRange, IDisposable, Terminal } from "@xterm/xterm";
import { getContrastRatio } from "./colorContrast";
import { getTerminalTextSelectionRows } from "./terminalTextSelection";
import { TERMINAL_MINIMUM_CONTRAST_RATIO } from "./terminalTheme";

export const TERMINAL_FRAME = "krosna:terminal-frame";
type Rect = [number, number, number, number];
export type TerminalRun = [column: number, span: number, foreground: number, background: number,
  style: number, decoration: number, text: string];

export interface TerminalGrid {
  rect: Rect;
  cols: number;
  rows: TerminalRun[][];
  font: number;
  background: number;
  foreground: number;
  preedit?: [number, number, string];
  alternate: boolean;
  scrolled: boolean;
  selected: boolean;
}

export interface TerminalFrame {
  width: number;
  height: number;
  generation: number;
  grids: TerminalGrid[];
  voice?: Rect;
}

// 对应 gpui-shell/src/terminal.rs，列位置来自 xterm，宽字符续格不能重复绘制。
export const CellStyle = {
  bold: 1, italic: 2, underline: 4, strike: 8, overline: 16, dim: 32, wide: 64, cluster: 128,
  bar: 0x100, underlineCursor: 0x200, outline: 0x300, block: 0x400,
} as const;
const cursorFlags = { bar: CellStyle.bar, underline: CellStyle.underlineCursor,
  outline: CellStyle.outline, block: CellStyle.block, none: 0 };

type Color = { rgba: number };
export interface TerminalColors {
  ansi: readonly Color[];
  foreground: Color;
  background: Color;
  cursor: Color;
  cursorAccent: Color;
  selectionBackgroundTransparent: Color;
  selectionInactiveBackgroundTransparent: Color;
  selectionForeground?: Color;
}
type Link = { x1: number; y1: number; x2: number; y2: number };
type Span = [number, number];
type Cursor = { column: number; style: number };
type Redraw = { start: number; end: number };
type EventOf<T> = (listener: (event: T) => void) => IDisposable;
type Renderer = { renderRows(start: number, end: number): void };

// xterm 6 的公开接口不提供 DECTCEM、实时 OSC 调色板或矩形拖选状态。
// 与 WebGL addon 一样将版本相关的访问限制在适配器内，缺少服务时继续用原渲染器。
interface XtermCore {
  coreService: {
    isCursorHidden: boolean;
    isCursorInitialized: boolean;
    decPrivateModes: { cursorStyle?: "block" | "underline" | "bar"; cursorBlink?: boolean; synchronizedOutput?: boolean };
  };
  _themeService: { colors: TerminalColors; onChangeColors: EventOf<unknown> };
  _renderService: { _renderer: { value?: Renderer }; onRender: EventOf<Redraw> };
  _selectionService: { onRequestRedraw: EventOf<{ columnSelectMode: boolean }> };
  linkifier?: { onShowLinkUnderline: EventOf<Link>; onHideLinkUnderline: EventOf<Link> };
}

const rgb = (color: number) => "#" + (color >>> 8).toString(16).padStart(6, "0");
function blend(fg: number, bg: number, alpha: number) {
  const channel = (shift: number) => Math.round(((fg >>> shift) & 255) * alpha + ((bg >>> shift) & 255) * (1 - alpha));
  return ((channel(24) << 24) | (channel(16) << 16) | (channel(8) << 8) | 255) >>> 0;
}

// 只缓存颜色对，不保留文本。适用于 OSC 重设调色板、真彩色和反色。
const contrastCache = new Map<number, number>();
function contrasted(fg: number, bg: number): number {
  const key = (fg >>> 8) * 0x1000000 + (bg >>> 8);
  const cached = contrastCache.get(key);
  if (cached !== undefined) return cached;
  const background = rgb(bg);
  let result = fg;
  if (getContrastRatio(rgb(fg), background) < TERMINAL_MINIMUM_CONTRAST_RATIO) {
    const target = getContrastRatio("#000", background) > getContrastRatio("#fff", background) ? 0 : 0xffffffff;
    let low = 0, high = 1;
    for (let n = 0; n < 8; n++) {
      const mid = (low + high) / 2;
      if (getContrastRatio(rgb(blend(target, fg, mid)), background) < TERMINAL_MINIMUM_CONTRAST_RATIO) low = mid;
      else high = mid;
    }
    result = blend(target, fg, high);
  }
  if (contrastCache.size >= 4096) contrastCache.clear();
  contrastCache.set(key, result);
  return result;
}

interface RowState {
  colors: TerminalColors;
  bright: boolean;
  selection?: Span;
  selectionTint: number;
  selectionForeground?: number;
  cursor?: Cursor;
  link?: Span;
  blinkOff: boolean;
  markBlink?: () => void;
}

export function terminalRuns(line: IBufferLine, state: RowState): TerminalRun[] {
  const { colors, selection, cursor, link } = state;
  const runs: TerminalRun[] = [];
  const scratch = line.getCell(0);
  for (let x = 0; x < line.length; x++) {
    const cell = line.getCell(x, scratch);
    if (!cell || cell.getWidth() === 0) continue;
    const width = Math.min(cell.getWidth(), line.length - x);
    const selected = selection && x < selection[1] && x + width > selection[0];
    const pointer = cursor && cursor.column >= x && cursor.column < x + width ? cursor.style : 0;
    const underline = !!cell.isUnderline() || !!(link && x >= link[0] && x < link[1]);
    if (cell.isBlink()) state.markBlink?.();
    const hidden = cell.isInvisible() || (cell.isBlink() && state.blinkOff);
    const text = hidden ? "" : cell.getChars();
    if (!text && !pointer && !selected && !underline && cell.isAttributeDefault()) continue;
    const bold = !!cell.isBold();
    const bright = bold && state.bright;
    const ci = cell.getFgColor();
    let fg = cell.isFgRGB() ? ci * 256 + 255 : cell.isFgPalette()
      ? colors.ansi[ci + (bright && ci < 8 ? 8 : 0)]?.rgba ?? colors.foreground.rgba : colors.foreground.rgba;
    let bg = cell.isBgRGB() ? cell.getBgColor() * 256 + 255 : cell.isBgPalette()
      ? colors.ansi[cell.getBgColor()]?.rgba ?? colors.background.rgba : colors.background.rgba;
    if (cell.isInverse()) [fg, bg] = [bg, fg];
    if (selected) {
      bg = blend(state.selectionTint, bg, (state.selectionTint & 255) / 255);
      fg = state.selectionForeground ?? fg;
    }
    if (pointer === CellStyle.block) {
      bg = colors.cursor.rgba;
      fg = colors.cursorAccent.rgba;
    } else if (text && text !== " " && !cell.isDim() && !/^[\u2500-\u259f]$/.test(text)) {
      fg = contrasted(fg, bg);
    }
    const multiple = text.length > 1 && String.fromCodePoint(text.codePointAt(0) ?? 0) !== text;
    const style = pointer | (width === 2 ? CellStyle.wide : 0) | (multiple ? CellStyle.cluster : 0)
      | (bold ? CellStyle.bold : 0) | (cell.isItalic() ? CellStyle.italic : 0)
      | (cell.isDim() ? CellStyle.dim : 0) | (underline ? CellStyle.underline : 0)
      | (cell.isStrikethrough() ? CellStyle.strike : 0) | (cell.isOverline() ? CellStyle.overline : 0);
    let decoration = fg;
    if (pointer) decoration = colors.cursor.rgba;
    else if (underline && !cell.isUnderlineColorDefault()) {
      const value = cell.getUnderlineColor();
      decoration = cell.isUnderlineColorRGB() ? value * 256 + 255 : colors.ansi[value]?.rgba ?? fg;
    }
    if ((!text || text === " ") && !style && bg === colors.background.rgba) continue;
    const prev = runs.at(-1);
    // 不将复杂字簇和相邻单元格拼在一起塑形，避免后续字符偏移。
    if (prev && !multiple && !pointer && prev[0] + prev[1] === x &&
        prev[2] === fg && prev[3] === bg && prev[4] === style && prev[5] === decoration &&
        !!prev[6] === !!text && (text === "─") === prev[6].startsWith("─")) {
      prev[1] += width;
      prev[6] += text;
    } else {
      runs.push([x, width, fg, bg, style, decoration, text]);
    }
  }
  return runs;
}

function selectionSpans(term: Terminal, range: IBufferRange | undefined, rectangular: boolean, extended: boolean) {
  const result = new Map<number, Span>();
  if (!range) return result;
  const buffer = term.buffer.active;
  const top = buffer.viewportY;
  if (!rectangular && !extended) {
    for (const row of getTerminalTextSelectionRows(range, top, term.rows, term.cols, (y) => buffer.getLine(y))) {
      result.set(row.row, [row.startColumn, row.endColumn]);
    }
  } else {
    const { start, end } = range;
    for (let y = Math.max(top, start.y); y <= Math.min(top + term.rows - 1, end.y); y++) {
      result.set(y - top, rectangular ? [Math.min(start.x, end.x), Math.max(start.x, end.x)]
        : [y === start.y ? start.x : 0, y === end.y ? end.x : term.cols]);
    }
  }
  return result;
}

export interface TerminalSource {
  read(scale: number): TerminalGrid | undefined;
  present(native: boolean): void;
}
export const workspaceTerminals = new WeakMap<HTMLElement, TerminalSource>();

// 保留原渲染器负责 xterm 的尺寸、命中、输入法和无障碍服务。只有 GPUI 已确认显示
// 相同布局时才暂停网页端的行绘制。WebGL 切换、浮层遮挡和卸载都要恢复原方法。
function rendererGate(host: HTMLElement, term: Terminal, core: XtermCore) {
  let current: Renderer | undefined;
  let restore = () => {};
  return (native: boolean) => {
    const renderer = core._renderService._renderer.value;
    if (current && (!native || current !== renderer)) {
      restore();
      const redraw = current === renderer;
      current = undefined;
      delete host.dataset.nativePaint;
      if (redraw) {
        renderer?.renderRows(0, term.rows - 1);
        term.refresh(0, term.rows - 1);
      }
    }
    if (!native || !renderer || current === renderer) return;
    const draw = renderer.renderRows;
    const skip = () => {};
    renderer.renderRows = skip;
    restore = () => { if (renderer.renderRows === skip) renderer.renderRows = draw; };
    current = renderer;
    host.dataset.nativePaint = "";
  };
}

export function registerWorkspaceTerminal(host: HTMLElement, term: Terminal, signal: AbortSignal) {
  const core = (term as Terminal & { _core?: XtermCore })._core;
  const screen = host.querySelector<HTMLElement>(".xterm-screen");
  if (signal.aborted || !screen || !core?.coreService?.decPrivateModes || !core._themeService?.onChangeColors ||
      !core._themeService?.colors?.ansi || !core._renderService?._renderer?.value?.renderRows ||
      !core._renderService.onRender || !core._selectionService?.onRequestRedraw) return;

  const present = rendererGate(host, term, core);
  const notify = () => { if (!signal.aborted) window.dispatchEvent(new Event(TERMINAL_FRAME)); };
  let cached: TerminalGrid | undefined;
  let previousTop = -1;
  let previousCursor = -1;
  let previousLink: Link | undefined;
  let previousSelection = new Map<number, Span>();
  const dirty = new Set<number>();
  const blinking = new Set<number>();
  let whole = true;
  let link: Link | undefined;
  let rectangular = false;
  let extended = false;
  let blinkOff = false;
  let cursorOff = false;
  let timer = 0;
  let selectionTint = core._themeService.colors.selectionBackgroundTransparent.rgba;
  const invalidate = () => { whole = true; notify(); };
  const restart = () => {
    clearTimeout(timer);
    timer = 0;
    cursorOff = false;
    notify();
  };
  const handles = [
    core._renderService.onRender(({ start, end }) => {
      for (let row = start; row <= end; row++) dirty.add(row);
      notify();
    }),
    core._selectionService.onRequestRedraw((selection) => { rectangular = selection.columnSelectMode; notify(); }),
    core._themeService.onChangeColors(invalidate),
    term.onSelectionChange(notify), term.onScroll(invalidate), term.onResize(invalidate),
    term.onCursorMove(restart),
    core.linkifier?.onShowLinkUnderline?.((event) => { link = event; notify(); }),
    core.linkifier?.onHideLinkUnderline?.(() => { link = undefined; notify(); }),
  ];
  host.addEventListener("mousedown", (event) => {
    if (event.button === 0) extended = event.shiftKey || event.altKey;
    restart();
  }, { signal, capture: true });
  for (const type of ["focusin", "focusout", "compositionstart", "compositionupdate", "compositionend"]) {
    host.addEventListener(type, restart, { signal, capture: true });
  }
  const read = (scale: number): TerminalGrid | undefined => {
    const box = screen.getBoundingClientRect();
    const outer = host.getBoundingClientRect();
    if (!box.width || !box.height || term.rows < 1 || term.cols < 1 ||
        term.rows * term.cols > 262144 || !term.options.fontSize ||
        box.left < Math.max(0, outer.left) - 0.5 || box.top < Math.max(0, outer.top) - 0.5 ||
        box.right > Math.min(innerWidth, outer.right) + 0.5 || box.bottom > Math.min(innerHeight, outer.bottom) + 0.5 ||
        !host.contains(document.elementFromPoint(box.left + box.width / 2, box.top + box.height / 2))) {
      whole = true;
      return;
    }
    const left = Math.max(0, Math.round(box.left * scale));
    const top = Math.max(0, Math.round(box.top * scale));
    const rect: Rect = [left, top, Math.round(Math.min(innerWidth, box.right) * scale) - left,
      Math.round(Math.min(innerHeight, box.bottom) * scale) - top];
    const service = core.coreService;
    const modes = service.decPrivateModes;
    // DEC 2026 的一批光标移动与清屏必须一起提交。
    if (modes.synchronizedOutput) {
      whole = true;
      return cached?.rect.every((n, i) => n === rect[i]) ? cached : undefined;
    }

    const buffer = term.buffer.active;
    const alternate = buffer.type === "alternate";
    const options = term.options;
    const colors = core._themeService.colors;
    const focused = document.activeElement === term.textarea && document.hasFocus();
    const y = buffer.baseY + buffer.cursorY - buffer.viewportY;
    const x = Math.min(term.cols - 1, buffer.cursorX);
    const preedit = host.querySelector<HTMLElement>(".composition-view.active")?.textContent?.replace(/[\r\n]/g, " ");
    const showCursor = !preedit && !service.isCursorHidden && service.isCursorInitialized && y >= 0 && y < term.rows;
    const cursorStyle = focused ? modes.cursorStyle ?? options.cursorStyle ?? "block" : options.cursorInactiveStyle ?? "outline";
    const blink = showCursor && focused && (modes.cursorBlink ?? options.cursorBlink);
    const selection = term.getSelectionPosition();
    const spans = selectionSpans(term, selection, rectangular, extended);
    const tint = (focused ? colors.selectionBackgroundTransparent : colors.selectionInactiveBackgroundTransparent).rgba;
    if (tint & 255) selectionTint = tint;
    if (previousTop !== buffer.viewportY || cached?.alternate !== alternate || cached.cols !== term.cols ||
        cached.rows.length !== term.rows) whole = true;
    if (whole) blinking.clear();
    dirty.add(y);
    dirty.add(previousCursor);
    if (previousLink !== link) {
      for (const range of [previousLink, link]) {
        if (range) for (let i = Math.max(0, range.y1); i <= Math.min(term.rows - 1, range.y2); i++) dirty.add(i);
      }
    }
    for (const row of previousSelection.keys()) dirty.add(row);
    for (const row of spans.keys()) dirty.add(row);
    const rows = Array.from({ length: term.rows }, (_, row) => {
      if (!whole && cached && !dirty.has(row)) return cached.rows[row];
      const line = buffer.getLine(buffer.viewportY + row);
      if (!line) return [];
      blinking.delete(row);
      return terminalRuns(line, {
        colors, bright: options.drawBoldTextInBrightColors !== false,
        selection: spans.get(row), selectionTint,
        selectionForeground: extended ? colors.selectionForeground?.rgba : undefined,
        cursor: y === row && showCursor && !(blink && cursorOff) ? { column: x, style: cursorFlags[cursorStyle] } : undefined,
        link: link && row >= link.y1 && row <= link.y2 ? [row === link.y1 ? link.x1 : 0, row === link.y2 ? link.x2 : term.cols] : undefined,
        blinkOff, markBlink: () => blinking.add(row),
      });
    });
    if (!timer && (blink || blinking.size)) {
      timer = window.setTimeout(() => {
        timer = 0;
        cursorOff = !cursorOff;
        blinkOff = !blinkOff;
        for (const row of blinking) dirty.add(row);
        notify();
      }, 600);
    }
    previousTop = buffer.viewportY;
    previousCursor = y;
    previousLink = link;
    previousSelection = spans;
    dirty.clear();
    whole = false;
    cached = {
      rect, cols: term.cols, rows, font: Math.max(1, Math.round(term.options.fontSize * scale)),
      background: colors.background.rgba, foreground: colors.foreground.rgba,
      preedit: preedit && y >= 0 && y < term.rows ? [x, y, preedit] : undefined,
      alternate, scrolled: buffer.baseY !== buffer.viewportY, selected: spans.size > 0,
    };
    return cached;
  };
  const source = { read, present };
  workspaceTerminals.set(host, source);
  host.dataset.gpuiTerminal = "";
  signal.addEventListener("abort", () => {
    clearTimeout(timer);
    handles.forEach((handle) => handle?.dispose());
    present(false);
    workspaceTerminals.delete(host);
    delete host.dataset.gpuiTerminal;
    window.dispatchEvent(new Event(TERMINAL_FRAME));
  }, { once: true });
  notify();
}
