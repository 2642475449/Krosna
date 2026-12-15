import type { TableSheetPayload } from "@/types";

const MAX_DELIMITED_ROWS = 50_000;
const MAX_DELIMITED_COLS = 512;

export function columnName(index: number): string {
  let name = "";
  let n = index + 1;
  while (n > 0) {
    n -= 1;
    name = String.fromCharCode(65 + (n % 26)) + name;
    n = Math.floor(n / 26);
  }
  return name;
}

export function isNumericCell(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed) return false;
  const cleaned = (trimmed.endsWith("%") ? trimmed.slice(0, -1) : trimmed).replaceAll(",", "");
  if (!cleaned) return false;
  const num = Number(cleaned);
  return Number.isFinite(num);
}

export function sniffDelimitedSeparator(text: string): string {
  const counts: Array<[string, number]> = [
    [",", 0],
    ["\t", 0],
    [";", 0],
  ];
  let quoted = false;
  for (let i = 0; i < text.length; i++) {
    const ch = text[i];
    if (ch === '"') {
      quoted = !quoted;
    } else if (!quoted && (ch === "\n" || ch === "\r")) {
      break;
    } else if (!quoted) {
      const slot = counts.find(([sep]) => sep === ch);
      if (slot) slot[1] += 1;
    }
  }
  return counts.reduce((best, item) => (item[1] > best[1] ? item : best), [",", 0])[0];
}

export function parseDelimitedSheet(
  rawText: string,
  forcedDelimiter?: string,
): TableSheetPayload {
  const text = rawText.startsWith("\uFEFF") ? rawText.slice(1) : rawText;
  const delimiter = forcedDelimiter ?? sniffDelimitedSeparator(text);

  const rows: string[][] = [];
  let currentRow: string[] = [];
  let field = "";
  let quoted = false;
  let closing = false;
  let afterCr = false;
  let truncated = false;
  let columns = 0;

  for (let i = 0; i < text.length; i++) {
    const c = text[i];
    if (closing) {
      closing = false;
      if (c === '"') {
        field += '"';
        continue;
      }
      quoted = false;
    }
    if (quoted) {
      if (c === '"') {
        closing = true;
      } else {
        field += c;
      }
      continue;
    }
    if (afterCr) {
      afterCr = false;
      if (c === "\n") continue;
    }
    if (rows.length >= MAX_DELIMITED_ROWS) {
      truncated = true;
      break;
    }
    if (c === '"' && field.length === 0) {
      quoted = true;
    } else if (c === "\n" || c === "\r") {
      afterCr = c === "\r";
      if (currentRow.length < MAX_DELIMITED_COLS) {
        currentRow.push(field);
      } else {
        truncated = true;
      }
      field = "";
      while (currentRow.length > 0 && currentRow[currentRow.length - 1] === "") {
        currentRow.pop();
      }
      columns = Math.max(columns, currentRow.length);
      rows.push(currentRow);
      currentRow = [];
    } else if (c === delimiter) {
      if (currentRow.length < MAX_DELIMITED_COLS) {
        currentRow.push(field);
      } else {
        truncated = true;
      }
      field = "";
    } else {
      field += c;
    }
  }

  if (!truncated && (field.length > 0 || currentRow.length > 0)) {
    if (currentRow.length < MAX_DELIMITED_COLS) {
      currentRow.push(field);
    } else {
      truncated = true;
    }
    while (currentRow.length > 0 && currentRow[currentRow.length - 1] === "") {
      currentRow.pop();
    }
    columns = Math.max(columns, currentRow.length);
    rows.push(currentRow);
  }

  return {
    name: "",
    columns,
    rowCount: rows.length,
    rows,
    merges: [],
    truncated,
    delimiter,
  };
}

export interface TableSelection {
  anchorRow: number;
  anchorCol: number;
  headRow: number;
  headCol: number;
}

export function selectionBounds(sel: TableSelection) {
  return {
    top: Math.min(sel.anchorRow, sel.headRow),
    left: Math.min(sel.anchorCol, sel.headCol),
    bottom: Math.max(sel.anchorRow, sel.headRow),
    right: Math.max(sel.anchorCol, sel.headCol),
  };
}

export function formatSelectionAsTsv(sheet: TableSheetPayload, sel: TableSelection): string {
  const { top, left, bottom, right } = selectionBounds(sel);
  const lines: string[] = [];
  for (let r = top; r <= bottom && r < sheet.rows.length; r++) {
    const cells: string[] = [];
    const row = sheet.rows[r] ?? [];
    for (let c = left; c <= right; c++) {
      const value = row[c] ?? "";
      cells.push(value.includes("\t") || value.includes("\n") ? `"${value.replaceAll('"', '""')}"` : value);
    }
    lines.push(cells.join("\t"));
  }
  return lines.join("\n");
}
