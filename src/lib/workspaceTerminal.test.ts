import { Terminal } from "@xterm/xterm";
import { expect, it, vi } from "vitest";
import { initializePtyTextLayout } from "./terminalTextLayout";
import { CellStyle, registerWorkspaceTerminal, terminalRuns, workspaceTerminals, type TerminalColors } from "./workspaceTerminal";

const colors: TerminalColors = {
  foreground: { rgba: 0x101010ff }, background: { rgba: 0xffffffff },
  ansi: Array.from({ length: 256 }, (_, i) => ({ rgba: i === 9 ? 0x900000ff : 0x780000ff })),
  cursor: { rgba: 0x121266ff }, cursorAccent: { rgba: 0xffffffff },
  selectionBackgroundTransparent: { rgba: 0x00337255 },
  selectionInactiveBackgroundTransparent: { rgba: 0x00337244 },
};
const state = { colors, bright: true, selectionTint: 0x00337255, blinkOff: false };
const write = (term: Terminal, data: string) => new Promise<void>((done) => term.write(data, done));

async function row(input: string, extra: Partial<Parameters<typeof terminalRuns>[1]> = {}) {
  const term = new Terminal({ rows: 2, cols: 50 });
  try {
    initializePtyTextLayout(term);
    await write(term, input);
    const line = term.buffer.active.getLine(0);
    if (!line) throw new Error("missing row");
    return terminalRuns(line, { ...state, ...extra });
  } finally { term.dispose(); }
}

it("keeps Chinese, combining marks and joined emoji on their assigned columns", async () => {
  const runs = await row("你好e\u0301👩‍💻ok");
  expect(runs.map(([x, width, , , , , text]) => [x, width, text])).toEqual([
    [0, 4, "你好"], [4, 1, "e\u0301"], [5, 2, "👩‍💻"], [7, 2, "ok"],
  ]);
  expect(runs[2][4]).toBe(CellStyle.wide | CellStyle.cluster);
});

it("resolves bright ANSI and true color without losing positions", async () => {
  const runs = await row("  A  B\x1b[1;31mOK\x1b[0;38;2;1;2;3m!");
  expect(runs.map((r) => r[0])).toEqual([2, 5, 6, 8]);
  expect(runs[2][2]).toBe(colors.ansi[9].rgba);
  expect(runs[3][2]).toBe(0x010203ff);
  expect((await row("\x1b[1;31mA", { bright: false }))[0][2]).toBe(colors.ansi[1].rgba);
  expect((await row("\x1b[38;5;202mx"))[0][2]).toBe(colors.ansi[202].rgba);
});

it("never serializes invisible text, including with selection or inverse", async () => {
  const runs = await row("\x1b[7;8msecret\x1b[0mvisible", { selection: [0, 6] });
  expect(JSON.stringify(runs)).not.toContain("secret");
  expect(runs.at(-1)?.[6]).toBe("visible");
});

it("renders background-only cells, decorations, blink and contrast correction", async () => {
  expect(await row("   ")).toEqual([]);
  expect((await row("\x1b[41m   "))[0].slice(0, 4)).toEqual([0, 3, colors.foreground.rgba, colors.ansi[1].rgba]);
  const runs = await row("\x1b[3;4;9;53m中文");
  expect(runs[0][4]).toBe(CellStyle.italic | CellStyle.underline | CellStyle.strike | CellStyle.overline | CellStyle.wide);
  expect((await row("\x1b[5mhide", { blinkOff: true })).every((r) => !r[6])).toBe(true);
  expect((await row("\x1b[38;2;250;250;250mlow"))[0][2]).not.toBe(0xfafafaff);
});

it("splits link, block cursor and wide selection on cell boundaries", async () => {
  const runs = await row("链接abc", { link: [0, 2], selection: [3, 4], cursor: { column: 5, style: CellStyle.block } });
  expect(runs[0][4] & CellStyle.underline).toBeTruthy();
  expect(runs[1][3]).not.toBe(colors.background.rgba);
  expect(runs.find((r) => r[0] === 5)?.slice(2, 4)).toEqual([colors.cursorAccent.rgba, colors.cursor.rgba]);
  expect((await row("", { cursor: { column: 10, style: CellStyle.bar } }))[0][0]).toBe(10);
});

