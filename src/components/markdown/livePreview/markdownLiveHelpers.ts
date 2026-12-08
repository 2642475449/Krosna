// CM 文档使用 LF 坐标；文件缓冲区另行保留每个原始行尾。
export const lineBreakPattern = /\r\n|\r|\n/g;

export function findTextChange(before: string, after: string) {
  let from = 0;
  while (from < before.length && from < after.length && before[from] === after[from]) from++;
  let endA = before.length, endB = after.length;
  while (endA > from && endB > from && before[endA - 1] === after[endB - 1]) {
    endA--;
    endB--;
  }
  return { from, to: endA, insert: after.slice(from, endB) };
}

export function touchesRange(selection: readonly { from: number; to: number }[], from: number, to: number) {
  return selection.some(range => range.from <= to && range.to >= from);
}

export const formatLabels = {
  heading: "markdownHeading", bold: "markdownBold", italic: "markdownItalic",
  code: "markdownInlineCode", strike: "markdownStrike", link: "markdownLink",
  bullet: "markdownBulletList", ordered: "markdownOrderedList", task: "markdownTaskList", quote: "markdownQuote",
} as const;
export type MarkdownFormat = keyof typeof formatLabels;

export function tableAlignments(separator: string) {
  return separator.trim().replace(/^\||\|$/g, "").split("|").map(cell => {
    const value = cell.trim();
    if (value.endsWith(":")) return value.startsWith(":") ? "center" : "right";
    return "left";
  });
}

// 仅允许明确的外链协议或项目路径。文档中的 URL 不可直接交给系统打开。
export function supportedTarget(raw: string, image = false) {
  const target = raw.trim().replace(/^<(.+)>$/, "$1").replace(/\\([()])/g, "$1");
  if (!target || /[\u0000-\u001f\u007f]/.test(target) || /^[/\\]{2}/.test(target)) return "";
  if (/^[a-z][a-z\d+.-]*:/i.test(target) && !/^[a-z]:[/\\]/i.test(target)) {
    if (/^https?:\/\//i.test(target) || (!image && /^(?:mailto|tel):/i.test(target))) return target;
    return "";
  }
  return target;
}
