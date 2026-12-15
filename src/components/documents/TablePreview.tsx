import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent as ReactKeyboardEvent,
} from "react";
import { Button, Empty, Spin, Tooltip, message } from "antd";
import {
  CheckOutlined,
  CloseOutlined,
  CopyOutlined,
  FolderOpenOutlined,
  ReloadOutlined,
  TableOutlined,
} from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { parseProjectTable } from "@/lib/api";
import {
  columnName,
  formatSelectionAsTsv,
  isNumericCell,
  parseDelimitedSheet,
  selectionBounds,
  type TableSelection,
} from "@/lib/tablePreview";
import type { TableDocumentPayload, TableSheetPayload } from "@/types";

const ROW_HEIGHT = 28;
const OVERSCAN_ROWS = 12;
const MEASURED_ROWS = 200;
const COLUMN_MIN = 72;
const COLUMN_MAX = 320;
const CHAR_WIDTH_ESTIMATE = 7.4;
const CELL_HPAD = 18;

export interface TablePreviewProps {
  projectPath: string;
  path: string;
  modifiedAtMs?: number | null;
  sizeBytes?: number | null;
  liveDelimitedText?: string | null;
  onOpenExternal?: () => void;
}

function estimateColumnWidths(sheet: TableSheetPayload): number[] {
  const widths = new Array<number>(sheet.columns).fill(COLUMN_MIN);
  const sampleRows = Math.min(sheet.rows.length, MEASURED_ROWS);
  const skipMerged = new Set<string>();
  for (const merge of sheet.merges) {
    if (merge.right > merge.left) {
      for (let r = merge.top; r <= merge.bottom && r < sampleRows; r++) {
        for (let c = merge.left; c <= merge.right; c++) {
          skipMerged.add(`${r}:${c}`);
        }
      }
    }
  }
  for (let r = 0; r < sampleRows; r++) {
    const row = sheet.rows[r] ?? [];
    for (let c = 0; c < row.length && c < sheet.columns; c++) {
      if (skipMerged.has(`${r}:${c}`)) continue;
      const firstLine = (row[c] ?? "").split(/\r?\n/, 1)[0] ?? "";
      if (!firstLine) continue;
      const estimated = Math.ceil(firstLine.length * CHAR_WIDTH_ESTIMATE + CELL_HPAD);
      if (estimated > widths[c]) {
        widths[c] = Math.min(COLUMN_MAX, estimated);
      }
    }
  }
  return widths;
}

