// 只传已解析的几何图形和像素。原始 DOM、样式表、链接均不交给原生端。
const MAX_BYTES = 64 * 1024;
const MAX_EDGE = 96;
const MAX_NODES = 508;
const GEOMETRY = new Map<string, string[]>([
  ["g", []],
  ["path", ["d"]],
  ["circle", ["cx", "cy", "r"]],
  ["ellipse", ["cx", "cy", "rx", "ry"]],
  ["rect", ["x", "y", "width", "height", "rx", "ry"]],
  ["line", ["x1", "y1", "x2", "y2"]],
  ["polyline", ["points"]],
  ["polygon", ["points"]],
]);
const NUMBERS = /^[0-9eE.,+\s%-]+$/;
const PATH = /^[MmLlHhVvCcSsQqTtAaZz0-9eE.,+\s-]+$/;
const PAINT = /^(?:#[\da-f]{3,8}|[a-z]+|(?:rgba?|hsla?)\([\d.,%\s+-]+\))$/i;
const TRANSFORM = /^(?:(?:matrix|scale|translate|rotate|skewX|skewY)\([0-9eE.,+\s-]+\)\s*)+$/;
const DETAILS = [
  ["fill-opacity", "1", NUMBERS],
  ["fill-rule", "nonzero", /^(?:nonzero|evenodd)$/],
  ["stroke-width", "1", NUMBERS],
  ["stroke-opacity", "1", NUMBERS],
  ["stroke-linecap", "butt", /^(?:butt|round|square)$/],
  ["stroke-linejoin", "miter", /^(?:miter|round|bevel)$/],
  ["stroke-dasharray", "none", NUMBERS],
  ["stroke-dashoffset", "0", NUMBERS],
  ["opacity", "1", NUMBERS],
] as const;

// 宠物最大 32×32，逐像素输出会超过原生解析器 512 个 XML 节点的上限。
// 相同颜色的、不重叠的 1×1 方格合并到一条路径。其他图标仍走通用解析。
const SPRITES = new WeakMap<SVGSVGElement, { markup: string; paths: string }>();
function pixelPaths(root: SVGSVGElement): string | undefined {
  if (!root.children.length || root.children.length > 1024) return;
  const cached = SPRITES.get(root);
  const markup = root.innerHTML;
  if (cached && cached.markup === markup) return cached.paths;
  const palette = new Map<string, string>();
  const occupied = new Set<number>();
  for (const rect of root.children) {
    const fill = rect.getAttribute("fill") ?? "";
    if (rect.localName !== "rect" || rect.attributes.length !== 5 || !/^#[\da-f]{3,8}$/i.test(fill) ||
        rect.getAttribute("width") !== "1" || rect.getAttribute("height") !== "1") return;
    const x = Number(rect.getAttribute("x") ?? NaN);
    const y = Number(rect.getAttribute("y") ?? NaN);
    if (![x, y].every(n => Number.isInteger(n) && n >= 0 && n < 32) || occupied.has(y * 32 + x)) return;
    occupied.add(y * 32 + x);
    palette.set(fill, (palette.get(fill) ?? "") + "M" + x + " " + y + "h1v1h-1z");
  }
  if (palette.size > MAX_NODES) return;
  const paths = Array.from(palette, ([fill, d]) => '<path fill="' + fill + '" d="' + d + '"/>').join("");
  SPRITES.set(root, { markup, paths });
  return paths;
}

function svgPaint(value: string) {
  if (PAINT.test(value)) return value;
  const srgb = /^color\(srgb ([\d.e+-]+) ([\d.e+-]+) ([\d.e+-]+)(?: \/ ([\d.e+-]+))?\)$/i.exec(value);
  if (!srgb) throw new TypeError();
  const components = srgb.slice(1, 4).map(x => Math.round(Math.min(1, Math.max(0, Number(x))) * 255));
  const alpha = Number(srgb[4] ?? 1);
  if (![...components, alpha].every(Number.isFinite)) throw new TypeError();
  return "rgba(" + components.join(",") + "," + alpha + ")";
}

function svgIcon(root: SVGSVGElement, color: string): string | undefined {
  const view = root.ownerDocument.defaultView;
  if (!view) return;
  const computed = (el: Element) => view.getComputedStyle(el);
  const style = computed(root);
  const width = parseFloat(style.width);
  const height = parseFloat(style.height);
  const box = root.getAttribute("viewBox")?.trim().split(/[\s,]+/).map(Number) ?? [0, 0, width, height];
  if (box.length !== 4 || !box.every(Number.isFinite) || box[2] <= 0 || box[3] <= 0) return;
  const size = (value: number, fallback: number) =>
    Math.min(MAX_EDGE, Math.max(1, Math.round(value > 0 ? value : fallback)));
  const parts: string[] = [];
  let length = 0;
  let nodes = 0;
  let shapes = 0;
  function push(value: string) {
    length += value.length;
    if (length > MAX_BYTES || /[^\t\r\n\x20-\x7e]/.test(value)) throw new RangeError();
    parts.push(value);
  }
  function visit(node: Element, css: CSSStyleDeclaration, depth: number) {
    if (++nodes > MAX_NODES || depth > 16) throw new RangeError();
    if (css.display === "none" || css.visibility === "hidden") return;
    const tag = node === root ? "g" : node.localName;
    const attrs = GEOMETRY.get(tag);
    if (!attrs) {
      if (tag === "title" || tag === "desc") return;
      throw new TypeError();
    }
    push("<" + tag);
    for (const name of attrs) {
      const value = node.getAttribute(name);
      if (value === null) continue;
      if (value.length > MAX_BYTES || !(name === "d" ? PATH : NUMBERS).test(value)) throw new TypeError();
      push(' ' + name + '="' + value + '"');
    }
    // 继承值在叶子上展开，组级 opacity 和变换只应用一次。
    for (const [name, fallback, pattern] of DETAILS) {
      if (tag === "g" && name !== "opacity") continue;
      const value = (css.getPropertyValue(name) || node.getAttribute(name) || fallback).replaceAll("px", "");
      if (value === fallback) continue;
      if (!pattern.test(value)) throw new TypeError();
      push(' ' + name + '="' + value + '"');
    }
    const transform = css.transform || node.getAttribute("transform");
    if (transform && transform !== "none") {
      if (!TRANSFORM.test(transform)) throw new TypeError();
      const [x, y] = css.transformOrigin.split(/\s+/).map(parseFloat);
      const dx = x * (node === root ? box[2] / width : 1);
      const dy = y * (node === root ? box[3] / height : 1);
      const matrix = Number.isFinite(dx) && Number.isFinite(dy) && (dx || dy)
        ? "translate(" + dx + " " + dy + ") " + transform + " translate(" + -dx + " " + -dy + ")"
        : transform;
      push(' transform="' + matrix + '"');
    }
    if (tag === "g") {
      push(">");
      const pixels = node === root && root.getAttribute("shape-rendering") === "crispEdges" && pixelPaths(root);
      if (pixels) {
        push(pixels);
        shapes++;
      } else {
        for (const child of node.children) visit(child, computed(child), depth + 1);
      }
      push("</g>");
    } else {
      for (const name of ["fill", "stroke"] as const) {
        const raw = css[name] || node.getAttribute(name) || (name === "fill" ? color : "none");
        const paint = svgPaint(/^currentcolor$/i.test(raw) ? css.color || color : raw);
        if (name === "stroke" && paint === "none") continue;
        push(' ' + name + '="' + paint + '"');
      }
      shapes++;
      push("/>");
    }
  }
  push('<svg xmlns="http://www.w3.org/2000/svg" width="' + size(width, box[2]) +
    '" height="' + size(height, box[3]) + '" viewBox="' + box.join(" ") + '"');
  if (root.getAttribute("shape-rendering") === "crispEdges") push(' shape-rendering="crispEdges"');
  push(">");
  // Ant 图标的展开箭头在外层 span 旋转，SVG 自身无 transform。
  const holder = root.parentElement;
  const wrapper = holder?.classList.contains("anticon") ? computed(holder) : undefined;
  const matrix = wrapper?.transform?.match(/^matrix\(([^)]+)\)$/)?.[1].split(",").map(Number);
  const rotation = wrapper?.rotate?.match(/^(-?[\d.]+)deg$/)?.[1];
  const angle = rotation ? Number(rotation) :
    matrix ? Math.atan2(matrix[1], matrix[0]) * 180 / Math.PI : 0;
  if (Number.isFinite(angle) && angle) {
    push('<g transform="rotate(' + angle + ' ' + (box[0] + box[2] / 2) + ' ' + (box[1] + box[3] / 2) + ')">');
    visit(root, style, 0);
    push("</g>");
  } else visit(root, style, 0);
  push("</svg>");
  if (shapes) return parts.join("");
}

