import { useMemo } from "react";
import { useTranslation } from "react-i18next";
import { Compartment, EditorState, type Extension } from "@codemirror/state";
import { drawSelection, EditorView, keymap, lineNumbers } from "@codemirror/view";
import { defaultKeymap } from "@codemirror/commands";
import { bracketMatching, HighlightStyle, LanguageDescription, syntaxHighlighting } from "@codemirror/language";
import { languages } from "@codemirror/language-data";
import { gotoLine, highlightSelectionMatches, openSearchPanel, search, searchKeymap } from "@codemirror/search";
import { tags } from "@lezer/highlight";
import { stickyScroll } from "./stickyScroll";

const krosnaCodeHighlightStyle = syntaxHighlighting(
  HighlightStyle.define([
    { tag: [tags.keyword, tags.operatorKeyword, tags.modifier, tags.controlKeyword], color: "var(--cs-code-keyword)" },
    { tag: [tags.string, tags.special(tags.string), tags.regexp], color: "var(--cs-code-string)" },
    { tag: [tags.number, tags.integer, tags.float, tags.bool, tags.null], color: "var(--cs-code-number)" },
    { tag: [tags.typeName, tags.className, tags.namespace], color: "var(--cs-code-type)" },
    { tag: [tags.function(tags.variableName), tags.function(tags.propertyName)], color: "var(--cs-code-function)" },
    { tag: [tags.meta, tags.annotation, tags.attributeName], color: "var(--cs-code-annotation)" },
    { tag: [tags.tagName], color: "var(--cs-code-keyword)" },
    { tag: [tags.propertyName, tags.definition(tags.propertyName)], color: "var(--cs-code-type)" },
    { tag: [tags.comment, tags.lineComment, tags.blockComment], color: "var(--cs-code-comment)", fontStyle: "italic" },
    { tag: tags.heading, fontWeight: "600", color: "var(--cs-text-primary)" },
    { tag: tags.strong, fontWeight: "600" },
    { tag: tags.emphasis, fontStyle: "italic" },
    { tag: tags.link, color: "var(--cs-primary)", textDecoration: "underline" },
  ]),
);

const codeTheme = EditorView.theme({
  "&": {
    height: "100%",
    backgroundColor: "var(--cs-bg-card-solid)",
    color: "var(--cs-text-primary)",
    fontSize: "inherit",
    fontFamily: "var(--font-mono)",
  },
  "&.cm-focused": {
    outline: "none",
  },
  ".cm-scroller": {
    overflow: "auto",
    fontFamily: "var(--font-mono)",
    lineHeight: "1.55",
    overscrollBehavior: "contain",
  },
  ".cm-content": {
    padding: "10px 0 18vh",
    caretColor: "var(--cs-primary)",
    fontVariantNumeric: "tabular-nums",
  },
  ".cm-line": {
    padding: "0 14px",
  },
  ".cm-gutters": {
    backgroundColor: "var(--cs-bg-card-solid)",
    color: "var(--cs-text-tertiary)",
    borderRight: "1px solid var(--cs-border-sidebar)",
    userSelect: "none",
  },
  ".cm-lineNumbers .cm-gutterElement": {
    padding: "0 10px 0 12px",
    minWidth: "42px",
    fontVariantNumeric: "tabular-nums",
  },
  ".cm-foldGutter .cm-gutterElement": {
    padding: "0 4px",
  },
  ".cm-activeLine, .cm-activeLineGutter": {
    backgroundColor: "transparent",
  },
  "&.cm-focused .cm-activeLine": {
    backgroundColor: "color-mix(in srgb, var(--cs-bg-hover) 52%, transparent)",
  },
  "&.cm-focused .cm-activeLineGutter": {
    backgroundColor: "color-mix(in srgb, var(--cs-bg-hover) 72%, transparent)",
    color: "var(--cs-text-primary)",
  },
  ".cm-selectionBackground, &.cm-focused .cm-selectionBackground, .cm-content ::selection": {
    backgroundColor: "var(--cs-bg-active)",
  },
  ".cm-cursor, .cm-dropCursor": {
    borderLeftColor: "var(--cs-primary)",
    borderLeftWidth: "1.5px",
  },
  ".cm-matchingBracket": {
    backgroundColor: "var(--cs-primary-light)",
    outline: "1px solid var(--cs-primary)",
  },
  ".cm-selectionMatch": {
    backgroundColor: "color-mix(in srgb, var(--cs-primary) 14%, transparent)",
  },
  ".cm-panels": {
    backgroundColor: "var(--cs-bg-elevated)",
    color: "var(--cs-text-primary)",
    borderBottom: "1px solid var(--cs-border-sidebar)",
  },
  ".cm-panel.cm-search": {
    padding: "6px 32px 6px 10px",
    fontFamily: "system-ui, sans-serif",
    fontSize: "12px",
  },
  ".cm-panels input.cm-textfield, .cm-panels button.cm-button": {
    backgroundColor: "var(--cs-bg-card-solid)",
    color: "var(--cs-text-primary)",
    border: "1px solid var(--cs-border)",
    borderRadius: "var(--cs-radius-control, 6px)",
    padding: "3px 8px",
    minHeight: "26px",
    font: "inherit",
    backgroundImage: "none",
  },
  ".cm-panel.cm-search input.cm-textfield": {
    width: "min(200px, 95%)",
    fontFamily: "var(--font-mono)",
  },
  ".cm-panels button.cm-button:hover": {
    backgroundColor: "var(--cs-bg-hover)",
  },

  ".cm-nonmatchingBracket": {
    backgroundColor: "var(--cs-danger-hover)",
    outline: "1px solid var(--cs-danger)",
  },
  ".cm-searchMatch": {
    backgroundColor: "color-mix(in srgb, var(--cs-warning) 20%, transparent)",
    borderRadius: "2px",
  },
  ".cm-searchMatch.cm-searchMatch-selected": {
    outline: "2px solid var(--cs-primary)",
    backgroundColor: "var(--cs-primary-light)",
  },
  ".cm-panels :focus-visible": {
    outline: "2px solid var(--cs-focus-ring)",
    outlineOffset: "1px",
  },
  ".cm-panel.cm-search input[type=checkbox]": {
    accentColor: "var(--cs-primary)",
    verticalAlign: "middle",
    marginInlineEnd: "4px",
  },
  ".cm-panel.cm-search button[name=close]": {
    color: "var(--cs-text-secondary)",
    borderRadius: "var(--cs-radius-control)",
    fontSize: "18px",
    right: "5px",
    top: "5px",
    width: "24px",
    height: "24px",
    cursor: "pointer",
  },
  ".cm-panel.cm-search button[name=close]:hover": { background: "var(--cs-bg-hover)" },
  ".cm-panel.cm-search label, .cm-panel.cm-search button": { cursor: "pointer" },
  ".cm-foldPlaceholder": {
    color: "var(--cs-text-secondary)",
    background: "var(--cs-bg-active)",
    border: "none",
    borderRadius: "3px",
    padding: "0 5px",
  },
});

