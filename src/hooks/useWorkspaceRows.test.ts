import { createElement } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { useWorkspaceRows } from "./useWorkspaceRows";
import { useWorkspaceChromeStore } from "@/store/slices/workspaceChrome";

it("leaves rows in the page before presentation without touching the browser or reading data", () => {
  const read = vi.fn();
  function List() {
    const { ref, native } = useWorkspaceRows({ count: 500, rowHeight: 48, read });
    return createElement("div", { ref }, native ? null : "fallback");
  }
  expect(renderToStaticMarkup(createElement(List))).toContain("fallback");
  expect(read).not.toHaveBeenCalled();
});

it("only keeps previously presented groups while a different list frame is pending", () => {
  const { setLists } = useWorkspaceChromeStore.getState();
  const current = () => useWorkspaceChromeStore.getState().lists;
  try {
    setLists(["pinned", "recent"]);
    setLists(["recent", "stale"], true);
    expect(current()).toEqual(["recent"]);
    setLists(["recent", "stale"]);
    expect(current()).toEqual(["recent", "stale"]);
    const previous = current();
    setLists(["recent", "stale"]);
    expect(current()).toBe(previous);
    setLists([], true);
    expect(current()).toEqual([]);
  } finally {
    setLists([]);
  }
});
