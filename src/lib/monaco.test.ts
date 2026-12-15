import { afterEach, describe, expect, it, vi } from "vitest";
import * as monaco from "./monacoRuntime";
import themeCss from "../styles/themes.css?raw";
vi.mock("./monacoRuntime", () => ({
  editor: { defineTheme: vi.fn(), setTheme: vi.fn(), remeasureFonts: vi.fn() },
  languages: { onLanguage: vi.fn(), setMonarchTokensProvider: vi.fn() },
}));

import { getMonacoThemeName, getMonacoTypography, observeMonacoFonts, observeMonacoTheme } from "./monaco";

afterEach(() => { vi.unstubAllGlobals(); vi.clearAllMocks(); });

function mockThemeStyles(theme: string) {
  const block = themeCss.match(new RegExp(`\\[data-theme="${theme}"\\] \\{([^}]+)\\}`))?.[1];
  if (!block) throw new Error(`Missing theme: ${theme}`);
  vi.stubGlobal("document", { documentElement: {} });
  vi.stubGlobal("getComputedStyle", () => ({
    getPropertyValue: (key: string) => block.match(new RegExp(`^\\s*${key}:\\s*([^;]+)`, "m"))?.[1] ?? "",
  }));
}

describe("getMonacoTypography", () => {
  it("disables programming ligatures to avoid WebView2 operator rendering artifacts", () => {
    expect(getMonacoTypography(14)).toMatchObject({
      fontSize: 14,
      fontLigatures: false,
    });
  });
});

it("keeps theme lookup safe without a browser", () => {
  expect(getMonacoThemeName(false)).toBe("vs");
  expect(getMonacoThemeName(true)).toBe("vs-dark");
});

it("inherits base token colors when theme CSS is missing or incomplete", () => {
  vi.stubGlobal("document", { documentElement: {} });
  vi.stubGlobal("getComputedStyle", () => ({
    getPropertyValue: (key: string) => key === "--cs-code-keyword" ? "#123456" : "",
  }));
  expect(getMonacoThemeName(false)).toBe("krosna-light");
  const definition = vi.mocked(monaco.editor.defineTheme).mock.calls[0][1];
  expect(definition.rules).toEqual([
    { token: "keyword", foreground: "123456" },
    { token: "tag", foreground: "123456" },
  ]);
});

it("expands minified CSS colors before passing token and surface colors to Monaco", () => {
  const colors: Record<string, string> = {
    "--cs-code-keyword": "#abc", "--cs-code-comment": "#abcd",
    "--cs-text-primary": "#fff", "--cs-bg-card-solid": "#000", "--cs-primary": "#09f",
  };
  vi.stubGlobal("document", { documentElement: {} });
  vi.stubGlobal("getComputedStyle", () => ({ getPropertyValue: (key: string) => colors[key] ?? "" }));
  getMonacoThemeName(true);
  const definition = vi.mocked(monaco.editor.defineTheme).mock.calls[0][1];
  expect(definition.rules).toContainEqual({ token: "keyword", foreground: "aabbcc" });
  expect(definition.rules).toContainEqual({ token: "comment", foreground: "aabbccdd", fontStyle: "" });
  expect(definition.colors["editor.foreground"]).toBe("#ffffff");
  expect(definition.colors["editor.background"]).toBe("#000000");
  expect(definition.colors["editor.selectionBackground"]).toBe("#0099ff30");
});

