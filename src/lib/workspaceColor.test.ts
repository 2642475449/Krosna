import { expect, it } from "vitest";
import { chromeColor } from "./workspaceColor";

it("uses opaque theme tokens and leaves transparent colors to the browser", () => {
  expect(chromeColor(" #08af30 ")).toBe(0x08af30);
  expect(chromeColor("rgb(8, 175, 48)")).toBe(0x08af30);
  expect(chromeColor("rgba(8, 175, 48, 0.3)")).toBeUndefined();
  expect(chromeColor("#fff")).toBe(0xffffff);
  expect(chromeColor("")).toBeUndefined();
});
