import { describe, expect, it } from "vitest";
import {
  columnName,
  formatSelectionAsTsv,
  isNumericCell,
  parseDelimitedSheet,
} from "./tablePreview";
import {
  getPreviewKind,
  isDocxFile,
  isSpreadsheetFile,
  normalizePreviewMode,
  supportsPreviewModeToggle,
} from "./filePreviewMode";

describe("tablePreview helpers", () => {
  it("formats spreadsheet column letters like Excel", () => {
    expect(columnName(0)).toBe("A");
    expect(columnName(25)).toBe("Z");
    expect(columnName(26)).toBe("AA");
    expect(columnName(51)).toBe("AZ");
  });

  it("detects numeric cells including commas and percentages", () => {
    expect(isNumericCell("42")).toBe(true);
    expect(isNumericCell("1,234.50")).toBe(true);
    expect(isNumericCell("75.5%")).toBe(true);
    expect(isNumericCell("hello")).toBe(false);
    expect(isNumericCell("")).toBe(false);
  });

  it("parses quoted multiline CSV and formats TSV selections", () => {
    const sheet = parseDelimitedSheet('\uFEFFname,note,score\n"Alice","line 1\nline 2",99\nBob,ok,88');
    expect(sheet.delimiter).toBe(",");
    expect(sheet.columns).toBe(3);
    expect(sheet.rows[1]).toEqual(["Alice", "line 1\nline 2", "99"]);
    const tsv = formatSelectionAsTsv(sheet, {
      anchorRow: 1,
      anchorCol: 0,
      headRow: 2,
      headCol: 2,
    });
    expect(tsv).toBe('Alice\t"line 1\nline 2"\t99\nBob\tok\t88');
  });
});

describe("filePreviewMode helpers", () => {
  it("classifies previewable text, svg, table, and docx formats", () => {
    expect(getPreviewKind("README.md")).toBe("markdown");
    expect(getPreviewKind("diagram.svg")).toBe("svg");
    expect(getPreviewKind("metrics.csv")).toBe("table");
    expect(getPreviewKind("flow.mmd")).toBe("mermaid");
    expect(getPreviewKind("main.ts")).toBeNull();
    expect(supportsPreviewModeToggle("metrics.tsv")).toBe(true);
    expect(isDocxFile("spec.DOCX")).toBe(true);
    expect(isSpreadsheetFile("budget.xlsx")).toBe(true);
  });

  it("normalizes legacy edit mode to source", () => {
    expect(normalizePreviewMode("edit")).toBe("source");
    expect(normalizePreviewMode("source")).toBe("source");
    expect(normalizePreviewMode("split")).toBe("split");
    expect(normalizePreviewMode("preview")).toBe("preview");
    expect(normalizePreviewMode(undefined)).toBe("preview");
  });
});
