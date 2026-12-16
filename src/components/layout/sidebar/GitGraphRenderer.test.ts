import { createElement, type ComponentProps, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { sidebarPalette, type RowSource } from "@/lib/workspaceRows";
import { GitGraphRenderer } from "./GitGraphRenderer";

const bridge = vi.hoisted(() => ({ source: null as RowSource | null, native: true }));
vi.mock("@/hooks/useWorkspaceRows", () => ({
  useWorkspaceRows(source: RowSource | null) {
    bridge.source = source;
    return { ref: { current: null }, native: bridge.native };
  },
}));
vi.mock("antd", () => ({
  Dropdown: ({ children }: { children: ReactNode }) => children,
  Tooltip: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));

const theme = sidebarPalette({ getPropertyValue: () => "#123" } as unknown as CSSStyleDeclaration);
const common = { authorName: "", authorEmail: "", timestampMs: 1 };
const commits = [
  { ...common, oid: "head", shortOid: "abc", summary: "新提交", parentOids: ["base"],
    refs: [{ kind: "head", name: "main" }] },
  { ...common, oid: "base", shortOid: "def", summary: "旧提交", parentOids: [], refs: [] },
];
const files = Array.from({ length: 2000 }, (_, i) => ({
  path: "src/item-" + i + ".ts", oldPath: i === 0 ? "old.ts" : null, status: i === 0 ? "renamed" : "added",
}));

function render(overrides: Partial<ComponentProps<typeof GitGraphRenderer>> = {}, native = true) {
  const props = {
    projectPath: "repo", commits, expandedCommitOid: "head", expandedFiles: files,
    selectedFileKey: "head:src/item-1999.ts", onFileSelect: vi.fn(), onCommitSelect: vi.fn(), ...overrides,
  };
  bridge.native = native;
  const html = renderToStaticMarkup(createElement(GitGraphRenderer, props));
  const source = bridge.source;
  const click = (slot: number) => source?.action?.(slot, {
    phase: "click", slot, part: "graph", double: false, route: 1, view: 1, ctrl: false, shift: false,
    x: 0, y: 0, clientX: 0, clientY: 0, top: 0, serial: 0,
  });
  return { html, props, source, click };
}

it("draws only the visible graph slots and keeps the fallback bounded with many files", () => {
  const { source, html } = render();
  expect(source?.count).toBe(2002);
  expect(html).not.toContain("<svg");
  expect(html).toContain('data-gpui-index="4"');
  expect(html).not.toContain("item-4.ts");
  expect(source?.read(0, theme)).toMatchObject({
    kind: "graph", name: "新提交", node: { oid: "abc", head: true, badges: [{ name: "main" }] },
  });
  expect(source?.read(1, theme)).toMatchObject({
    name: "item-0.ts", file: { old: "old.ts", parent: "src", badge: "R" },
  });
  expect(source?.read(2000, theme)).toMatchObject({ name: "item-1999.ts", selected: true });
  expect(source?.read(2001, theme)).toMatchObject({ name: "旧提交" });
  const web = render({}, false).html;
  expect(web).toContain("<svg");
  expect(web).toContain("item-3.ts");
  expect(web).not.toContain("item-4.ts");
});

it("routes native selections by project, revision and path even at the end of an expansion", () => {
  const { source, click, props } = render();
  click(2000);
  click(2001);
  expect(props.onFileSelect).toHaveBeenCalledExactlyOnceWith(commits[0], files[1999]);
  expect(props.onCommitSelect).toHaveBeenCalledExactlyOnceWith(commits[1]);
  expect(source?.keyAt?.(0)).not.toBe(render({ projectPath: "other" }).source?.keyAt?.(0));
  expect(source?.keyAt?.(1)).not.toBe(render({ expandedCommitOid: null }).source?.keyAt?.(1));
  expect(source?.keyAt?.(1)).not.toBe(render({ expandedFiles: files.slice(1) }).source?.keyAt?.(1));
});

it.each(["empty", "loading", "error"])("keeps one non-actionable row for %s details", (note) => {
  const { source, click, props } = render({
    expandedFiles: note === "empty" ? [] : files,
    expandedFilesLoading: note === "loading", expandedFilesError: note === "error",
  });
  expect(source?.count).toBe(3);
  expect(source?.read(1, theme)).toMatchObject({ kind: "graph", note });
  click(1);
  expect(props.onCommitSelect).not.toHaveBeenCalled();
  expect(props.onFileSelect).not.toHaveBeenCalled();
});

it("keeps unrelated lanes connected through a root commit", () => {
  const { source } = render({
    expandedCommitOid: null,
    commits: [
      { ...commits[0], parentOids: ["root", "other"] },
      { ...commits[1], oid: "root" },
      { ...commits[1], oid: "other" },
    ],
  });
  expect(source?.read(1, theme)).toMatchObject({
    columns: 2,
    links: [{ kind: "line", from: 1, to: 0 }, { kind: "up", from: 0, to: 0 }],
  });
  expect(source?.read(2, theme)).toMatchObject({ links: [{ kind: "up", from: 0, to: 0 }] });
});
