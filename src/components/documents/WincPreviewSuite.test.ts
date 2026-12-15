// @vitest-environment happy-dom
import { act, createElement } from "react";
import { createRoot } from "react-dom/client";
import { afterEach, beforeEach, expect, it, vi } from "vitest";
import PicturePreview from "@/components/editors/PicturePreview";
import TablePreview from "@/components/documents/TablePreview";
import HexViewer from "@/components/editors/HexViewer";
import { parseProjectTable, readProjectHexChunk } from "@/lib/api";

vi.mock("react-i18next", () => ({ useTranslation: () => ({ t: (key: string) => key }) }));
vi.mock("@/lib/api", () => ({
  parseProjectTable: vi.fn(),
  readProjectHexChunk: vi.fn(),
}));

(globalThis as { IS_REACT_ACT_ENVIRONMENT?: boolean }).IS_REACT_ACT_ENVIRONMENT = true;

let host: HTMLDivElement;
let root: ReturnType<typeof createRoot>;

beforeEach(() => {
  vi.clearAllMocks();
  host = document.createElement("div");
  document.body.append(host);
  root = createRoot(host);
});

afterEach(() => {
  act(() => root.unmount());
  host.remove();
});

it("renders PicturePreview with checkerboard underlay and floating zoom pill", () => {
  act(() =>
    root.render(
      createElement(PicturePreview, {
        src: "data:image/png;base64,iVBORw0KGgo=",
        alt: "logo.png",
        formatLabel: "PNG",
        transparent: true,
      }),
    ),
  );
  expect(host.querySelector(".app-picture-checkerboard")).not.toBeNull();
  expect(host.querySelector("[data-picture-zoom-pill]")).not.toBeNull();
});

it("renders TablePreview with sticky headers, right-aligned numbers, cell inspector card, and sheet bar", async () => {
  vi.mocked(parseProjectTable).mockResolvedValue({
    path: "D:/p/data.xlsx",
    name: "data.xlsx",
    sheets: [
      {
        name: "Q1",
        columns: 2,
        rowCount: 2,
        rows: [
          ["Item", "Amount"],
          ["Server", "1,250"],
        ],
        merges: [],
        truncated: false,
        delimiter: null,
      },
      {
        name: "Q2",
        columns: 1,
        rowCount: 1,
        rows: [["Empty"]],
        merges: [],
        truncated: false,
        delimiter: null,
      },
    ],
  });

  await act(async () =>
    root.render(createElement(TablePreview, { projectPath: "D:/p", path: "D:/p/data.xlsx" })),
  );

  expect(host.querySelector("[data-table-preview]")).not.toBeNull();
  expect(host.querySelector("[data-table-sheet-bar]")?.textContent).toContain("Q1");
  expect(host.querySelector("[data-table-sheet-bar]")?.textContent).toContain("Q2");
  const cells = Array.from(host.querySelectorAll<HTMLTableCellElement>(".app-table-cell"));
  expect(cells[3]?.className).toContain("text-right");
  await act(async () => cells[3]?.click());
  expect(host.querySelector("[data-table-cell-card]")?.textContent).toContain("B2");
  expect(host.querySelector("[data-table-cell-card]")?.textContent).toContain("1,250");
});

it("renders HexViewer with 16-byte rows, uppercase hex bytes, and ASCII column", async () => {
  vi.mocked(readProjectHexChunk).mockResolvedValue({
    path: "D:/p/app.bin",
    name: "app.bin",
    sizeBytes: 4,
    modifiedAtMs: 100,
    offset: 0,
    length: 4,
    dataBase64: btoa("MZ\x00!"),
  });

  await act(async () =>
    root.render(createElement(HexViewer, { projectPath: "D:/p", path: "D:/p/app.bin" })),
  );

  const hexEl = host.querySelector("[data-hex-viewer]")!;
  expect(hexEl).not.toBeNull();
  expect(hexEl.textContent).toContain("00000000");
  expect(hexEl.textContent).toContain("4D");
  expect(hexEl.textContent).toContain("5A");
  expect(hexEl.textContent).toContain("MZ.!");
});
