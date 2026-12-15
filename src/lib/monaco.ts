import * as monaco from "@/lib/monacoRuntime";

export const MONACO_SCROLLBAR_OPTIONS = {
  overviewRulerBorder: false,
  scrollbar: {
    verticalScrollbarSize: 10,
    horizontalScrollbarSize: 10,
    verticalSliderSize: 6,
    horizontalSliderSize: 6,
    useShadows: false,
  },
} as const;

// Keep application-specific associations ahead of Monaco's bundled defaults.
const editorFileNames = new Map([
  [".gitignore", "shell"],
  ["gnumakefile", "makefile"],
  ["makefile", "makefile"],
]);

const editorExtensions = new Map([
  // These TextMate languages do not have their own Monaco file associations.
  [".cs", "csharp"],
  [".jsx", "jsx"],
  [".toml", "toml"],
  [".tsx", "tsx"],
  [".vue", "vue"],
  // Preserve existing associations and fill gaps in the bundled metadata.
  [".cfg", "ini"],
  [".conf", "ini"],
  [".cp", "cpp"],
  [".env", "shell"],
  [".h", "cpp"],
  [".pyi", "python"],
  [".zsh", "shell"],
]);

export function getMonacoLanguage(filePath: string): string {
  const normalizedPath = filePath.replace(/[\\/]+$/, "");
  const fileName = normalizedPath.split(/[\\/]/).pop()?.toLowerCase() ?? "";
  const languages = monaco.languages.getLanguages();
  const namedLanguage = editorFileNames.get(fileName)
    ?? languages.find(({ filenames }) => filenames?.some((name) => name.toLowerCase() === fileName))?.id;
  if (namedLanguage) return namedLanguage;

  const dot = fileName.lastIndexOf(".");
  const extension = dot < 0 ? "" : fileName.slice(dot);
  const override = editorExtensions.get(extension);
  if (override) return override;

  let bestMatch = { id: "plaintext", length: 0 };
  for (const language of languages) {
    for (const suffix of language.extensions ?? []) {
      if (suffix.length > bestMatch.length && fileName.endsWith(suffix.toLowerCase())) {
        bestMatch = { id: language.id, length: suffix.length };
      }
    }
  }
  return bestMatch.id;
}

