import { spawnSync } from "node:child_process";
import { existsSync, readdirSync, statSync } from "node:fs";
import { resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const voicePreview = process.argv[2] === "--voice";
const project = resolve(voicePreview ? "." : process.argv[2] ?? ".");
process.chdir(root);
if (process.platform !== "win32" || !statSync(project).isDirectory()) {
  throw new Error("GPUI preview requires Windows and a project directory.");
}

function run(program, args) {
  const result = spawnSync(program, args, { stdio: "inherit" });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

// 复用正式前端产物。输入变化才执行构建，避免每次预览都重新嵌入资源。
function newer(path, time) {
  const info = statSync(path);
  if (info.mtimeMs > time) return true;
  return info.isDirectory() && readdirSync(path, { withFileTypes: true }).some(
    (entry) => !entry.isSymbolicLink() && newer(resolve(path, entry.name), time),
  );
}
const inputs = ["src", "public", "index.html", "vite.config.ts", "pnpm-lock.yaml"];
const index = "dist/index.html";
if (!existsSync(index) || inputs.some((path) => newer(path, statSync(index).mtimeMs))) {
  run(process.execPath, [process.env.npm_execpath, "build"]);
}
const manifest = ["--locked", "--manifest-path", "crates/gpui-shell/Cargo.toml"];
if (voicePreview) {
  // 直接运行原生浮窗回归用例，不启动工作台或占用系统麦克风。
  process.env.KROSNA_GPUI_VOICE_DEMO = "1";
  run("cargo", ["+1.100.1", "test", ...manifest, "voice::native_voice_popup_lifecycle", "--", "--exact", "--ignored"]);
} else {
  // 与试用包保持一致，始终打开沿用现有页面的完整工作台。
  run("cargo", ["+1.100.1", "run", ...manifest, "--bin", "krosna-gpui-workspace", "--", project]);
}
