import { expect, it } from "vitest";
import { workspaceViewport } from "./workspaceViewport";

it.each([
  [3120, 2008, 1.5],
  [3121, 2009, 1.5],
  [1273, 861, 1.25],
  [1861, 1175, 1.75],
  [2481, 1473, 2],
])("preserves a %i × %i native client at %fx scale", (width, height, scale) => {
  const w = width / scale;
  const h = height / scale;
  expect(workspaceViewport(scale, { width, height }, {
    innerWidth: Math.round(w), innerHeight: Math.round(h),
  })).toEqual({ width, height, right: w, bottom: h, synced: true });
});

it("does not hand off controls while Windows and WebView2 report different layouts", () => {
  const view = { innerWidth: 800, innerHeight: 600 };
  for (const client of [undefined, { width: 0, height: 0 }, { width: 3120, height: 2008 }]) {
    expect(workspaceViewport(2, client, view)).toMatchObject({ width: 1600, height: 1200, synced: false });
  }
  expect(workspaceViewport(1.5, { width: 1200, height: 900 }, { innerWidth: 0, innerHeight: 0 }))
    .toMatchObject({ width: 0, height: 0, synced: false });
});
