import { describe, expect, it, vi } from "vitest";
import { chromeRect, intersects } from "./useWorkspaceChrome";

vi.mock("@/lib/api", () => ({}));

describe("workspace chrome", () => {
  it("preserves shared pixel edges at fractional display scale", () => {
    const a = chromeRect({ left: 0, top: 0, right: 40.5, bottom: 40 }, 1.25);
    const b = chromeRect({ left: 40.5, top: 0, right: 81, bottom: 40 }, 1.25);
    expect(a[0] + a[2]).toBe(b[0]);
    expect(b[0] + b[2]).toBe(101);
    expect(b[3]).toBe(50);
  });

  it("lets a popup cover only the intersecting chrome region", () => {
    const rect = (left: number, top: number, width: number, height: number) =>
      ({ left, top, right: left + width, bottom: top + height, width, height }) as DOMRect;
    expect(intersects(rect(0,0,800,40), rect(20,40,200,100))).toBe(false);
    expect(intersects(rect(0,40,240,500), rect(20,40,200,100))).toBe(true);
    expect(intersects(rect(0,40,240,500), rect(20,40,0,0))).toBe(false);
  });

  it("anchors controls to the native edge even if the web layout rounded the viewport", () => {
    const client = { width: 3120, height: 2008 };
    const rect = chromeRect({ left: 0, top: 1311, right: 2080, bottom: 1339 }, 1.5, client);
    expect(rect[1] + rect[3]).toBe(client.height);
    expect(chromeRect({ left: 0, top: 0, right: 2081, bottom: 40 }, 1.5, { ...client, width: 3121 }))
      .toEqual([0, 0, 3121, 60]);
    expect(chromeRect({ left: 0, top: 0, right: 2080, bottom: 40 }, 1.5, { ...client, width: 3121 }))
      .toEqual([0, 0, 3120, 60]);
  });
});