export default function TablePreview({
  projectPath,
  path,
  modifiedAtMs,
  sizeBytes,
  liveDelimitedText = null,
  onOpenExternal,
}: TablePreviewProps) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const [tableDoc, setTableDoc] = useState<TableDocumentPayload | null>(null);
  const [loading, setLoading] = useState(liveDelimitedText === null);
  const showSpinner = useDelayedLoading(loading);
  const [error, setError] = useState<string | null>(null);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [sheetIndex, setSheetIndex] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(480);
  const [selection, setSelection] = useState<TableSelection>({
    anchorRow: 0,
    anchorCol: 0,
    headRow: 0,
    headCol: 0,
  });
  const [inspectorDismissed, setInspectorDismissed] = useState(false);
  const [copiedCell, setCopiedCell] = useState(false);

  useEffect(() => {
    if (liveDelimitedText !== null) {
      setLoading(false);
      setError(null);
      return;
    }
    let cancelled = false;
    setLoading(true);
    setError(null);
    void parseProjectTable(projectPath, path)
      .then((payload) => {
        if (!cancelled) {
          setTableDoc(payload);
          setSheetIndex(0);
          setSelection({ anchorRow: 0, anchorCol: 0, headRow: 0, headCol: 0 });
          setInspectorDismissed(false);
        }
      })
      .catch((reason) => {
        if (!cancelled) {
          setError(reason instanceof Error ? reason.message : String(reason));
        }
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [liveDelimitedText, modifiedAtMs, path, projectPath, reloadVersion, sizeBytes]);

  const sheets = useMemo<TableSheetPayload[]>(() => {
    if (liveDelimitedText !== null) {
      const forced = path.toLowerCase().endsWith(".tsv") ? "\t" : undefined;
      return [parseDelimitedSheet(liveDelimitedText, forced)];
    }
    return tableDoc?.sheets ?? [];
  }, [liveDelimitedText, path, tableDoc]);

  const activeSheet = sheets[sheetIndex] ?? sheets[0] ?? null;

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () => setViewportHeight(el.clientHeight || 480);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [activeSheet]);

  const columnWidths = useMemo(
    () => (activeSheet ? estimateColumnWidths(activeSheet) : []),
    [activeSheet],
  );

  const hiddenMergeCells = useMemo(() => {
    const map = new Map<string, { top: number; left: number }>();
    const spans = new Map<string, { rowSpan: number; colSpan: number }>();
    if (!activeSheet) return { hidden: map, spans };
    for (const m of activeSheet.merges) {
      spans.set(`${m.top}:${m.left}`, {
        rowSpan: m.bottom - m.top + 1,
        colSpan: m.right - m.left + 1,
      });
      for (let r = m.top; r <= m.bottom; r++) {
        for (let c = m.left; c <= m.right; c++) {
          if (r !== m.top || c !== m.left) {
            map.set(`${r}:${c}`, { top: m.top, left: m.left });
          }
        }
      }
    }
    return { hidden: map, spans };
  }, [activeSheet]);

  const totalRows = activeSheet?.rowCount ?? 0;
  const totalCols = Math.max(activeSheet?.columns ?? 0, 1);
  const startRow = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS);
  const endRow = Math.min(
    totalRows,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN_ROWS,
  );
  const topSpacerHeight = startRow * ROW_HEIGHT;
  const bottomSpacerHeight = Math.max(0, (totalRows - endRow) * ROW_HEIGHT);
  const rowNumberWidth = Math.max(44, String(Math.max(1, totalRows)).length * 9 + 18);

  const bounds = selectionBounds(selection);
  const isSingleCellSelected =
    bounds.top === bounds.bottom && bounds.left === bounds.right;
  const selectedCellValue =
    activeSheet?.rows[bounds.top]?.[bounds.left] ?? "";
  const showInspectorCard =
    Boolean(activeSheet) &&
    isSingleCellSelected &&
    !inspectorDismissed &&
    (selectedCellValue.length > 0 || bounds.top > 0 || bounds.left > 0);

  const copySelection = useCallback(async () => {
    if (!activeSheet) return;
    const text = formatSelectionAsTsv(activeSheet, selection);
    try {
      await navigator.clipboard.writeText(text);
      setCopiedCell(true);
      window.setTimeout(() => setCopiedCell(false), 1400);
    } catch {
      message.error(t("fileTabs.markdownCopyFailed"));
    }
  }, [activeSheet, selection, t]);

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (!activeSheet) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void copySelection();
      return;
    }
    if (event.key === "Escape") {
      setInspectorDismissed(true);
      return;
    }
    let nextRow = selection.headRow;
    let nextCol = selection.headCol;
    if (event.key === "ArrowDown") nextRow = Math.min(Math.max(0, totalRows - 1), nextRow + 1);
    else if (event.key === "ArrowUp") nextRow = Math.max(0, nextRow - 1);
    else if (event.key === "ArrowRight" || event.key === "Tab") nextCol = Math.min(totalCols - 1, nextCol + 1);
    else if (event.key === "ArrowLeft") nextCol = Math.max(0, nextCol - 1);
    else if (event.key === "Home") nextCol = 0;
    else if (event.key === "End") nextCol = totalCols - 1;
    else return;

    event.preventDefault();
    setInspectorDismissed(false);
    setSelection((prev) => ({
      anchorRow: event.shiftKey ? prev.anchorRow : nextRow,
      anchorCol: event.shiftKey ? prev.anchorCol : nextCol,
      headRow: nextRow,
      headCol: nextCol,
    }));
  };

  if (loading) {
    if (!showSpinner) return <div className="h-full" />;
    return (
      <div className="flex h-full items-center justify-center">
        <Spin description={t("fileTabs.loading")} />
      </div>
    );
  }

  if (error || !activeSheet) {
    return (
      <div className="flex h-full items-center justify-center px-6">
        <Empty
          image={<TableOutlined className="text-5xl text-[var(--cs-text-tertiary)]" />}
          description={error ?? t("fileTabs.officePreviewUnavailable")}
        >
          <div className="flex justify-center gap-2">
            <Button icon={<ReloadOutlined />} onClick={() => setReloadVersion((v) => v + 1)}>
              {t("common.retry")}
            </Button>
            {onOpenExternal ? (
              <Button icon={<FolderOpenOutlined />} onClick={onOpenExternal}>
                {t("common.openInAssociatedApp")}
              </Button>
            ) : null}
          </div>
        </Empty>
      </div>
    );
  }

  const showBottomBar = sheets.length > 1 || activeSheet.truncated;
  const colIndices = Array.from({ length: totalCols }, (_, i) => i);

  return (
    <div
      data-table-preview
      tabIndex={0}
      onKeyDown={handleKeyDown}
      className="app-table-preview relative flex h-full min-h-0 flex-col bg-[var(--cs-bg-card-solid)] outline-none"
    >
      <div
        ref={scrollRef}
        onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
        className="app-thin-scrollbar min-h-0 flex-1 overflow-auto"
      >
        <table className="app-table-grid border-separate border-spacing-0 text-[12px]">
          <thead>
            <tr>
              <th
                className="app-table-corner sticky left-0 top-0 z-30 border-b border-r border-[var(--cs-border-sidebar)] bg-[var(--cs-bg-header)]"
                style={{ width: rowNumberWidth, minWidth: rowNumberWidth, height: ROW_HEIGHT }}
              />
              {colIndices.map((c) => {
                const colActive = c >= bounds.left && c <= bounds.right;
                const width = columnWidths[c] ?? COLUMN_MIN;
                return (
                  <th
                    key={c}
                    scope="col"
                    data-active={colActive ? "true" : "false"}
                    className="app-table-col-header sticky top-0 z-20 select-none border-b border-r border-[var(--cs-border-sidebar)] px-2 text-center font-mono text-[12px] font-medium tabular-nums"
                    style={{ width, minWidth: width, maxWidth: width, height: ROW_HEIGHT }}
                    onClick={() => {
                      setInspectorDismissed(true);
                      setSelection({
                        anchorRow: 0,
                        anchorCol: c,
                        headRow: Math.max(0, totalRows - 1),
                        headCol: c,
                      });
                    }}
                  >
                    {columnName(c)}
                  </th>
                );
              })}
            </tr>
          </thead>
          <tbody>
            {topSpacerHeight > 0 ? (
              <tr aria-hidden="true">
                <td colSpan={totalCols + 1} style={{ height: topSpacerHeight, padding: 0, border: 0 }} />
              </tr>
            ) : null}
            {Array.from({ length: Math.max(0, endRow - startRow) }, (_, offset) => {
              const r = startRow + offset;
              const row = activeSheet.rows[r] ?? [];
              const rowActive = r >= bounds.top && r <= bounds.bottom;
              return (
                <tr key={r} style={{ height: ROW_HEIGHT }}>
                  <th
                    scope="row"
                    data-active={rowActive ? "true" : "false"}
                    className="app-table-row-header sticky left-0 z-10 select-none border-b border-r border-[var(--cs-border-sidebar)] px-2 text-right font-mono text-[12px] font-normal tabular-nums"
                    style={{ width: rowNumberWidth, minWidth: rowNumberWidth, height: ROW_HEIGHT }}
                    onClick={() => {
                      setInspectorDismissed(true);
                      setSelection({
                        anchorRow: r,
                        anchorCol: 0,
                        headRow: r,
                        headCol: totalCols - 1,
                      });
                    }}
                  >
                    {r + 1}
                  </th>
                  {colIndices.map((c) => {
                    if (hiddenMergeCells.hidden.has(`${r}:${c}`)) {
                      return null;
                    }
                    const span = hiddenMergeCells.spans.get(`${r}:${c}`);
                    const rawValue = row[c] ?? "";
                    const singleLine = rawValue.split(/\r?\n/, 1)[0] ?? "";
                    const numeric = isNumericCell(rawValue);
                    const selected =
                      r >= bounds.top &&
                      r <= bounds.bottom &&
                      c >= bounds.left &&
                      c <= bounds.right;
                    const width = columnWidths[c] ?? COLUMN_MIN;
                    return (
                      <td
                        key={c}
                        rowSpan={span?.rowSpan}
                        colSpan={span?.colSpan}
                        data-selected={selected ? "true" : "false"}
                        className={`app-table-cell border-b border-r border-[var(--cs-border-card)] px-2 ${
                          numeric ? "text-right font-mono tabular-nums" : "text-left"
                        }`}
                        style={{
                          width: span ? undefined : width,
                          minWidth: width,
                          maxWidth: span ? undefined : width,
                          height: ROW_HEIGHT,
                        }}
                        onClick={(event) => {
                          setInspectorDismissed(false);
                          setSelection((prev) => ({
                            anchorRow: event.shiftKey ? prev.anchorRow : r,
                            anchorCol: event.shiftKey ? prev.anchorCol : c,
                            headRow: r,
                            headCol: c,
                          }));
                        }}
                      >
                        <div className="truncate">{singleLine}</div>
                      </td>
                    );
                  })}
                </tr>
              );
            })}
            {bottomSpacerHeight > 0 ? (
              <tr aria-hidden="true">
                <td colSpan={totalCols + 1} style={{ height: bottomSpacerHeight, padding: 0, border: 0 }} />
              </tr>
            ) : null}
          </tbody>
        </table>
      </div>

      {showInspectorCard ? (
        <div
          data-table-cell-card
          className="app-table-inspector-card absolute bottom-12 right-4 z-30 flex max-h-[320px] min-w-[280px] max-w-[480px] flex-col rounded-[8px] border border-[var(--cs-border-card)] bg-[var(--cs-bg-elevated)]"
        >
          <div className="flex shrink-0 items-center justify-between gap-2 border-b border-[var(--cs-border-sidebar)] px-3 py-1.5">
            <span className="font-mono text-[12px] font-medium tabular-nums text-[var(--cs-text-secondary)]">
              {columnName(bounds.left)}
              {bounds.top + 1}
            </span>
            <div className="flex items-center gap-1">
              <Tooltip title={t("common.copy")} mouseEnterDelay={0.4}>
                <button
                  type="button"
                  className="app-preview-pill-btn"
                  aria-label={t("common.copy")}
                  onClick={() => {
                    void copySelection();
                  }}
                >
                  {copiedCell ? <CheckOutlined /> : <CopyOutlined />}
                </button>
              </Tooltip>
              <button
                type="button"
                className="app-preview-pill-btn"
                aria-label={t("common.close")}
                onClick={() => setInspectorDismissed(true)}
              >
                <CloseOutlined />
              </button>
            </div>
          </div>
          <div className="app-thin-scrollbar overflow-auto whitespace-pre-wrap break-words px-3 py-2.5 font-mono text-[12px] leading-relaxed text-[var(--cs-text-primary)]">
            {selectedCellValue || <span className="text-[var(--cs-text-tertiary)]">{t("fileTabs.tableEmptyCell")}</span>}
          </div>
        </div>
      ) : null}

      {showBottomBar ? (
        <div
          data-table-sheet-bar
          className="flex h-9 shrink-0 items-center justify-between gap-3 border-t border-[var(--cs-border-sidebar)] bg-[var(--cs-bg-header)] px-2"
        >
          <div className="app-scrollbar-none flex min-w-0 flex-1 items-center gap-1 overflow-x-auto" role="tablist">
            {sheets.map((sheet, index) => {
              const selected = index === sheetIndex;
              const label = sheet.name || t("fileTabs.tableSheetDefault", { index: index + 1 });
              return (
                <button
                  key={`${label}-${index}`}
                  type="button"
                  role="tab"
                  aria-selected={selected}
                  data-active={selected ? "true" : "false"}
                  className="app-table-sheet-tab shrink-0 rounded-[6px] px-2.5 py-1 text-[12px] transition-colors"
                  onClick={() => {
                    setSheetIndex(index);
                    setScrollTop(0);
                    setSelection({ anchorRow: 0, anchorCol: 0, headRow: 0, headCol: 0 });
                    setInspectorDismissed(false);
                    if (scrollRef.current) scrollRef.current.scrollTop = 0;
                  }}
                >
                  {label}
                </button>
              );
            })}
          </div>
          {activeSheet.truncated ? (
            <span className="shrink-0 font-mono text-[12px] text-[var(--cs-text-secondary)]">
              {t("fileTabs.tableTruncated")}
            </span>
          ) : null}
        </div>
      ) : null}
    </div>
  );
}
