export type FilePreviewKind = "markdown" | "svg" | "table" | "mermaid";
export type FilePreviewMode = "source" | "split" | "preview";
export type LegacyCompatiblePreviewMode = FilePreviewMode | "edit";

const MARKDOWN_EXTENSIONS = new Set(["md", "markdown", "mdx"]);
const RASTER_IMAGE_EXTENSIONS = new Set(["png", "jpg", "jpeg", "gif", "webp", "bmp", "ico"]);
const DOCX_EXTENSIONS = new Set(["docx", "docm", "dotx", "dotm"]);
const SPREADSHEET_EXTENSIONS = new Set(["xlsx", "xlsm", "ods", "csv", "tsv"]);
const DELIMITED_TABLE_EXTENSIONS = new Set(["csv", "tsv"]);
const MERMAID_EXTENSIONS = new Set(["mmd", "mermaid"]);
const HTML_PAGE_EXTENSIONS = new Set(["html", "htm", "xhtml"]);

export function getPreviewFileExtension(path: string): string {
  const normalized = path.replace(/[\\/]+$/, "");
  const name = normalized.split(/[\\/]/).filter(Boolean).pop() ?? "";
  const dot = name.lastIndexOf(".");
  return dot > 0 ? name.slice(dot + 1).toLowerCase() : "";
}

export function normalizePreviewMode(mode?: string | null): FilePreviewMode {
  if (mode === "edit" || mode === "source") return "source";
  if (mode === "split") return "split";
  return "preview";
}

export function getPreviewKind(path: string): FilePreviewKind | null {
  const ext = getPreviewFileExtension(path);
  if (MARKDOWN_EXTENSIONS.has(ext)) return "markdown";
  if (ext === "svg") return "svg";
  if (DELIMITED_TABLE_EXTENSIONS.has(ext)) return "table";
  if (MERMAID_EXTENSIONS.has(ext)) return "mermaid";
  return null;
}

export function supportsPreviewModeToggle(path: string): boolean {
  return getPreviewKind(path) !== null;
}

export function isSvgFile(path: string): boolean {
  return getPreviewFileExtension(path) === "svg";
}

export function isRasterImageFile(path: string): boolean {
  return RASTER_IMAGE_EXTENSIONS.has(getPreviewFileExtension(path));
}

export function isDocxFile(path: string): boolean {
  return DOCX_EXTENSIONS.has(getPreviewFileExtension(path));
}

export function isSpreadsheetFile(path: string): boolean {
  return SPREADSHEET_EXTENSIONS.has(getPreviewFileExtension(path));
}

export function isDelimitedTableFile(path: string): boolean {
  return DELIMITED_TABLE_EXTENSIONS.has(getPreviewFileExtension(path));
}

export function isMermaidFile(path: string): boolean {
  return MERMAID_EXTENSIONS.has(getPreviewFileExtension(path));
}

export function isHtmlPreviewPage(path: string): boolean {
  return HTML_PAGE_EXTENSIONS.has(getPreviewFileExtension(path));
}