export function getMonacoThemeName(isDark: boolean): string {
  if (typeof document === "undefined") return isDark ? "vs-dark" : "vs";
  const styles = getComputedStyle(document.documentElement);
  // Production CSS minification shortens #ffffff to #fff. Monaco's token
  // color parser (including editor.foreground) only accepts 6/8-digit hex.
  const expandHex = (value: string) => value.replace(/^#([\da-f]{3,4})$/i,
    (_match, digits: string) => `#${[...digits].map((digit) => digit + digit).join("")}`);
  const color = (key: string) => expandHex(styles.getPropertyValue(`--cs-code-${key}`).trim()).replace(/^#/, "");
  const surfaceColor = (key: string, alpha = "") => {
    const value = expandHex(styles.getPropertyValue(`--cs-${key}`).trim());
    return /^#[\da-f]{6}$/i.test(value) ? value + alpha : value;
  };
  const name = isDark ? "krosna-dark" : "krosna-light";
  monaco.editor.defineTheme(name, {
    base: isDark ? "vs-dark" : "vs", inherit: true,
    rules: [
      ...["keyword", "string", "number", "type", "function", "annotation"].map((token) => ({ token, foreground: color(token) })),
      { token: "comment", foreground: color("comment"), fontStyle: "" },
      { token: "constant", foreground: color("number") },
      { token: "property", foreground: color("annotation") },
      { token: "type.identifier", foreground: color("type") },
      { token: "tag", foreground: color("keyword") },
      { token: "attribute.name", foreground: color("annotation") },
    // A theme can be requested before CSS variables are available. Let the
    // base theme supply those tokens rather than passing invalid colors to Monaco.
    ].filter((rule) => /^(?:[\da-f]{6}|[\da-f]{8})$/i.test(rule.foreground)),
    colors: Object.fromEntries(Object.entries({
      "editor.background": surfaceColor("bg-card-solid"),
      "editor.foreground": surfaceColor("text-primary"),
      "editorLineNumber.foreground": surfaceColor("text-tertiary"),
      "editorLineNumber.activeForeground": surfaceColor("primary"),
      "editorCursor.foreground": surfaceColor("primary"),
      "editorIndentGuide.background1": surfaceColor("border", "CC"),
      "editorIndentGuide.activeBackground1": surfaceColor("primary", "80"),
      "editor.lineHighlightBackground": surfaceColor("primary", "0D"),
      "editor.lineHighlightBorder": surfaceColor("primary", "22"),
      "editor.selectionBackground": surfaceColor("primary", "30"),
      "editor.inactiveSelectionBackground": surfaceColor("primary", "18"),
      "editor.selectionHighlightBackground": surfaceColor("primary", "18"),
      "editor.wordHighlightBackground": surfaceColor("primary", "18"),
      "editor.wordHighlightStrongBackground": surfaceColor("primary", "25"),
      "editor.wordHighlightTextBackground": surfaceColor("primary", "18"),
      "diffEditor.insertedLineBackground": surfaceColor("diff-insert-line"),
      "diffEditor.insertedTextBackground": surfaceColor("diff-insert-word"),
      "diffEditor.removedLineBackground": surfaceColor("diff-delete-line"),
      "diffEditor.removedTextBackground": surfaceColor("diff-delete-word"),
      "diffEditor.diagonalFill": surfaceColor("diff-diagonal-fill"),
      "diffEditor.border": surfaceColor("border-sidebar"),
      "diffEditor.unchangedRegionBackground": surfaceColor("diff-unchanged-bg"),
      "diffEditor.unchangedRegionForeground": surfaceColor("diff-unchanged-fg"),
      "diffEditor.unchangedRegionShadow": "#00000000",
      "diffEditor.unchangedCodeBackground": surfaceColor("diff-unchanged-bg", "80"),
      "diffEditorGutter.insertedLineBackground": surfaceColor("diff-insert-line"),
      "diffEditorGutter.removedLineBackground": surfaceColor("diff-delete-line"),
      "diffEditorOverview.insertedForeground": surfaceColor("diff-stat-add", "B3"),
      "diffEditorOverview.removedForeground": surfaceColor("diff-stat-del", "B3"),
    }).filter(([, value]) => value)),
  });
  return name;
}

const MONACO_PRIMARY_FONT_SPEC = '400 14px "Geist Mono"';
const syncedFontSets = new WeakSet<object>();

/**
 * 监听自定义等宽字体（Geist Mono）加载完成并通知 Monaco 重新测量字宽。
 * 若 Monaco 在 webfont 尚未就绪时先缓存了回退字体的字宽，纯 ASCII 行的选区与光标会相对文本偏窄。
 */
export function observeMonacoFonts(): monaco.IDisposable {
  if (typeof document === "undefined" || !("fonts" in document) || !document.fonts) {
    return { dispose() {} };
  }
  const fonts = document.fonts;
  let disposed = false;

  const remeasure = () => {
    if (disposed) return;
    if (typeof monaco.editor.remeasureFonts === "function") {
      monaco.editor.remeasureFonts();
    }
  };

  const isPrimaryFontLoaded = () =>
    typeof fonts.check !== "function" || fonts.check(MONACO_PRIMARY_FONT_SPEC);

  const syncOnceLoaded = () => {
    if (disposed || syncedFontSets.has(fonts) || !isPrimaryFontLoaded()) return;
    syncedFontSets.add(fonts);
    remeasure();
  };

  const handleLoadingDone = () => {
    if (disposed) return;
    if (isPrimaryFontLoaded()) syncedFontSets.add(fonts);
    remeasure();
  };

  const hasAddListener = typeof fonts.addEventListener === "function";
  if (hasAddListener) {
    fonts.addEventListener("loadingdone", handleLoadingDone);
  }

  if (!syncedFontSets.has(fonts)) {
    if (isPrimaryFontLoaded()) {
      syncOnceLoaded();
    } else {
      if (typeof fonts.load === "function") {
        void fonts.load(MONACO_PRIMARY_FONT_SPEC).then(syncOnceLoaded).catch(() => {});
      }
      if (fonts.ready && typeof fonts.ready.then === "function") {
        void fonts.ready.then(syncOnceLoaded).catch(() => {});
      }
    }
  }

  return {
    dispose() {
      disposed = true;
      if (hasAddListener && typeof fonts.removeEventListener === "function") {
        fonts.removeEventListener("loadingdone", handleLoadingDone);
      }
    },
  };
}

/** 等应用实际更新 CSS 主题后再同步 Monaco，涵盖同为亮色/深色的主题切换。 */
export function observeMonacoTheme(isDark: boolean): monaco.IDisposable {
  if (typeof document === "undefined") return { dispose() {} };
  const refresh = () => monaco.editor.setTheme(getMonacoThemeName(isDark));
  const observer = new MutationObserver(refresh);
  observer.observe(document.documentElement, { attributes: true, attributeFilter: ["data-theme"] });
  refresh();
  const fontSubscription = observeMonacoFonts();
  return {
    dispose: () => {
      observer.disconnect();
      fontSubscription.dispose();
    },
  };
}

/**
 * Monaco 没有稳定的公共 API 用来移除内置命令面板 action，
 * 因此以实例级空操作覆盖默认 F1 快捷键。
 */
export function disableMonacoCommandPalette(
  editor: monaco.editor.IStandaloneCodeEditor,
  monacoApi: typeof monaco,
) {
  editor.addCommand(monacoApi.KeyCode.F1, () => {});
}

export function getMonacoTypography(fontSize: number) {
  return {
    fontFamily:
      "'Geist Mono', 'Cascadia Mono', 'SFMono-Regular', Consolas, 'Liberation Mono', Menlo, monospace",
    fontSize,
    fontWeight: "400",
    lineHeight: Math.round(fontSize * 1.55),
    // Geist Mono's programming ligatures can be rasterized as long horizontal
    // strokes by WebView2 at fractional display scales (for example !==/===).
    // Keep the source operators as individual glyphs for stable rendering.
    fontLigatures: false,
  };
}

let richTokensRegistered = false;
export function registerRichCodeTokens() {
  if (richTokensRegistered) return;
  richTokensRegistered = true;
  void import("./textmate").then(({ installTextmate }) => installTextmate(monaco))
    .catch((error: unknown) => { console.error("TextMate initialization failed", error); });
}
