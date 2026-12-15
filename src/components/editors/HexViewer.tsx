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
  CopyOutlined,
  FieldBinaryOutlined,
  FolderOpenOutlined,
  ReloadOutlined,
} from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { readProjectHexChunk } from "@/lib/api";

const BYTES_PER_ROW = 16;
const CHUNK_BYTES = 4096; // 256 rows per IPC chunk
const MAX_CACHED_CHUNKS = 32;
const ROW_HEIGHT = 24;
const OVERSCAN_ROWS = 12;

export interface HexViewerProps {
  projectPath: string;
  path: string;
  sizeBytes?: number | null;
  modifiedAtMs?: number | null;
  onOpenExternal?: () => void;
}

function decodeBase64Bytes(base64: string): Uint8Array {
  if (!base64) return new Uint8Array(0);
  const binary = atob(base64);
  const out = new Uint8Array(binary.length);
  for (let i = 0; i < binary.length; i++) {
    out[i] = binary.charCodeAt(i);
  }
  return out;
}

function formatHexOffset(offset: number, totalSize: number): string {
  const digits = totalSize > 0xffffffff ? 12 : 8;
  return offset.toString(16).toUpperCase().padStart(digits, "0");
}

function formatByteSize(bytes: number): string {
  if (bytes < 1024) return `${bytes} B`;
  const units = ["KB", "MB", "GB"];
  let val = bytes / 1024;
  let idx = 0;
  while (val >= 1024 && idx < units.length - 1) {
    val /= 1024;
    idx += 1;
  }
  return `${val.toFixed(val >= 10 ? 1 : 2)} ${units[idx]}`;
}

function toAsciiChar(byte: number): string {
  return byte >= 0x20 && byte <= 0x7e ? String.fromCharCode(byte) : ".";
}

