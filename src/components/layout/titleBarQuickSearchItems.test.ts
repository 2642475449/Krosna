import { describe, expect, it } from "vitest";
import { buildDefaultQuickSearchItems, parseQuickSearchQuery } from "./titleBarQuickSearchItems";

const PROJECT_PATH = "D:/3.project/Termflow";

describe("buildDefaultQuickSearchItems", () => {
  it("keeps MRU order and deduplicates Windows path variants", () => {
    const items = buildDefaultQuickSearchItems(PROJECT_PATH, [
      `${PROJECT_PATH}/src/b.ts`,
      `${PROJECT_PATH}\\src\\B.ts`,
      `${PROJECT_PATH}/a.ts`,
    ]);
    expect(items.map(({ relativePath, parentPath }) => [relativePath, parentPath])).toEqual([
      ["src/b.ts", "src"],
      ["a.ts", "."],
    ]);
  });

  it("limits the empty query to ten recently opened files", () => {
    const paths = Array.from({ length: 14 }, (_, index) => `${PROJECT_PATH}/src/file-${index}.ts`);
    const items = buildDefaultQuickSearchItems(PROJECT_PATH, paths);
    expect(items).toHaveLength(10);
    expect(items[0]?.name).toBe("file-0.ts");
    expect(items[9]?.name).toBe("file-9.ts");
  });
});

describe("parseQuickSearchQuery", () => {
  it("preserves the Windows drive and separates the final line number", () => {
    expect(parseQuickSearchQuery(" D:\\repo\\src\\main.rs:42 ")).toEqual({
      keyword: "D:\\repo\\src\\main.rs",
      line: 42,
    });
    expect(parseQuickSearchQuery("a:1")).toEqual({ keyword: "a", line: 1 });
  });

  it("treats other suffixes as part of the query", () => {
    for (const keyword of ["main.rs:", "main.rs:0", "main.rs:9007199254740993", ":42"]) {
      expect(parseQuickSearchQuery(keyword)).toEqual({ keyword });
    }
  });
});
