import { readFile, writeFile } from "node:fs/promises";
import { execFileSync, spawnSync } from "node:child_process";
import { resolve } from "node:path";
import { checkRelease, releaseFiles } from "./release-assets.mjs";

const PROJECT_ROOT = resolve(import.meta.dirname, "..");
const version = process.argv[2]?.replace(/^v/, "");

if (!version || process.argv.length !== 3) {
  console.error("Usage: pnpm release <version>  (example: pnpm release 1.9.0)");
  process.exit(1);
}
const tag = `v${version}`;
releaseFiles(tag);
const notes = `release-notes/${tag}.md`;

function git(args, { capture = false } = {}) {
  const result = spawnSync("git", args, {
    cwd: PROJECT_ROOT,
    encoding: "utf8",
    stdio: capture ? "pipe" : "inherit",
  });

  if (result.status !== 0) {
    if (capture) process.stderr.write(result.stderr ?? "");
    process.exit(result.status ?? 1);
  }

  return (result.stdout ?? "").trim();
}

const status = git(["status", "--porcelain", "--", ".", `:(exclude)${notes}`], { capture: true });
if (status) {
  console.error("The working tree is not clean. Commit or stash changes before releasing:");
  console.error(status);
  process.exit(1);
}

if (git(["branch", "--show-current"], { capture: true }) !== "main") {
  throw new Error("Release from main.");
}
await readFile(resolve(PROJECT_ROOT, notes), "utf8");
if (git(["ls-remote", "--tags", "origin", `refs/tags/${tag}`], { capture: true })) {
  throw new Error(`Remote tag ${tag} already exists.`);
}
const existingTag = spawnSync("git", ["rev-parse", "--verify", `refs/tags/${tag}`], {
  cwd: PROJECT_ROOT,
  stdio: "ignore",
});
if (existingTag.status === 0) {
  console.error(`Tag ${tag} already exists.`);
  process.exit(1);
}

const packagePath = resolve(PROJECT_ROOT, "package.json");
const cargoTomlPath = resolve(PROJECT_ROOT, "crates/gpui-shell/Cargo.toml");
const cargoLockPath = resolve(PROJECT_ROOT, "crates/gpui-shell/Cargo.lock");

async function replaceVersion(path, pattern, label) {
  const contents = await readFile(path, "utf8");
  if (!pattern.test(contents)) {
    console.error(`Could not find the version in ${label}.`);
    process.exit(1);
  }
  await writeFile(path, contents.replace(pattern, `$1${version}$2`), "utf8");
}

await replaceVersion(packagePath, /("version"\s*:\s*")[^"]+(")/, "package.json");
await replaceVersion(
  cargoTomlPath,
  /(\[package\][\s\S]*?\nversion\s*=\s*")[^"]+("\s*)/,
  "crates/gpui-shell/Cargo.toml",
);
await replaceVersion(
  cargoLockPath,
  /(\[\[package\]\]\r?\nname = "krosna-gpui"\r?\nversion = ")[^"]+("\r?\n)/,
  "crates/gpui-shell/Cargo.lock",
);

checkRelease(tag);
const options = { cwd: PROJECT_ROOT, stdio: "inherit", windowsHide: true };
execFileSync(process.execPath, ["--test", "scripts/release-assets.test.mjs"], options);
execFileSync("cargo", ["+1.100.1", "test", "--locked", "--manifest-path",
  "crates/gpui-shell/Cargo.toml", "--no-default-features", "--bin", "krosna-native"], options);
execFileSync(process.execPath, ["scripts/package-gpui.mjs"], options);

const files = ["package.json", "crates/gpui-shell/Cargo.toml", "crates/gpui-shell/Cargo.lock", notes];
git(["add", "--", ...files]);
git(["diff", "--cached", "--check"]);
git(["diff", "--cached", "--stat"]);
git(["commit", "-m", `chore(release): prepare ${tag}`, "--", ...files]);
git(["tag", "-a", tag, "-m", `Krosna ${tag}`]);
git(["push", "--atomic", "origin", "HEAD", tag]);

console.log(`\n${tag} pushed. GitHub Actions is building and publishing the release.`);
