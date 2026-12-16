import { expect, it } from "vitest";
import themeCss from "../styles/themes.css?raw";
import { getContrastRatio, MIN_TEXT_CONTRAST_RATIO, readThemeVariables } from "./colorContrast";
import { graphBadgeColors, graphColor, graphGeometry, graphPath, graphSlot } from "./workspaceGit";

const color = "#246";
const lane = (id: string) => ({ id, color });

it("indexes the entire viewport independently of the number of files in the expanded commit", () => {
  expect(graphSlot(7, -1, 0)).toEqual({ commit: 7, file: -1 });
  expect(graphSlot(7, 7, 60000)).toEqual({ commit: 7, file: -1 });
  expect(graphSlot(8, 7, 60000)).toEqual({ commit: 7, file: 0 });
  expect(graphSlot(60007, 7, 60000)).toEqual({ commit: 7, file: 59999 });
  expect(graphSlot(60008, 7, 60000)).toEqual({ commit: 8, file: -1 });
  expect(graphSlot(2, 0, 1)).toEqual({ commit: 1, file: -1 });
});

it("encodes a branch fork and its first-parent continuation without sending commit IDs", () => {
  const { columns, lane: point, links } = graphGeometry(
    { oid: "merge", parentOids: ["left", "right"] }, [], [lane("left"), lane("right")], color,
  );
  expect([columns, point]).toEqual([2, 0]);
  expect(links).toEqual([
    { kind: "fork", from: 0, to: 1, color },
    { kind: "down", from: 0, to: 0, color },
  ]);
  expect(links.map(edge => graphPath(edge, 11, 5))).toEqual(["M11 11 H11 A11 11 0 0 1 22 22", "M11 11 V22"]);
});

it("merges duplicate incoming lanes and shifts the remaining lane onto its next column", () => {
  const { links } = graphGeometry(
    { oid: "join", parentOids: ["base"] },
    [lane("join"), lane("join"), lane("next")], [lane("base"), lane("next")], color,
  );
  expect(links.map(edge => edge.kind)).toEqual(["join", "line", "up", "down"]);
  expect(graphPath(links[0], 11, 5)).toBe("M22 0 A11 11 0 0 1 11 11 H11");
  expect(graphPath(links[1], 11, 5)).toContain("22 16 V22");
  expect(graphColor(color)).toBe(0x224466);
  expect(() => graphColor("not-a-color")).toThrow();
});

it.each(["light-glass", "light-warm", "dark-starry", "dark-mocha"])(
  "preserves legible branch and tag colors in %s", theme => {
    const tokens = readThemeVariables(themeCss, theme);
    const palette = { text: graphColor(tokens["text-primary"]), card: graphColor(tokens["bg-card-solid"]) };
    const hex = (n: number) => "#" + n.toString(16).padStart(6, "0");
    for (const value of ["#FFB000", "#DC267F", "#994F00", "#40B0A6", "#B66DFF", "#59a4f9", "#B180D7", "#EA5C00"]) {
      const { color, ink } = graphBadgeColors(value, palette);
      expect(getContrastRatio(hex(ink), hex(color))).toBeGreaterThanOrEqual(MIN_TEXT_CONTRAST_RATIO);
    }
  },
);
