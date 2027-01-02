import { spawnSync } from "node:child_process";
import { createHash } from "node:crypto";
import { copyFileSync, existsSync, mkdirSync, readFileSync, statSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import { releaseFiles } from "./release-assets.mjs";

const root = fileURLToPath(new URL("../", import.meta.url));
const shell = join(root, "crates", "gpui-shell");
const cargoToml = readFileSync(join(shell, "Cargo.toml"), "utf8");
const versionMatch = cargoToml.match(/\[package\][\s\S]*?\nversion\s*=\s*"([^"]+)"/);
if (!versionMatch) {
  throw new Error("Unable to read package version from crates/gpui-shell/Cargo.toml.");
}
const version = versionMatch[1];

if (process.platform !== "win32" || process.arch !== "x64") {
  throw new Error("Krosna packaging currently requires Windows x64.");
}

function run(command, args) {
  const result = spawnSync(command, args, { cwd: root, stdio: "inherit", windowsHide: true });
  if (result.error) throw result.error;
  if (result.status !== 0) process.exit(result.status ?? 1);
}

// 统一使用纯原生工作台构建正式安装包。
const target = join(shell, "target");
run("cargo", [
  "+1.100.1",
  "build",
  "--release",
  "--locked",
  "--no-default-features",
  "--manifest-path",
  join(shell, "Cargo.toml"),
  "--target-dir",
  target,
  "--bin",
  "krosna-native",
]);

const { out, installer: setup } = releaseFiles("v" + version);
mkdirSync(out, { recursive: true });
const binary = "Krosna.exe";
const exePath = join(out, binary);
copyFileSync(join(target, "release", "krosna-native.exe"), exePath);
copyFileSync(join(root, "LICENSE"), join(out, "LICENSE.txt"));

// 校验 PE 子系统为 WINDOWS_GUI (2)，避免启动时弹出黑色控制台窗口。
const pe = readFileSync(exePath);
const peOffset = pe.readInt32LE(0x3c);
const subsystem = pe.readUInt16LE(peOffset + 4 + 20 + 68);
if (subsystem !== 2) {
  throw new Error(`Expected PE subsystem WINDOWS_GUI (2), got ${subsystem}.`);
}

// 优先使用本机缓存的 NSIS，其次使用 PATH 中的 makensis.exe。
const cached = process.env.LOCALAPPDATA
  ? join(process.env.LOCALAPPDATA, "tauri", "NSIS", "makensis.exe")
  : "";
const compiler = cached && existsSync(cached) ? cached : "makensis.exe";
run(compiler, [
  "/V2",
  "/INPUTCHARSET",
  "UTF8",
  `/DVERSION=${version}`,
  `/DAPP_EXE=${exePath}`,
  `/DOUTPUT=${join(out, setup)}`,
  join(shell, "installer.nsi"),
]);

const sums = [binary, setup].map((file) => {
  const digest = createHash("sha256").update(readFileSync(join(out, file))).digest("hex");
  return `${digest}  ${file}`;
});
writeFileSync(join(out, "SHA256SUMS.txt"), sums.join("\n") + "\n");
console.log(`\n打包完成 (v${version})`);
console.log(`输出目录: ${out}`);
for (const file of [setup, binary, "LICENSE.txt", "SHA256SUMS.txt"]) {
  const fullPath = join(out, file);
  const bytes = statSync(fullPath).size;
  const size =
    bytes >= 1024 * 1024 ? `${(bytes / (1024 * 1024)).toFixed(1)} MB` : `${(bytes / 1024).toFixed(1)} KB`;
  console.log(`  - ${fullPath} (${size})`);
}
