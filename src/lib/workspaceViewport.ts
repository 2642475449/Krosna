export type ClientSize = { width: number; height: number };

// WebView2 的 innerHeight 和 visualViewport 都可能丢失半个 CSS 像素。
// 当两端处于同一布局时使用 Windows 的物理尺寸，跨帧调整窗口时丢弃旧布局。
export function workspaceViewport(
  scale: number, client?: ClientSize, view: Pick<Window, "innerWidth" | "innerHeight"> = globalThis,
) {
  const { innerWidth, innerHeight } = view;
  const matches = (physical: number, css: number) =>
    physical > 0 && css > 0 && Math.abs(physical / scale - css) <= 0.51;
  const synced = !!client && matches(client.width, innerWidth) && matches(client.height, innerHeight);
  const width = synced ? client.width : Math.round(innerWidth * scale);
  const height = synced ? client.height : Math.round(innerHeight * scale);
  return { width, height, right: width / scale, bottom: height / scale, synced };
}
