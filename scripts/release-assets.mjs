import { execFileSync } from "node:child_process";
import { copyFileSync, readFileSync, writeFileSync } from "node:fs";
import { join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(import.meta.dirname, "..");
const read = (file) => readFileSync(file, "utf8").trim();
const github = "https://github.com/2642475449/Krosna/releases/download";
const mirror = "https://termflow.jianglan.online/releases";

export function releaseFiles(tag) {
  if (!/^v(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/.test(tag)) {
    throw new Error("Expected a stable release tag like v1.9.0");
  }
  const version = tag.slice(1);
  const installer = "Krosna_" + version + "_x64-setup.exe";
  const alias = "Termflow_" + version + "_x64-setup.exe";
  return {
    version, installer, alias,
    url: github + "/" + tag + "/" + installer,
    mirrorUrl: mirror + "/" + alias,
    out: join(root, "output", "release-" + tag + "-win-x64"),
  };
}

export function checkRelease(tag) {
  const { version } = releaseFiles(tag);
  const crate = join(root, "crates/gpui-shell");
  const pkg = JSON.parse(read(join(root, "package.json")));
  const cargo = read(join(crate, "Cargo.toml")).match(/\[package\][\s\S]*?\nversion\s*=\s*"([^"]+)"/)?.[1];
  const lock = read(join(crate, "Cargo.lock")).match(/\[\[package\]\]\r?\nname = "krosna-gpui"\r?\nversion = "([^"]+)"/)?.[1];
  if ([pkg.version, cargo, lock].some((v) => v !== version)) {
    throw new Error("Tag, package.json, Cargo.toml and Cargo.lock must agree");
  }
  const notes = read(join(root, "release-notes", tag + ".md")).replaceAll("\r\n", "\n");
  if (!/^## 新增与升级\n+[^#\s]/m.test(notes) || !/^## 问题修复\n+[^#\s]/m.test(notes)
      || !notes.includes("..." + tag + ")")) {
    throw new Error("Missing release highlights, fixes or comparison link");
  }
  return notes;
}

export function mirrorManifest(tag, manifest, signature) {
  const { version, url, mirrorUrl } = releaseFiles(tag);
  const platform = manifest.platforms?.["windows-x86_64"];
  if (manifest.version !== version || !manifest.notes?.trim() || platform?.url !== url
      || !signature || platform.signature !== signature) {
    throw new Error("Unexpected release version, notes, installer URL or signature");
  }
  return { ...manifest, platforms: { "windows-x86_64": { url: mirrorUrl, signature } } };
}

function signedInstaller(dir, name) {
  const path = join(dir, name);
  execFileSync("cargo", ["+1.100.1", "run", "--quiet", "--locked", "--manifest-path",
    "scripts/verify-update/Cargo.toml", "--", path, path + ".sig"], { cwd: root, stdio: "inherit" });
  return read(path + ".sig");
}

function writeJson(file, data) {
  writeFileSync(file, JSON.stringify(data, null, 2) + "\n");
}

function main([command, tag, directory]) {
  const { version, out, installer, alias, url } = releaseFiles(tag);
  if (command === "check") {
    checkRelease(tag);
  } else if (command === "manifest") {
    const notes = checkRelease(tag);
    const signature = signedInstaller(out, installer);
    writeJson(join(out, "latest.json"), {
      version, notes, pub_date: new Date().toISOString(),
      platforms: { "windows-x86_64": { url, signature } },
    });
  } else if (command === "mirror") {
    const dir = resolve(directory);
    const manifest = JSON.parse(read(join(dir, "latest.json")));
    const server = mirrorManifest(tag, manifest, signedInstaller(dir, installer));
    for (const suffix of ["", ".sig"]) {
      copyFileSync(join(dir, installer + suffix), join(dir, alias + suffix));
    }
    writeJson(join(dir, "server-latest.json"), server);
  } else {
    throw new Error("Expected check, manifest or mirror");
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  main(process.argv.slice(2));
}