it.each(["light-glass", "light-warm", "dark-starry", "dark-mocha"])("uses %s colors for readable code, guides and highlights", (theme) => {
  mockThemeStyles(theme);
  getMonacoThemeName(theme.startsWith("dark"));
  const definition = vi.mocked(monaco.editor.defineTheme).mock.calls[0][1];
  expect(definition.rules).toContainEqual(expect.objectContaining({ token: "comment", fontStyle: "" }));
  expect(definition.colors["editor.background"]).toMatch(/^#[\da-f]{6}$/i);
  expect(definition.colors["editorIndentGuide.background1"]).toMatch(/^#[\da-f]{6}CC$/i);
  expect(definition.colors["editor.selectionHighlightBackground"]).toMatch(/^#[\da-f]{6}18$/i);
  expect(definition.colors["diffEditor.insertedLineBackground"]).toMatch(/^#[\da-f]{8}$/i);
  expect(definition.colors["diffEditor.removedLineBackground"]).toMatch(/^#[\da-f]{8}$/i);
  expect(definition.colors["diffEditor.unchangedRegionBackground"]).toMatch(/^#[\da-f]{6}$/i);
  expect(definition.colors["diffEditor.unchangedRegionForeground"]).toMatch(/^#[\da-f]{6}$/i);
  expect(definition.colors["diffEditor.unchangedRegionShadow"]).toBe("#00000000");
});

it("refreshes Monaco after the CSS theme changes within the same color category", () => {
  mockThemeStyles("light-glass");
  let refresh = () => {};
  const observe = vi.fn();
  const disconnect = vi.fn();
  vi.stubGlobal("MutationObserver", class {
    constructor(callback: () => void) { refresh = callback; }
    observe = observe;
    disconnect = disconnect;
  });
  const subscription = observeMonacoTheme(false);
  const initial = vi.mocked(monaco.editor.defineTheme).mock.calls[0][1].colors["editor.background"];
  mockThemeStyles("light-warm");
  refresh();
  const updated = vi.mocked(monaco.editor.defineTheme).mock.calls[1][1].colors["editor.background"];
  expect(updated).not.toBe(initial);
  expect(monaco.editor.setTheme).toHaveBeenLastCalledWith("krosna-light");
  expect(observe).toHaveBeenCalledWith(expect.any(Object), { attributes: true, attributeFilter: ["data-theme"] });
  subscription.dispose();
  expect(disconnect).toHaveBeenCalledOnce();
});

describe("observeMonacoFonts", () => {
  it("remeasures Monaco fonts once Geist Mono finishes loading asynchronously", async () => {
    let loaded = false;
    let resolveLoad = () => {};
    const loadPromise = new Promise<void>((resolve) => { resolveLoad = resolve; });
    const listeners = new Map<string, () => void>();
    const fonts = {
      check: vi.fn(() => loaded),
      load: vi.fn(() => loadPromise),
      ready: Promise.resolve(),
      addEventListener: vi.fn((event: string, fn: () => void) => listeners.set(event, fn)),
      removeEventListener: vi.fn((event: string) => listeners.delete(event)),
    };
    vi.stubGlobal("document", { fonts });

    const subscription = observeMonacoFonts();
    await Promise.resolve();
    expect(monaco.editor.remeasureFonts).not.toHaveBeenCalled();

    loaded = true;
    resolveLoad();
    await loadPromise;
    await Promise.resolve();
    expect(monaco.editor.remeasureFonts).toHaveBeenCalledTimes(1);

    // Subsequent observers on the same FontFaceSet should not spuriously remeasure.
    const second = observeMonacoFonts();
    expect(monaco.editor.remeasureFonts).toHaveBeenCalledTimes(1);

    // Explicit loadingdone events still trigger remeasurement for newly loaded faces.
    listeners.get("loadingdone")?.();
    expect(monaco.editor.remeasureFonts).toHaveBeenCalledTimes(2);

    subscription.dispose();
    second.dispose();
    expect(fonts.removeEventListener).toHaveBeenCalled();
  });

  it("remeasures once immediately when Geist Mono loaded before observer attached", () => {
    const fonts = {
      check: vi.fn(() => true),
      load: vi.fn(),
      ready: Promise.resolve(),
      addEventListener: vi.fn(),
      removeEventListener: vi.fn(),
    };
    vi.stubGlobal("document", { fonts });

    const first = observeMonacoFonts();
    expect(monaco.editor.remeasureFonts).toHaveBeenCalledTimes(1);
    const second = observeMonacoFonts();
    expect(monaco.editor.remeasureFonts).toHaveBeenCalledTimes(1);

    first.dispose();
    second.dispose();
  });
});
