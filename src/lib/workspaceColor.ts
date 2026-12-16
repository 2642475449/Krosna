// 工作台和独立原生浮窗都接收不含透明通道的主题色。
export function chromeColor(value: string): number | undefined {
  const hex = /^#([\da-f]{6}|[\da-f]{3})$/i.exec(value.trim());
  if (hex?.[1].length === 3) return parseInt(hex[1].replace(/./g, "$&$&"), 16);
  if (hex) return parseInt(hex[1], 16);
  const rgb = /^rgb\((\d+), (\d+), (\d+)\)$/.exec(value);
  if (rgb) return Number(rgb[1]) * 65536 + Number(rgb[2]) * 256 + Number(rgb[3]);
}
