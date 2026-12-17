import ansi from "./terminalAnsi.json";
import type { ITheme } from "@xterm/xterm";
import type { ThemeMode } from "@/store";

// 英文保留等宽排版；中文使用界面无衬线字体，避免 monospace 回退到宋体。
export const TERMINAL_FONT_FAMILY =
  "'Cascadia Code', 'Fira Code', Consolas, 'PingFang SC', 'Microsoft YaHei UI', 'Microsoft YaHei', 'Noto Sans CJK SC', sans-serif";

export const TERMINAL_MINIMUM_CONTRAST_RATIO = 4.5;

export type TerminalColorScheme = "light" | "dark";

export interface TerminalThemeConfig {
  colorScheme: TerminalColorScheme;
  cssBackground: string;
  minimumContrastRatio: number;
  theme: ITheme;
}

export const TERMINAL_THEMES: Record<ThemeMode, TerminalThemeConfig> = {
  "dark-starry": {
    colorScheme: "dark",
    cssBackground: "#1e232d",
    minimumContrastRatio: TERMINAL_MINIMUM_CONTRAST_RATIO,
    theme: {
      background: "#1e232d",
      foreground: "#e4edf9",
      cursor: "#8198ff",
      cursorAccent: "#1e232d",
      selectionBackground: "rgba(129,152,255,0.22)",
      selectionForeground: "#e4edf9",
      scrollbarSliderBackground: "rgba(219,228,240,0.2)",
      scrollbarSliderHoverBackground: "rgba(219,228,240,0.38)",
      scrollbarSliderActiveBackground: "rgba(219,228,240,0.52)",
      ...ansi["dark-starry"],
    },
  },
  "dark-mocha": {
    colorScheme: "dark",
    cssBackground: "#2b2521",
    minimumContrastRatio: TERMINAL_MINIMUM_CONTRAST_RATIO,
    theme: {
      background: "#2b2521",
      foreground: "#f3e5d6",
      cursor: "#f5bd69",
      cursorAccent: "#2b2521",
      selectionBackground: "rgba(245,189,105,0.2)",
      selectionForeground: "#f3e5d6",
      scrollbarSliderBackground: "rgba(205,214,244,0.2)",
      scrollbarSliderHoverBackground: "rgba(205,214,244,0.38)",
      scrollbarSliderActiveBackground: "rgba(205,214,244,0.52)",
      ...ansi["dark-mocha"],
    },
  },
  "light-glass": {
    colorScheme: "light",
    cssBackground: "#ffffff",
    minimumContrastRatio: TERMINAL_MINIMUM_CONTRAST_RATIO,
    theme: {
      background: "#ffffff",
      foreground: "#20242c",
      cursor: "#4263eb",
      cursorAccent: "#ffffff",
      selectionBackground: "rgba(66,99,235,0.16)",
      selectionForeground: "#20242c",
      scrollbarSliderBackground: "rgba(31,42,68,0.18)",
      scrollbarSliderHoverBackground: "rgba(31,42,68,0.32)",
      scrollbarSliderActiveBackground: "rgba(31,42,68,0.48)",
      ...ansi["light-glass"],
    },
  },
  "light-warm": {
    colorScheme: "light",
    cssBackground: "#fffcf6",
    minimumContrastRatio: TERMINAL_MINIMUM_CONTRAST_RATIO,
    theme: {
      background: "#fffcf6",
      foreground: "#30271f",
      cursor: "#a75d2b",
      cursorAccent: "#ffffff",
      selectionBackground: "rgba(167,93,43,0.15)",
      selectionForeground: "#30271f",
      scrollbarSliderBackground: "rgba(61,50,40,0.18)",
      scrollbarSliderHoverBackground: "rgba(61,50,40,0.32)",
      scrollbarSliderActiveBackground: "rgba(61,50,40,0.48)",
      ...ansi["light-warm"],
    },
  },
};

export function getTerminalTheme(theme: ThemeMode): TerminalThemeConfig {
  return TERMINAL_THEMES[theme];
}
