import { expect, it, vi } from "vitest";
import { createGraphDetailCache, nearGraphEnd } from "./gitGraphViewport";

function result(oid: string, count = 1) {
  return {
    oid, body: "", insertions: 1, deletions: 0, changedFiles: count,
    files: Array.from({ length: count }, (_, i) => ({ path: i + ".ts", oldPath: null, status: "added" })),
  };
}

it("waits for a measured viewport within 240 pixels of the real graph bottom", () => {
  expect(nearGraphEnd(0, 0, 120)).toBe(false);
  expect(nearGraphEnd(0, 460, 0)).toBe(false);
  expect(nearGraphEnd(0, 460, 88)).toBe(true);
  expect(nearGraphEnd(0, 460, 2200)).toBe(false);
  expect(nearGraphEnd(1500, 460, 2200)).toBe(true);
  expect(nearGraphEnd(1500, 460, 2200 + 120 * 22)).toBe(false);
});

it("shares details between hover and click without keeping failed or very large responses", async () => {
  const cache = createGraphDetailCache();
  const load = vi.fn(async () => result("head"));
  const first = cache.load("head", load);
  expect(cache.load("head", load)).toBe(first);
  await first;
  await cache.load("head", load);
  expect(load).toHaveBeenCalledTimes(1);
  await expect(cache.load("bad", () => Promise.reject(new Error("bad")))).rejects.toThrow("bad");
  const retry = vi.fn(async () => result("bad", 501));
  await cache.load("bad", retry);
  await cache.load("bad", retry);
  expect(retry).toHaveBeenCalledTimes(2);
});

it("evicts old entries and ignores late responses after a repository change", async () => {
  const cache = createGraphDetailCache();
  const original = cache.load("head", async () => result("head", 501));
  cache.clear();
  const current = cache.load("head", async () => result("head"));
  await original;
  expect(cache.load("head", async () => result("head"))).toBe(current);
  for (let i = 0; i < 32; i++) await cache.load(String(i), async () => result(String(i)));
  expect(cache.load("head", async () => result("head"))).not.toBe(current);
});