const IMAGES = new WeakMap<HTMLImageElement, { src: string; png: string }>();

function imageIcon(element: HTMLImageElement): string | undefined {
  if (!element.complete || !element.naturalWidth || !element.naturalHeight) return;
  const src = element.currentSrc || element.src;
  if (!src) return;
  const doc = element.ownerDocument;
  if (!/^data:image\/(?:png|webp|jpe?g|gif);base64,/i.test(src)) {
    const url = new URL(src, doc.baseURI);
    const app = new URL(doc.baseURI);
    const bundled = url.protocol === app.protocol && url.host === app.host &&
      ["localhost", "127.0.0.1", "[::1]", "tauri.localhost"].includes(url.hostname);
    const asset = (url.protocol === "asset:" && url.hostname === "localhost") ||
      (url.protocol === "http:" && url.hostname === "asset.localhost");
    if (!bundled && !asset) return;
  }
  const cached = IMAGES.get(element);
  if (cached?.src === src) return cached.png;
  const canvas = doc.createElement("canvas");
  const scale = Math.min(1, MAX_EDGE / Math.max(element.naturalWidth, element.naturalHeight));
  canvas.width = Math.max(1, Math.round(element.naturalWidth * scale));
  canvas.height = Math.max(1, Math.round(element.naturalHeight * scale));
  const ctx = canvas.getContext("2d");
  if (!ctx) return;
  ctx.drawImage(element, 0, 0, canvas.width, canvas.height);
  const png = canvas.toDataURL("image/png");
  if (png.length > MAX_BYTES || !png.startsWith("data:image/png;base64,")) return;
  IMAGES.set(element, { src, png });
  return png;
}

export function sceneIcon(element: SVGSVGElement | HTMLImageElement, color: string): string | undefined {
  try {
    return element.localName === "svg"
      ? svgIcon(element as SVGSVGElement, color)
      : imageIcon(element as HTMLImageElement);
  } catch {
    // 不支持的 SVG、越界、跨域或解码失败时由宿主保留原控件。
    return;
  }
}
