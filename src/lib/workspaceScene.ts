import { gitWidgets } from "./workspaceGit";
import { sceneIcon } from "./workspaceIcon";
import { sidebarList, sidebarPalette, sidebarSources, type SidebarCapture } from "./workspaceRows";

type Rect = [number, number, number, number];
export type SceneItem = {
  rect: Rect;
  clip: Rect;
  color: number;
  radius: number;
  font: number;
  weight: number;
  italic: boolean;
  text: string;
  icon: string;
};

type Box = Pick<DOMRectReadOnly, "left" | "right" | "top" | "bottom">;
type Style = CSSStyleDeclaration;
const area = (b: Box) => b.right > b.left && b.bottom > b.top;
const px = (s: string, basis = 0) => (parseFloat(s) || 0) * (s?.endsWith("%") ? basis / 100 : 1);
const byte = (n: number) => Math.max(0, Math.min(255, Math.round(n)));
const opacity = (s: Style) => s.opacity ? Number(s.opacity) : 1;

function intersect(a: Box, b: Box, x = true, y = true): Box {
  return {
    left: x ? Math.max(a.left, b.left) : a.left, right: x ? Math.min(a.right, b.right) : a.right,
    top: y ? Math.max(a.top, b.top) : a.top, bottom: y ? Math.min(a.bottom, b.bottom) : a.bottom,
  };
}

function inset(b: Box, top: number, right = top, bottom = top, left = right): Box {
  return { left: b.left + left, top: b.top + top, right: b.right - right, bottom: b.bottom - bottom };
}

function corners(s: Style, b: Box) {
  const limit = Math.min(b.right - b.left, b.bottom - b.top);
  return Math.max(0, Math.min(limit / 2, px(s.borderTopLeftRadius, limit)));
}

// Chromium 的 color-mix(in srgb,...) 计算值通常是 color(srgb ...)，通道范围为 0..1。
function rgba(css: string, fallback: () => CanvasRenderingContext2D | null): number {
  if (!css || css === "transparent") return 0;
  if (css.startsWith("#")) {
    const h = css.length <= 5 ? css.slice(1).replace(/./g, "$&$&") : css.slice(1);
    return parseInt(h.length === 6 ? h + "ff" : h, 16);
  }
  const rgb = /^(rgba?|color\(srgb)\s*\(?([^)]*)\)$/.exec(css);
  if (rgb) {
    const channels = rgb[2].trim().split(/[,\s/]+/);
    const value = (n: number, max = 1) => {
      const channel = channels[n] || "1";
      return byte(parseFloat(channel) * 255 / (channel.endsWith("%") ? 100 : max));
    };
    const max = rgb[1].startsWith("color") ? 1 : 255;
    return ((value(0, max) << 24) | (value(1, max) << 16) | (value(2, max) << 8) | value(3)) >>> 0;
  }
  // 仅在浏览器返回其他色彩空间（例如 oklch）时进行一次 sRGB 色彩转换。
  const ctx = fallback();
  if (!ctx) return 0;
  ctx.clearRect(0, 0, 1, 1);
  ctx.fillStyle = "transparent";
  ctx.fillStyle = css;
  ctx.fillRect(0, 0, 1, 1);
  const [r, g, b, a] = ctx.getImageData(0, 0, 1, 1).data;
  return ((r << 24) | (g << 16) | (b << 8) | a) >>> 0;
}

function pseudoBox(parent: Box, s: Style): Box {
  const w = parent.right - parent.left;
  const h = parent.bottom - parent.top;
  const width = s.width === "auto" ? w - px(s.left, w) - px(s.right, w) : px(s.width, w);
  const height = s.height === "auto" ? h - px(s.top, h) - px(s.bottom, h) : px(s.height, h);
  const matrix = s.transform?.match(/^matrix\((.+)\)$/)?.[1].split(",").map(Number);
  const left = (s.left === "auto" ? parent.right - px(s.right, w) - width : parent.left + px(s.left, w)) + (matrix?.[4] || 0);
  const top = (s.top === "auto" ? parent.bottom - px(s.bottom, h) - height : parent.top + px(s.top, h)) + (matrix?.[5] || 0);
  return { left, top, right: left + width, bottom: top + height };
}

