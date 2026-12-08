import { expect, it } from "vitest";
import { findTextChange, supportedTarget, tableAlignments, touchesRange } from "./markdownLiveHelpers";

it("maps only the changed text between two file revisions", () => {
  expect(findTextChange("a\nbefore\nz", "a\nafter\nz")).toEqual({ from: 2, to: 8, insert: "after" });
});
it("recognizes selections touching a delimiter from either direction", () => {
  expect(touchesRange([{ from: 1, to: 3 }], 3, 8)).toBe(true);
  expect(touchesRange([{ from: 0, to: 2 }], 3, 8)).toBe(false);
});
it("reads alignment and only permits document resources and supported schemes", () => {
  expect(tableAlignments("| --- | :---: | ---: |")).toEqual(["left", "center", "right"]);
  expect(supportedTarget("<../my doc.md>")).toBe("../my doc.md");
  expect(supportedTarget("javascript:alert(1)")).toBe("");
  expect(supportedTarget("mailto:test@example.com", true)).toBe("");
});
