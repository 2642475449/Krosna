// 合成负载只写 stdout。计时截止到输出流排空，不代表屏幕完成呈现。
import { once } from "node:events";
import { performance } from "node:perf_hooks";

const [mode = "scroll", count = "20000"] = process.argv.slice(2);
const rows = Number(count);
if (!["scroll", "edit", "mixed"].includes(mode) || !Number.isInteger(rows) || rows < 1 || rows > 1000000) {
  throw new Error("node scripts/terminal-perf-workload.mjs [scroll|edit|mixed] [1..1000000]");
}
const suffix = mode === "edit" ? "\r" : "\r\n";
const body = mode === "mixed" ? "终端测试 · 中文 😀 ABC 123" : "terminal sample 0123456789";
const start = performance.now();
let bytes = 0;
for (let i = 1; i <= rows; i++) {
  const line = `\x1b[3${1 + (i % 6)}m${String(i).padStart(7, "0")}\x1b[0m ${body}${suffix}`;
  bytes += Buffer.byteLength(line);
  if (!process.stdout.write(line)) await once(process.stdout, "drain");
}
await new Promise((resolve) => process.stdout.write("\r\n", resolve));
console.log(JSON.stringify({ mode, rows, bytes, writerMs: Math.round(performance.now() - start) }));