it("follows live output, selection, cursor visibility, scrollback, alternate screen and handoff", async () => {
  const term = new Terminal({ rows: 4, cols: 20, fontSize: 14 });
  initializePtyTextLayout(term);
  const controller = new AbortController();
  const box = { left: 10, right: 170, top: 20, bottom: 100, width: 160, height: 80 };
  let composition = "";
  const host = Object.assign(new EventTarget(), {
    dataset: {}, getBoundingClientRect: () => box, matches: () => true, contains: () => true,
    querySelector: (name: string) => name === ".xterm-screen" ? { getBoundingClientRect: () => box }
      : composition ? { textContent: composition } : null,
  }) as unknown as HTMLElement;
  const draw = vi.fn();
  const renderer = { renderRows: draw };
  const event = () => ({ dispose: vi.fn() });
  let render: (redraw: { start: number; end: number }) => void = () => {};
  const core = (term as unknown as { _core: { coreService: { isCursorInitialized: boolean } } })._core;
  try {
    await write(term, "history\r\nA\r\nB\r\n中文\r\ninput");
    vi.stubGlobal("window", Object.assign(new EventTarget(), { setTimeout }));
    vi.stubGlobal("innerHeight", 100);
    vi.stubGlobal("innerWidth", 170);
    vi.stubGlobal("document", { elementFromPoint: () => host, hasFocus: () => true });
    const selection = vi.spyOn(term, "getSelectionPosition").mockReturnValue(undefined);
    vi.spyOn(term, "refresh").mockImplementation(() => {});
    core.coreService.isCursorInitialized = true;
    Object.assign(core, {
      _themeService: { colors, onChangeColors: event },
      _renderService: { _renderer: { value: renderer }, onRender: (fn: typeof render) => { render = fn; return event(); },
        refreshRows: vi.fn(), handleCursorMove: vi.fn() },
      _selectionService: { onRequestRedraw: event, refresh: vi.fn(), clearSelection: vi.fn() },
    });
    registerWorkspaceTerminal(host, term, controller.signal);
    const source = workspaceTerminals.get(host)!;
    const read = () => source.read(1.25)!;
    expect(read().rect).toEqual([13, 25, 200, 100]);
    expect(read().rows.flat().map((r) => r[6]).join("")).toBe("AB中文input");
    expect(read().rows[3].some((r) => r[4] & CellStyle.block)).toBe(true);
    composition = "nihao";
    expect(read().preedit).toEqual([5, 3, composition]);
    expect(read().rows[3].some((r) => r[4] & CellStyle.block)).toBe(false);
    composition = "";
    source.present(true);
    renderer.renderRows();
    expect(draw).not.toHaveBeenCalled();
    selection.mockReturnValueOnce({ start: { x: 0, y: 3 }, end: { x: 4, y: 3 } });
    expect(read().selected).toBe(true);
    await write(term, "\x1b[?2026h\x1b[?25l!");
    expect(read().rows[3].map((r) => r[6]).join("")).toBe("input");
    await write(term, "\x1b[?2026l");
    render({ start: 3, end: 3 });
    expect(read().rows[3].some((r) => r[4] & CellStyle.block)).toBe(false);
    expect(read().rows[3].map((r) => r[6]).join("")).toBe("input!");
    term.scrollToTop();
    expect(read().rows[0][0][6]).toBe("history");
    await write(term, "\x1b[?1049h\x1b[H你好");
    expect(read().alternate).toBe(true);
    expect(read().rows[0][0][6]).toBe("你好");
    controller.abort();
    expect(renderer.renderRows).toBe(draw);
    expect(workspaceTerminals.has(host)).toBe(false);
  } finally {
    controller.abort();
    vi.unstubAllGlobals();
    vi.restoreAllMocks();
    term.dispose();
  }
});