const searchPhrases = [
  "Find", "Replace", "next", "previous", "all", "match case", "regexp", "by word", "replace",
  "replace all", "close", "current match", "on line", "replaced match on line $", "replaced $ matches",
  "Go to line", "go", "$ unchanged lines",
];

export function useSearchPhrases() {
  const { t } = useTranslation();
  return useMemo(() => EditorState.phrases.of(Object.fromEntries(
    searchPhrases.map((phrase) => [phrase, t("fileTabs.markdownSearch." + phrase, { defaultValue: phrase })]),
  )), [t]);
}

export function accessMode(readOnly: boolean) {
  return [
    EditorState.readOnly.of(readOnly),
    EditorView.editable.of(!readOnly),
    EditorView.contentAttributes.of({ "aria-readonly": String(readOnly), tabindex: "0" }),
  ];
}

export const codeExtensions: Extension = [
  codeTheme,
  stickyScroll,
  krosnaCodeHighlightStyle,
  EditorState.tabSize.of(2),
  EditorState.allowMultipleSelections.of(true),
  lineNumbers(),
  drawSelection(),
  bracketMatching(),
  highlightSelectionMatches(),
  search({ top: true }),
  keymap.of([
    { key: "Mod-g", run: gotoLine },
    {
      key: "Mod-h",
      scope: "editor search-panel",
      run(view) {
        openSearchPanel(view);
        view.dom.querySelector<HTMLInputElement>(".cm-search input[name=replace]")?.focus();
        return true;
      },
    },
    ...searchKeymap,
    ...defaultKeymap,
  ]),
];

export const syntax = new Compartment();

export function matchLanguage(filePath: string) {
  return LanguageDescription.matchFilename(languages, filePath);
}

// Syntax chunks can arrive after switching tabs. Never install one into a stale view.
export function loadSyntax(language: LanguageDescription | null, views: EditorView[]) {
  let disposed = false;
  if (language && !language.support) {
    void language.load().then((support) => {
      if (disposed) return;
      for (const view of views) view.dispatch({ effects: syntax.reconfigure(support) });
    }).catch((error) => {
      if (!disposed) console.warn("Could not load editor language", language.name, error);
    });
  }
  return () => { disposed = true; };
}
