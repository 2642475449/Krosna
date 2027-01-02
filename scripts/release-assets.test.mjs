import assert from "node:assert/strict";
import test from "node:test";
import { mirrorManifest, releaseFiles } from "./release-assets.mjs";

const tag = "v1.9.0";
const platform = {
  url: "https://github.com/2642475449/Krosna/releases/download/v1.9.0/Krosna_1.9.0_x64-setup.exe",
  signature: "signed",
};
const manifest = {
  version: "1.9.0", notes: "第一行\n第二行", pub_date: "2027-01-02T00:00:00Z",
  platforms: { "windows-x86_64": platform },
};

test("mirror changes only the installer URL and leaves GitHub intact", () => {
  const server = mirrorManifest(tag, manifest, "signed");
  const url = "https://termflow.jianglan.online/releases/Termflow_1.9.0_x64-setup.exe";
  assert.deepEqual(server, { ...manifest, platforms: { "windows-x86_64": { ...platform, url } } });
  assert.equal(platform.url, releaseFiles(tag).url);
});

test("invalid or prerelease tags cannot become latest", () => {
  for (const value of ["v1.9", "1.9.0", "v01.9.0", "v1.9.0-rc", "v1.9.0/.."]) {
    assert.throws(() => releaseFiles(value));
  }
});

test("reject inconsistent mirror inputs", () => {
  const prepare = (overrides) => mirrorManifest(tag, { ...manifest, ...overrides }, "signed");
  assert.throws(() => prepare({ version: "1.8.40" }));
  assert.throws(() => prepare({ notes: "  " }));
  assert.throws(() => prepare({ platforms: {} }));
  for (const patch of [{ signature: "" }, { signature: "other" }, { url: platform.url + "?other" }]) {
    assert.throws(() => prepare({ platforms: { "windows-x86_64": { ...platform, ...patch } } }));
  }
});