// DOM 已包含滚动偏移与 CSS 布局。仅在输出时将窗口坐标的两条边分别取整，避免跨 DPI 的 1px 缝隙。
export function collectScene(root: HTMLElement, scale: number, nativeControls = false, sidebar?: SidebarCapture): SceneItem[] {
  const items: SceneItem[] = [];
  const doc = root.ownerDocument;
  const win = doc.defaultView;
  if (!win || !Number.isFinite(scale) || scale <= 0) return items;
  const style = (el: Element, pseudo?: string) => win.getComputedStyle(el, pseudo);
  const physical = (n: number) => Math.round(n * scale);
  const rect = (b: Box): Rect => [
    physical(b.left), physical(b.top), physical(b.right) - physical(b.left), physical(b.bottom) - physical(b.top),
  ];
  const colors = new Map<string, number>();
  let context: CanvasRenderingContext2D | null | undefined;
  const canvas = () => {
    if (context === undefined) {
      const pixel = doc.createElement("canvas");
      pixel.width = pixel.height = 1;
      context = pixel.getContext("2d", { willReadFrequently: true });
    }
    return context;
  };
  const color = (css: string, alpha: number) => {
    let value = colors.get(css);
    if (value === undefined) {
      value = rgba(css, canvas);
      colors.set(css, value);
    }
    return ((value & 0xffffff00) | byte((value & 255) * alpha)) >>> 0;
  };

  function emit(b: Box, clip: Box, tint: number, radius = 0, text = "", font?: Style, icon = "") {
    if (!(tint & 255) || !area(intersect(b, clip))) return;
    const box = rect(b);
    const mask = rect(clip);
    if (box[2] <= 0 || box[3] <= 0 || mask[2] <= 0 || mask[3] <= 0) return;
    items.push({
      rect: box, clip: mask, color: tint, radius: physical(radius),
      font: font ? Math.max(1, physical(px(font.fontSize))) : 0,
      weight: font ? Number(font.fontWeight) || (font.fontWeight === "bold" ? 700 : 400) : 0,
      italic: !!font && /italic|oblique/.test(font.fontStyle), text, icon,
    });
  }

  function surface(b: Box, clip: Box, s: Style, alpha: number) {
    const radius = corners(s, b);
    const bg = color(s.backgroundColor, alpha);
    emit(b, clip, bg, radius);
    const t = px(s.borderTopWidth), r = px(s.borderRightWidth);
    const d = px(s.borderBottomWidth), l = px(s.borderLeftWidth);
    const inner = inset(b, t, r, d, l);
    // 按钮和徽标需要同心圆角，透明边框不能遮住底色。
    if (radius && t && t === l && t === r && t === d && (bg & 255) === 255 &&
        s.borderTopColor === s.borderLeftColor && s.borderTopColor === s.borderRightColor && s.borderTopColor === s.borderBottomColor) {
      const border = color(s.borderTopColor, alpha);
      if (border & 255) {
        emit(b, clip, border, radius);
        emit(inner, clip, bg, Math.max(0, radius - t));
      }
      return inner;
    }
    // 分边发射，单侧分隔线不会被补成四周都有的边框。
    if (t) emit({ ...b, bottom: inner.top }, clip, color(s.borderTopColor, alpha));
    if (d) emit({ ...b, top: inner.bottom }, clip, color(s.borderBottomColor, alpha));
    if (l) emit({ ...inner, left: b.left, right: inner.left }, clip, color(s.borderLeftColor, alpha));
    if (r) emit({ ...inner, left: inner.right, right: b.right }, clip, color(s.borderRightColor, alpha));
    return inner;
  }

  function scrollbars(el: Element, inner: Box, clip: Box, s: Style, alpha: number) {
    if (s.scrollbarWidth === "none") return;
    const css = s.scrollbarColor?.match(/^[a-z-]+(?:\([^)]*\))?/i)?.[0];
    if (!css || css === "auto") return;
    const tint = color(css, alpha);
    if (!(tint & 255)) return;
    for (const vertical of [true, false]) {
      if (!/^(auto|scroll)$/.test(vertical ? s.overflowY : s.overflowX)) continue;
      const track = vertical ? el.clientHeight : el.clientWidth;
      const total = vertical ? el.scrollHeight : el.scrollWidth;
      if (!track || total <= track) continue;
      const length = Math.min(track, Math.max(16, track * track / total));
      const offset = (vertical ? el.scrollTop : el.scrollLeft) * (track - length) / (total - track);
      const thickness = s.scrollbarWidth === "thin" ? 5 : 8;
      const end = (vertical ? inner.right : inner.bottom) - 1;
      const start = (vertical ? inner.top : inner.left) + offset;
      emit(vertical
        ? { left: end - thickness, right: end, top: start, bottom: start + length }
        : { top: end - thickness, bottom: end, left: start, right: start + length },
      clip, tint, thickness / 2);
    }
  }

  function measure(s: Style, text: string) {
    const ctx = canvas();
    if (!ctx) return text.length * px(s.fontSize);
    ctx.font = [s.fontStyle, s.fontWeight, s.fontSize, s.fontFamily].filter(Boolean).join(" ");
    return ctx.measureText(text).width + Math.max(0, text.length - 1) * px(s.letterSpacing);
  }

  function label(value: string, b: Box, clip: Box, s: Style, alpha: number) {
    if (!value || !area(intersect(b, clip))) return;
    if (s.textTransform === "uppercase") value = value.toUpperCase();
    if (s.textTransform === "lowercase") value = value.toLowerCase();
    if (s.textOverflow === "ellipsis" && b.right > clip.right + 0.5) {
      const chars = Array.from(value);
      let lo = 0, hi = chars.length;
      while (lo < hi) {
        const mid = Math.ceil((lo + hi) / 2);
        if (measure(s, chars.slice(0, mid).join("") + "…") <= clip.right - b.left) lo = mid;
        else hi = mid - 1;
      }
      value = chars.slice(0, lo).join("") + "…";
      b = { left: b.left, top: b.top, right: clip.right, bottom: b.bottom };
    }
    emit(b, clip, color(s.color, alpha), 0, value, s);
  }

  function textNode(node: Text, clip: Box, s: Style, alpha: number) {
    if (!node.data.trim()) return;
    const range = doc.createRange();
    range.selectNodeContents(node);
    const lines = [...range.getClientRects()].filter(area);
    if (!lines.length) return;
    const pre = s.whiteSpace?.startsWith("pre");
    let start = 0;
    for (let i = 0; i < lines.length && start < node.length; i++) {
      const line = lines[i];
      // 省略和双向排版可能为同一行返回多个矩形。
      while (i + 1 < lines.length && Math.abs(lines[i + 1].top - line.top) < 1) i++;
      let end = node.length;
      if (i + 1 < lines.length) {
        let lo = start + 1;
        while (lo < end) {
          const mid = Math.floor((lo + end) / 2);
          range.setStart(node, mid);
          range.setEnd(node, mid + 1);
          if (range.getBoundingClientRect().top < lines[i + 1].top - 0.5) lo = mid + 1;
          else end = mid;
        }
      }
      const raw = node.data.slice(start, end);
      const value = pre ? raw.replace(/[\r\n]+$/, "") : raw.replace(/[\t\r\n ]+/g, " ").trim();
      label(value, line, clip, s, alpha);
      start = end;
    }
  }

  function field(el: HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement, inner: Box, clip: Box, s: Style, alpha: number) {
    const box = inset(inner, px(s.paddingTop), px(s.paddingRight), px(s.paddingBottom), px(s.paddingLeft));
    const mask = intersect(clip, box);
    const select = "selectedOptions" in el;
    let value = select ? el.selectedOptions[0]?.text || "" : el.value;
    if (el.type === "password") value = "•".repeat(Array.from(value).length);
    if (el.type === "checkbox" || el.type === "radio") {
      if ("checked" in el && el.checked) label(el.type === "radio" ? "●" : "✓", box, mask, s, alpha);
      return;
    }
    const placeholder = !value && !select;
    const font = placeholder ? style(el, "::placeholder") : s;
    const height = px(s.lineHeight) || px(s.fontSize) * 1.2;
    const multiline = el.localName === "textarea";
    let top = multiline ? box.top - el.scrollTop : (box.top + box.bottom - height) / 2;
    const left = box.left - el.scrollLeft;
    for (const line of (placeholder ? el.placeholder : value).split(/\r?\n/)) {
      if (line) label(line, { left, top, right: left + measure(font, line), bottom: top + height }, mask, font, alpha * (placeholder ? opacity(font) : 1));
      top += height;
      if (top >= box.bottom) break;
    }
    if (doc.activeElement === el && !select && el.selectionStart != null) {
      const before = value.slice(0, el.selectionStart).split("\n");
      const x = left + measure(s, before[before.length - 1]);
      const y = multiline ? box.top - el.scrollTop + height * (before.length - 1) : (box.top + box.bottom - height) / 2;
      emit({ left: x, right: x + 1, top: y, bottom: y + height }, mask, color(s.caretColor === "auto" ? s.color : s.caretColor, alpha));
    }
  }

  function visit(el: Element, s: Style, clip: Box, parentAlpha: number) {
    const alpha = parentAlpha * opacity(s);
    if (!alpha || s.display === "none" || s.visibility === "hidden" || s.visibility === "collapse") return;
    const b = el.getBoundingClientRect();
    const visible = area(intersect(b, clip));
    const x = /^(hidden|scroll|auto|clip)$/.test(s.overflowX);
    const y = /^(hidden|scroll|auto|clip)$/.test(s.overflowY);
    const inner = visible ? surface(b, clip, s, alpha) : b;
    const mask = x || y ? intersect(clip, {
      ...inner,
      right: el.clientWidth ? Math.min(inner.right, inner.left + el.clientWidth) : inner.right,
      bottom: el.clientHeight ? Math.min(inner.bottom, inner.top + el.clientHeight) : inner.bottom,
    }, x, y) : clip;
    if (!area(mask)) return;
    const git = sidebar && gitWidgets.get(el);
    if (sidebar && git) {
      if (!visible) return;
      const frame = rect(b);
      const bounds = rect(intersect(b, clip));
      if (bounds[2] <= 0 || bounds[3] <= 0) return;
      const widget = git.read(el as HTMLElement);
      (sidebar.widgets ??= []).push({
        rect: frame, clip: bounds, alpha: byte(alpha * 255), scaleMilli: Math.round(scale * 1000),
        hovered: el.matches(":hover"), theme: sidebarPalette(s), widget,
      });
      sidebar.ids.push(git.id);
      return;
    }
    const source = sidebar && sidebarSources.get(el);
    if (sidebar && source) {
      if (!visible) return;
      const live = source.rowHeight === 48 ? Array.from(el.querySelectorAll<HTMLElement>("[data-gpui-live]")) : [];
      const hovered = sidebar.router && source.action ? source.hover?.index
        : el.querySelector<HTMLElement>("[data-gpui-index]:hover")?.dataset.gpuiIndex;
      const list = sidebarList(source, b, mask, scale, alpha, sidebarPalette(s), el.matches(":focus-within") ||
        !!el.parentElement?.matches("[role=tree]:focus"), hovered === undefined ? undefined : Number(hovered),
        new Set(live.map((node) => Number(node.dataset.gpuiIndex))));
      if (list) {
        const first = Math.max(0, Math.floor((mask.top - b.top) / source.rowHeight));
        sidebar.router?.bind(el as HTMLElement, list, first, scale);
        sidebar.lists.push(list);
        sidebar.ids.push(source.id);
        for (const node of live) visit(node, style(node), mask, alpha);
        if (x || y) scrollbars(el, inner, clip, s, alpha);
      }
      return;
    }
    if (el.localName === "svg" || el.localName === "img") {
      if (visible) {
        const icon = sceneIcon(el as SVGSVGElement | HTMLImageElement, s.color);
        // SVG 自身的 opacity 已在序列化时写入组，外层透明度由原生画布施加。
        if (icon) emit(inner, mask, ((color(s.color, 1) & 0xffffff00) | byte(255 * (el.localName === "svg" ? parentAlpha : alpha))) >>> 0,
          corners(s, inner), "", undefined, icon);
      }
      return;
    }
    if (/^(input|textarea|select)$/.test(el.localName)) {
      if (visible) field(el as HTMLInputElement | HTMLTextAreaElement | HTMLSelectElement, inner, mask, s, alpha);
      return;
    }
    const layers: { z: number; draw: () => void }[] = [];
    function pseudo(name: string) {
      if (!visible) return;
      const p = style(el, name);
      if (!p.content || /^(none|normal)$/.test(p.content) || p.visibility === "hidden" || p.display === "none") return;
      const box = pseudoBox(inner, p);
      const a = alpha * opacity(p);
      layers.push({ z: Number(p.zIndex) || 0, draw: () => {
        surface(box, mask, p, a);
        const content = p.content.match(/^["'](.+)["']$/)?.[1];
        if (content) label(content, box, mask, p, a);
      } });
    }
    pseudo("::before");
    for (const child of el.childNodes) {
      if (child.nodeType === 3 && child.nodeValue?.trim()) {
        layers.push({ z: 0, draw: () => textNode(child as Text, mask, s, alpha) });
      } else if (child.nodeType === 1) {
        const element = child as Element;
        // 原生命中区独立绘制，跳过整棵子树的样式、几何和 SVG 读取。
        if (nativeControls && element.hasAttribute("data-gpui-control")) continue;
        const childStyle = style(element);
        layers.push({ z: Number(childStyle.zIndex) || 0, draw: () => visit(element, childStyle, mask, alpha) });
      }
    }
    pseudo("::after");
    layers.sort((a, b) => a.z - b.z);
    for (const layer of layers) layer.draw();
    if (visible && (x || y)) scrollbars(el, inner, clip, s, alpha);

    const outline = px(s.outlineWidth);
    if (visible && outline && s.outlineStyle !== "none") {
      const outer = inset(b, -outline - px(s.outlineOffset));
      const tint = color(s.outlineColor, alpha);
      emit({ ...outer, bottom: outer.top + outline }, clip, tint);
      emit({ ...outer, top: outer.bottom - outline }, clip, tint);
      emit({ ...outer, right: outer.left + outline }, clip, tint);
      emit({ ...outer, left: outer.right - outline }, clip, tint);
    }
  }

  const viewport = { left: 0, top: 0, right: win.innerWidth, bottom: win.innerHeight };
  const clip = intersect(root.getBoundingClientRect(), viewport);
  if (area(clip)) visit(root, style(root), clip, 1);
  return items;
}
