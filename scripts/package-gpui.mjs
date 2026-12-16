import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("../", import.meta.url));
const shell = join(root, "crates", "gpui-shell");
const { version } = JSON.parse(readFileSync(join(root, "src-tauri", "tauri.conf.json"), "utf8"));
if (process.platform !== "win32" || process.arch !== "x64") {
  throw new Error("Krosna GPUI packaging requires Windows x64.");
}

function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

// 使用独立工作台的入口，避免误打包普通 Tauri 主程序。
const target = join(shell, "target");
run("cargo", ["+1.100.1", "build", "--release", "--locked",
  "--manifest-path", join(shell, "Cargo.toml"), "--target-dir", target,
  "--bin", "krosna-gpui-workspace"]);

const out = join(root, "output", "release-v" + version + "-gpui-win-x64");
mkdirSync(out, { recursive: true });
const binary = "Krosna-GPUI.exe";
const setup = "Krosna-GPUI-" + version + "-x64-Setup.exe";
copyFileSync(join(target, "release", "krosna-gpui-workspace.exe"), join(out, binary));
copyFileSync(join(root, "LICENSE"), join(out, "LICENSE-GPUI.txt"));

// 优先复用本机 Tauri 缓存的 NSIS，安装器不沿用正式版的升级和卸载钩子。
const cached = join(process.env.LOCALAPPDATA, "tauri", "NSIS", "makensis.exe");
const compiler = existsSync(cached) ? cached : "makensis.exe";
run(compiler, ["/V2", "/INPUTCHARSET", "UTF8", "/DVERSION=" + version,
  "/DAPP_EXE=" + join(out, binary), "/DOUTPUT=" + join(out, setup),
  join(shell, "installer.nsi")]);

const sums = [binary, setup].map(file => {
  const digest = createHash("sha256").update(readFileSync(join(out, file))).digest("hex");
  return digest + "  " + file;
});
writeFileSync(join(out, "SHA256SUMS.txt"), sums.join("\n") + "\n");
console.log(out);
