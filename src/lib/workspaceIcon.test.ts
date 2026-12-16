import { expect, it, vi } from "vitest";
import { sceneIcon } from "./workspaceIcon";

// node 下只模拟序列化读取的接口，不创建 WebView 或加载任何图片。
function node(localName: string, props: Record<string, string> = {}, children: object[] = []) {
  return {
    localName,
    attributes: Object.entries(props),
    getAttribute: (key: string) => props[key] ?? null,
    children,
    css: {
      ...props,
      getPropertyValue: (key: string) => props[key] ?? "",
    },
  };
}

function svg(children: object[], props: Record<string, string> = {}) {
  return {
    ...node("svg", { viewBox: "0 0 16 16", width: "16px", height: "16px", ...props }, children),
    ownerDocument: { defaultView: { getComputedStyle: (el: ReturnType<typeof node>) => el.css } },
  } as unknown as SVGSVGElement;
}

function image(src: string) {
  const drawImage = vi.fn();
  const canvas = { width: 0, height: 0, getContext: () => ({ drawImage }), toDataURL: () => "data:image/png;base64,AA==" };
  const element = {
    localName: "img", src, complete: true, naturalWidth: 384, naturalHeight: 192,
    ownerDocument: { baseURI: "http://tauri.localhost/", createElement: () => canvas },
  } as unknown as HTMLImageElement;
  return { element, drawImage, canvas };
}

it("exports a currentColor Ant path with a numeric size, dropping non-geometry attributes", () => {
  const el = svg([node("title"), node("path", {
    d: "M1 1L8 8z", fill: "currentColor", onclick: "evil()", href: "https://example.org",
  })], { viewBox: "0 0 1024 1024" });
  const value = sceneIcon(el, "rgb(12, 34, 56)");
  expect(value).toContain('width="16" height="16" viewBox="0 0 1024 1024"');
  expect(value).toContain('<path d="M1 1L8 8z" fill="rgb(12, 34, 56)"');
  expect(value).not.toMatch(/onclick|evil|href|example\.org|currentColor/);
  expect(sceneIcon(el, "#abcdef")).toContain('fill="#abcdef"');
  expect(sceneIcon(el, "color(srgb 0.5 1 0 / 0.25)")).toContain('fill="rgba(128,255,0,0.25)"');
});

it("keeps grouped transforms, stroke, and opacity without embedding CSS", () => {
  const value = sceneIcon(svg([node("g", {
    transform: "matrix(-1, 0, 0, 1, 0, 0)", transformOrigin: "8px 8px", opacity: "0.7",
  }, [node("path", {
    d: "M8.5 2.5V11.5", fill: "none", stroke: "currentColor", color: "#fc0",
    "stroke-width": "1.25px", "stroke-linecap": "round",
  })])]), "#000");
  expect(value).toContain('transform="translate(8 8) matrix(-1, 0, 0, 1, 0, 0) translate(-8 -8)"');
  expect(value).toContain('opacity="0.7"');
  expect(value).toContain('stroke-width="1.25"');
  expect(value).toContain('stroke-linecap="round"');
  expect(value).toContain('fill="none" stroke="#fc0"');
});

it("preserves status pet pixels, palette and crisp edge rendering", () => {
  const pixels = Array.from({ length: 1024 }, (_, i) => node("rect", {
    x: String(i % 32), y: String(Math.floor(i / 32)), width: "1", height: "1",
    fill: i % 2 ? "#abc" : "#123",
  }));
  const value = sceneIcon(svg(pixels, { "shape-rendering": "crispEdges", viewBox: "0 0 32 32" }), "#000");
  expect(value).toContain('shape-rendering="crispEdges"');
  expect(value?.match(/<path /g)).toHaveLength(2);
  expect(value).toContain('fill="#abc" d="M1 0h1v1h-1z');
  expect(value).toContain("M31 31h1v1h-1z");
});

it("rejects resource references, executable content, malformed geometry and oversized input", () => {
  for (const child of [
    node("script"), node("use", { href: "/x.svg" }), node("image"), node("foreignObject"),
    node("rect", { fill: "url(https://example.org/x)" }),
    node("path", { d: 'M0 0" onerror="alert(1)' }),
    node("path", { d: "M0 0", transform: 'scale(2)" href="x' }),
    node("path", { d: "M0 0".repeat(20000) }),
  ]) {
    expect(sceneIcon(svg([child]), "#000")).toBeUndefined();
  }
  expect(sceneIcon(svg([node("path")], { viewBox: "0 0 NaN 3" }), "#000")).toBeUndefined();
});

it("copies already loaded app pixels into bounded PNG and invalidates cache on src changes", () => {
  const { element, canvas, drawImage } = image("/logo.png");
  expect(sceneIcon(element, "")).toBe("data:image/png;base64,AA==");
  expect(canvas.width).toBe(96);
  expect(canvas.height).toBe(48);
  sceneIcon(element, "");
  expect(drawImage).toHaveBeenCalledTimes(1);
  element.src = "data:image/png;base64,AQ==";
  sceneIcon(element, "");
  expect(drawImage).toHaveBeenCalledTimes(2);
});

it("does not attempt to copy remote, incomplete or tainted images", () => {
  for (const src of ["https://example.org/img.png", "//localhost.evil/a.png", "file:///tmp/test.png", "javascript:alert(1)"]) {
    const { element, drawImage } = image(src);
    expect(sceneIcon(element, "")).toBeUndefined();
    expect(drawImage).not.toHaveBeenCalled();
  }
  const { element, canvas } = image("/logo.png");
  Object.defineProperty(element, "complete", { value: false, configurable: true });
  expect(sceneIcon(element, "")).toBeUndefined();
  Object.defineProperty(element, "complete", { value: true });
  canvas.toDataURL = () => { throw new Error("tainted"); };
  expect(sceneIcon(element, "")).toBeUndefined();
});
