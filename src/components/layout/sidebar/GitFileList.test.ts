import { createElement, type ComponentProps, type ReactNode } from "react";
import { renderToStaticMarkup } from "react-dom/server";
import { expect, it, vi } from "vitest";
import { sidebarPalette, type RowSource } from "@/lib/workspaceRows";
import type { SidebarAction } from "@/lib/workspaceSidebarInput";
import { GitFileList } from "./GitFileList";

const bridge = vi.hoisted(() => ({ source: null as RowSource | null, native: true }));
vi.mock("@/hooks/useWorkspaceRows", () => ({
  useWorkspaceRows(source: RowSource | null) {
    bridge.source = source;
    return { ref: { current: null }, native: bridge.native, interactive: bridge.native };
  },
}));
vi.mock("antd", () => ({
  Dropdown: ({ children }: { children: ReactNode }) => children,
  Button: () => null,
  Tooltip: ({ children }: { children: ReactNode }) => children,
}));
vi.mock("@ant-design/icons", () => ({
  CheckOutlined: () => null, DownOutlined: () => null, MinusOutlined: () => null,
}));

const theme = sidebarPalette({ getPropertyValue: () => "#123" } as unknown as CSSStyleDeclaration);

function render(changes: Partial<ComponentProps<typeof GitFileList>> = {}, native = true) {
  const props: ComponentProps<typeof GitFileList> = {
    projectPath: "D:/one", staged: true, actionText: "unstage", sectionTitle: "staged",
    files: [
      { path: "src/入口.ts", oldPath: "old.ts", statusType: "renamed", insertions: 5, deletions: 1, staged: true },
      { path: "src/gone.ts", statusType: "deleted", staged: true },
    ],
    activeDiffKey: "staged-src/入口.ts", openingDiffPath: null, collapsed: false,
    onViewDiff: vi.fn(), onToggleFile: vi.fn(), onToggleAll: vi.fn(), onToggleCollapse: vi.fn(),
    buildFileMenu: () => ({ items: [] }), ...changes,
  };
  bridge.native = native;
  const html = renderToStaticMarkup(createElement(GitFileList, props));
  const source = bridge.source;
  const click = (index: number, part: "git" | "toggle", double = false) => {
    const event: Parameters<SidebarAction>[1] = {
      phase: "click", slot: index, part, double, route: 1, view: 1, ctrl: false, shift: false,
      x: 0, y: 0, clientX: 0, clientY: 0, top: 0, serial: 0,
    };
    source?.action?.(index, event);
  };
  return { html, source, props, click };
}

it("keeps Git metadata in native rows and restores the full fallback when presentation ends", () => {
  const { source, html } = render();
  expect(source?.read(0, theme)).toMatchObject({
    kind: "git", name: "入口.ts", parent: "src", old: "old.ts", change: "R",
    selected: true, staged: true, added: "+5", removed: "-1",
  });
  expect(source?.read(1, theme)).toMatchObject({ change: "D", selected: false, added: undefined });
  expect(html).toContain('data-gpui-index="0"');
  expect(html).not.toContain("git-file-diff-stats");
  expect(html).not.toContain("app-seti-file-icon");
  expect(render({}, false).html).toContain("git-file-diff-stats");
  expect(render({ collapsed: true }).source).toBeNull();
});

it("uses the same diff and stage commands for native preview, pinned and read-only Git rows", () => {
  const { click, props, source } = render();
  click(0, "git");
  expect(props.onViewDiff).toHaveBeenCalledWith("src/入口.ts", true, "old.ts", true, true, "renamed");
  click(1, "git", true);
  expect(props.onViewDiff).toHaveBeenCalledWith("src/gone.ts", true, undefined, false, false, "deleted");
  click(0, "toggle");
  click(0, "toggle", true);
  expect(props.onToggleFile).toHaveBeenCalledExactlyOnceWith(props.files[0]);
  const disabled = render({ actionsDisabled: true });
  disabled.click(0, "toggle");
  expect(disabled.props.onToggleFile).not.toHaveBeenCalled();
  const key = source?.keyAt?.(0);
  expect(key).toBeTruthy();
  expect(disabled.source?.keyAt?.(0)).not.toBe(key);
  expect(render({ staged: false }).source?.keyAt?.(0)).not.toBe(key);
  expect(render({ projectPath: "D:/two" }).source?.keyAt?.(0)).not.toBe(key);
});