export default function HexViewer({
  projectPath,
  path,
  sizeBytes: knownSizeBytes = null,
  modifiedAtMs,
  onOpenExternal,
}: HexViewerProps) {
  const { t } = useTranslation();
  const scrollRef = useRef<HTMLDivElement | null>(null);
  const chunksRef = useRef<Map<number, Uint8Array>>(new Map());
  const inFlightRef = useRef<Set<number>>(new Set());

  const [sizeBytes, setSizeBytes] = useState<number>(knownSizeBytes ?? 0);
  const [chunkRevision, setChunkRevision] = useState(0);
  const [loading, setLoading] = useState(true);
  const showSpinner = useDelayedLoading(loading);
  const [error, setError] = useState<string | null>(null);
  const [reloadVersion, setReloadVersion] = useState(0);
  const [scrollTop, setScrollTop] = useState(0);
  const [viewportHeight, setViewportHeight] = useState(480);
  const [anchorByte, setAnchorByte] = useState<number>(0);
  const [headByte, setHeadByte] = useState<number>(0);
  const [copiedMode, setCopiedMode] = useState<"hex" | "ascii" | null>(null);

  const loadChunk = useCallback(
    async (chunkIndex: number, isInitial = false) => {
      if (chunksRef.current.has(chunkIndex) || inFlightRef.current.has(chunkIndex)) {
        return;
      }
      inFlightRef.current.add(chunkIndex);
      try {
        const result = await readProjectHexChunk(
          projectPath,
          path,
          chunkIndex * CHUNK_BYTES,
          CHUNK_BYTES,
        );
        const bytes = decodeBase64Bytes(result.dataBase64);
        const cache = chunksRef.current;
        if (cache.size >= MAX_CACHED_CHUNKS) {
          const oldest = cache.keys().next().value;
          if (oldest !== undefined) cache.delete(oldest);
        }
        cache.set(chunkIndex, bytes);
        setSizeBytes(result.sizeBytes);
        setError(null);
        setChunkRevision((v) => v + 1);
      } catch (reason) {
        if (isInitial) {
          setError(reason instanceof Error ? reason.message : String(reason));
        }
      } finally {
        inFlightRef.current.delete(chunkIndex);
        if (isInitial) setLoading(false);
      }
    },
    [path, projectPath],
  );

  useEffect(() => {
    chunksRef.current = new Map();
    inFlightRef.current = new Set();
    setLoading(true);
    setError(null);
    setAnchorByte(0);
    setHeadByte(0);
    setScrollTop(0);
    void loadChunk(0, true);
  }, [loadChunk, modifiedAtMs, path, projectPath, reloadVersion]);

  useEffect(() => {
    const el = scrollRef.current;
    if (!el) return;
    const measure = () => setViewportHeight(el.clientHeight || 480);
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(el);
    return () => observer.disconnect();
  }, [loading, error]);

  const totalRows = Math.max(1, Math.ceil(sizeBytes / BYTES_PER_ROW));
  const startRow = Math.max(0, Math.floor(scrollTop / ROW_HEIGHT) - OVERSCAN_ROWS);
  const endRow = Math.min(
    totalRows,
    Math.ceil((scrollTop + viewportHeight) / ROW_HEIGHT) + OVERSCAN_ROWS,
  );

  useEffect(() => {
    if (loading || error || sizeBytes === 0) return;
    const firstChunk = Math.floor((startRow * BYTES_PER_ROW) / CHUNK_BYTES);
    const lastChunk = Math.floor((Math.max(0, endRow - 1) * BYTES_PER_ROW) / CHUNK_BYTES);
    for (let idx = firstChunk; idx <= lastChunk; idx++) {
      if (!chunksRef.current.has(idx)) {
        void loadChunk(idx, false);
      }
    }
  }, [endRow, error, loadChunk, loading, sizeBytes, startRow]);

  const getByteAt = useCallback(
    (offset: number): number | null => {
      if (offset < 0 || offset >= sizeBytes) return null;
      const chunkIndex = Math.floor(offset / CHUNK_BYTES);
      const chunk = chunksRef.current.get(chunkIndex);
      if (!chunk) return null;
      const within = offset - chunkIndex * CHUNK_BYTES;
      return within < chunk.length ? chunk[within] : null;
    },
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [chunkRevision, sizeBytes],
  );

  const selectionStart = sizeBytes === 0 ? 0 : Math.min(anchorByte, headByte);
  const selectionEnd = sizeBytes === 0 ? -1 : Math.min(sizeBytes - 1, Math.max(anchorByte, headByte));
  const selectedCount = selectionEnd >= selectionStart ? selectionEnd - selectionStart + 1 : 0;
  const focusedByteValue = useMemo(
    () => (sizeBytes > 0 ? getByteAt(headByte) : null),
    [getByteAt, headByte, sizeBytes],
  );

  const copySelected = useCallback(
    async (mode: "hex" | "ascii") => {
      if (selectedCount <= 0) return;
      const cappedEnd = Math.min(selectionEnd, selectionStart + 1024 * 1024 - 1);
      const parts: string[] = [];
      for (let offset = selectionStart; offset <= cappedEnd; offset++) {
        const b = getByteAt(offset);
        if (b === null) continue;
        parts.push(
          mode === "hex" ? b.toString(16).toUpperCase().padStart(2, "0") : toAsciiChar(b),
        );
      }
      const text = mode === "hex" ? parts.join(" ") : parts.join("");
      try {
        await navigator.clipboard.writeText(text);
        setCopiedMode(mode);
        window.setTimeout(() => setCopiedMode(null), 1400);
      } catch {
        message.error(t("fileTabs.markdownCopyFailed"));
      }
    },
    [getByteAt, selectedCount, selectionEnd, selectionStart, t],
  );

  const handleKeyDown = (event: ReactKeyboardEvent<HTMLDivElement>) => {
    if (sizeBytes === 0) return;
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "c") {
      event.preventDefault();
      void copySelected("hex");
      return;
    }
    let next = headByte;
    if (event.key === "ArrowRight") next = Math.min(sizeBytes - 1, headByte + 1);
    else if (event.key === "ArrowLeft") next = Math.max(0, headByte - 1);
    else if (event.key === "ArrowDown") next = Math.min(sizeBytes - 1, headByte + BYTES_PER_ROW);
    else if (event.key === "ArrowUp") next = Math.max(0, headByte - BYTES_PER_ROW);
    else return;
    event.preventDefault();
    setHeadByte(next);
    if (!event.shiftKey) setAnchorByte(next);
  };

  if (loading) {
    if (!showSpinner) return <div className="h-full" />;
    return (
      <div className="flex h-full items-center justify-center">
        <Spin description={t("fileTabs.loading")} />
      </div>
    );
  }

  if (error) {
    return (
      <div className="flex h-full items-center justify-center px-6">
        <Empty
          image={<FieldBinaryOutlined className="text-5xl text-[var(--cs-text-tertiary)]" />}
          description={error}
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

  const topSpacer = startRow * ROW_HEIGHT;
  const bottomSpacer = Math.max(0, (totalRows - endRow) * ROW_HEIGHT);

  return (
    <div
      data-hex-viewer
      tabIndex={0}
      onKeyDown={handleKeyDown}
      className="app-hex-viewer flex h-full min-h-0 flex-col bg-[var(--cs-bg-card-solid)] outline-none"
    >
      <div className="flex h-9 shrink-0 items-center justify-between gap-3 border-b border-[var(--cs-border-sidebar)] bg-[var(--cs-bg-header)] px-3 text-[12px]">
        <div className="flex min-w-0 items-center gap-3 font-mono text-[12px] tabular-nums text-[var(--cs-text-secondary)]">
          <span>HEX · {formatByteSize(sizeBytes)}</span>
          {sizeBytes > 0 ? (
            <>
              <span className="h-3 w-px bg-[var(--cs-border-sidebar)]" aria-hidden="true" />
              <span>
                0x{formatHexOffset(headByte, sizeBytes)}
                {focusedByteValue !== null
                  ? ` = 0x${focusedByteValue.toString(16).toUpperCase().padStart(2, "0")} (${focusedByteValue})`
                  : ""}
              </span>
              {selectedCount > 1 ? (
                <span>
                  {t("fileTabs.hexSelectedBytes", { count: selectedCount })}
                </span>
              ) : null}
            </>
          ) : null}
        </div>
        <div className="flex shrink-0 items-center gap-1">
          <Tooltip title={t("fileTabs.hexCopyHex")} mouseEnterDelay={0.4}>
            <Button
              size="small"
              type="text"
              icon={copiedMode === "hex" ? <CheckOutlined /> : <CopyOutlined />}
              disabled={selectedCount === 0}
              onClick={() => {
                void copySelected("hex");
              }}
            >
              Hex
            </Button>
          </Tooltip>
          <Tooltip title={t("fileTabs.hexCopyAscii")} mouseEnterDelay={0.4}>
            <Button
              size="small"
              type="text"
              icon={copiedMode === "ascii" ? <CheckOutlined /> : <CopyOutlined />}
              disabled={selectedCount === 0}
              onClick={() => {
                void copySelected("ascii");
              }}
            >
              ASCII
            </Button>
          </Tooltip>
          {onOpenExternal ? (
            <Tooltip title={t("common.openInAssociatedApp")} mouseEnterDelay={0.4}>
              <Button
                size="small"
                type="text"
                icon={<FolderOpenOutlined />}
                aria-label={t("common.openInAssociatedApp")}
                onClick={onOpenExternal}
              />
            </Tooltip>
          ) : null}
        </div>
      </div>

      {sizeBytes === 0 ? (
        <div className="flex flex-1 items-center justify-center p-6 font-mono text-[12px] text-[var(--cs-text-tertiary)]">
          {t("fileTabs.hexEmptyFile")}
        </div>
      ) : (
        <div
          ref={scrollRef}
          onScroll={(event) => setScrollTop(event.currentTarget.scrollTop)}
          className="app-thin-scrollbar min-h-0 flex-1 overflow-auto px-3 py-2 font-mono text-[12px] tabular-nums"
        >
          <div style={{ height: topSpacer }} aria-hidden="true" />
          {Array.from({ length: Math.max(0, endRow - startRow) }, (_, idx) => {
            const rowIndex = startRow + idx;
            const rowOffset = rowIndex * BYTES_PER_ROW;
            return (
              <div
                key={rowIndex}
                className="flex items-center gap-4 whitespace-nowrap leading-6"
                style={{ height: ROW_HEIGHT }}
              >
                <span className="select-none text-[var(--cs-text-tertiary)]">
                  {formatHexOffset(rowOffset, sizeBytes)}
                </span>
                <div className="flex items-center gap-1">
                  {Array.from({ length: BYTES_PER_ROW }, (_, col) => {
                    const offset = rowOffset + col;
                    const gapClass = col === 8 ? "ml-2" : "";
                    if (offset >= sizeBytes) {
                      return (
                        <span key={col} className={`inline-block w-[2ch] ${gapClass}`}>
                          {"  "}
                        </span>
                      );
                    }
                    const byte = getByteAt(offset);
                    const selected = offset >= selectionStart && offset <= selectionEnd;
                    const focused = offset === headByte;
                    return (
                      <button
                        key={col}
                        type="button"
                        data-selected={selected ? "true" : "false"}
                        data-focused={focused ? "true" : "false"}
                        className={`app-hex-byte ${gapClass} ${
                          byte === 0 ? "text-[var(--cs-text-tertiary)]" : "text-[var(--cs-text-primary)]"
                        }`}
                        onClick={(event) => {
                          setHeadByte(offset);
                          if (!event.shiftKey) setAnchorByte(offset);
                        }}
                      >
                        {byte === null ? "--" : byte.toString(16).toUpperCase().padStart(2, "0")}
                      </button>
                    );
                  })}
                </div>
                <div className="flex items-center border-l border-[var(--cs-border-sidebar)] pl-3">
                  {Array.from({ length: BYTES_PER_ROW }, (_, col) => {
                    const offset = rowOffset + col;
                    if (offset >= sizeBytes) return null;
                    const byte = getByteAt(offset);
                    const selected = offset >= selectionStart && offset <= selectionEnd;
                    const focused = offset === headByte;
                    const printable = byte !== null && byte >= 0x20 && byte <= 0x7e;
                    return (
                      <button
                        key={col}
                        type="button"
                        data-selected={selected ? "true" : "false"}
                        data-focused={focused ? "true" : "false"}
                        className={`app-hex-ascii ${
                          printable ? "text-[var(--cs-text-secondary)]" : "text-[var(--cs-text-quaternary)]"
                        }`}
                        onClick={(event) => {
                          setHeadByte(offset);
                          if (!event.shiftKey) setAnchorByte(offset);
                        }}
                      >
                        {byte === null ? " " : toAsciiChar(byte)}
                      </button>
                    );
                  })}
                </div>
              </div>
            );
          })}
          <div style={{ height: bottomSpacer }} aria-hidden="true" />
        </div>
      )}
    </div>
  );
}
