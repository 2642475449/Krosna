import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useMemo,
  useRef,
  useState,
  type PointerEvent as ReactPointerEvent,
} from "react";
import { Alert, Button, Empty, Tooltip } from "antd";
import {
  ExpandOutlined,
  FolderOpenOutlined,
  MinusOutlined,
  PictureOutlined,
  PlusOutlined,
} from "@ant-design/icons";
import { useTranslation } from "react-i18next";

const MIN_ZOOM = 0.1;
const MAX_ZOOM = 16;
const PIXEL_ZOOM_THRESHOLD = 4;
const ZOOM_STEP_FACTOR = 1.25;
const VIEWPORT_PADDING = 32;

export interface PicturePreviewProps {
  src?: string | null;
  svgText?: string | null;
  alt: string;
  formatLabel?: string;
  transparent?: boolean;
  loadError?: string | null;
  onOpenExternal?: () => void;
}

interface ZoomAnchor {
  xRatio: number;
  yRatio: number;
  clientX: number;
  clientY: number;
}

function clampZoom(value: number): number {
  return Math.min(MAX_ZOOM, Math.max(MIN_ZOOM, Math.round(value * 1000) / 1000));
}

function sanitizeSvgMarkup(raw: string): { valid: boolean; markup: string; errorKey?: string; errorDetail?: string } {
  const trimmed = raw.trim();
  if (!trimmed) {
    return { valid: false, markup: "", errorKey: "fileTabs.svgEmpty" };
  }
  if (typeof DOMParser !== "undefined") {
    try {
      const doc = new DOMParser().parseFromString(trimmed, "image/svg+xml");
      const parserError = doc.querySelector("parsererror");
      if (parserError) {
        return {
          valid: false,
          markup: "",
          errorKey: "fileTabs.svgParseFailed",
          errorDetail: parserError.textContent?.split("\n")[0]?.trim(),
        };
      }
      const root = doc.documentElement;
      if (!root || root.tagName.toLowerCase() !== "svg") {
        return { valid: false, markup: "", errorKey: "fileTabs.svgMissingRoot" };
      }
      doc.querySelectorAll("script, foreignObject").forEach((node) => node.remove());
      for (const el of Array.from(doc.querySelectorAll("*"))) {
        for (const attr of Array.from(el.attributes)) {
          const name = attr.name.toLowerCase();
          if (name.startsWith("on")) {
            el.removeAttribute(attr.name);
          } else if (
            (name === "href" || name === "xlink:href") &&
            /^\s*(?:javascript|vbscript|data:text\/html):/i.test(attr.value)
          ) {
            el.removeAttribute(attr.name);
          }
        }
      }
      return { valid: true, markup: new XMLSerializer().serializeToString(root) };
    } catch (error) {
      return {
        valid: false,
        markup: "",
        errorKey: "fileTabs.svgParseFailed",
        errorDetail: error instanceof Error ? error.message : String(error),
      };
    }
  }
  return { valid: true, markup: trimmed };
}

export default function PicturePreview({
  src = null,
  svgText = null,
  alt,
  formatLabel,
  transparent = true,
  loadError = null,
  onOpenExternal,
}: PicturePreviewProps) {
  const { t } = useTranslation();
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const imageRef = useRef<HTMLImageElement | null>(null);
  const pendingAnchorRef = useRef<ZoomAnchor | null>(null);
  const panRef = useRef<{
    pointerId: number;
    startX: number;
    startY: number;
    scrollLeft: number;
    scrollTop: number;
  } | null>(null);

  const [naturalSize, setNaturalSize] = useState<{ width: number; height: number } | null>(null);
  const [viewportSize, setViewportSize] = useState<{ width: number; height: number }>({
    width: 0,
    height: 0,
  });
  const [fitMode, setFitMode] = useState(true);
  const [zoom, setZoom] = useState(1);
  const [panning, setPanning] = useState(false);
  const [imageFailed, setImageFailed] = useState(false);
  const [svgBlobUrl, setSvgBlobUrl] = useState<string | null>(null);
  const [svgParseError, setSvgParseError] = useState<string | null>(null);

  useEffect(() => {
    if (svgText === null) {
      setSvgParseError(null);
      setSvgBlobUrl((prev) => {
        if (prev?.startsWith("blob:")) URL.revokeObjectURL(prev);
        return null;
      });
      return;
    }
    const parsed = sanitizeSvgMarkup(svgText);
    if (!parsed.valid) {
      // Winc 策略：编辑到一半语法有误时，保留上一张有效的图形并在底部提示原因。
      setSvgParseError(parsed.errorDetail || t(parsed.errorKey ?? "fileTabs.svgParseFailed"));
      return;
    }
    setSvgParseError(null);
    setImageFailed(false);
    const nextUrl =
      typeof URL !== "undefined" && typeof URL.createObjectURL === "function"
        ? URL.createObjectURL(new Blob([parsed.markup], { type: "image/svg+xml" }))
        : `data:image/svg+xml;charset=utf-8,${encodeURIComponent(parsed.markup)}`;
    setSvgBlobUrl((prev) => {
      if (prev?.startsWith("blob:")) URL.revokeObjectURL(prev);
      return nextUrl;
    });
  }, [svgText, t]);

  useEffect(() => {
    return () => {
      if (svgBlobUrl?.startsWith("blob:")) {
        URL.revokeObjectURL(svgBlobUrl);
      }
    };
  }, [svgBlobUrl]);

  const effectiveSrc = svgText !== null ? (svgBlobUrl ?? src) : src;

  useEffect(() => {
    setImageFailed(false);
    setNaturalSize(null);
    setFitMode(true);
  }, [src]);

  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) return;
    const measure = () => {
      setViewportSize({
        width: viewport.clientWidth,
        height: viewport.clientHeight,
      });
    };
    measure();
    if (typeof ResizeObserver === "undefined") return;
    const observer = new ResizeObserver(measure);
    observer.observe(viewport);
    return () => observer.disconnect();
  }, [effectiveSrc]);

  const fitScale = useMemo(() => {
    if (!naturalSize || !viewportSize.width || !viewportSize.height) return 1;
    const availW = Math.max(32, viewportSize.width - VIEWPORT_PADDING * 2);
    const availH = Math.max(32, viewportSize.height - VIEWPORT_PADDING * 2);
    const ratio = Math.min(availW / naturalSize.width, availH / naturalSize.height);
    // 栅格图默认不超过 100%，矢量 SVG 可按视口适度放大预览。
    const isVector = formatLabel?.toUpperCase() === "SVG" || svgText !== null;
    return clampZoom(isVector ? Math.min(ratio, 4) : Math.min(ratio, 1));
  }, [formatLabel, naturalSize, svgText, viewportSize.height, viewportSize.width]);

  const activeZoom = fitMode ? fitScale : zoom;
  const displayWidth = naturalSize ? Math.max(1, Math.round(naturalSize.width * activeZoom)) : undefined;
  const displayHeight = naturalSize ? Math.max(1, Math.round(naturalSize.height * activeZoom)) : undefined;

  const applyManualZoom = useCallback(
    (nextScale: number, clientX?: number, clientY?: number) => {
      const clamped = clampZoom(nextScale);
      const viewport = viewportRef.current;
      const image = imageRef.current;
      if (viewport && image) {
        const rect = image.getBoundingClientRect();
        const vRect = viewport.getBoundingClientRect();
        const anchorX = clientX ?? vRect.left + vRect.width / 2;
        const anchorY = clientY ?? vRect.top + vRect.height / 2;
        if (rect.width > 0 && rect.height > 0) {
          pendingAnchorRef.current = {
            xRatio: Math.min(1, Math.max(0, (anchorX - rect.left) / rect.width)),
            yRatio: Math.min(1, Math.max(0, (anchorY - rect.top) / rect.height)),
            clientX: anchorX,
            clientY: anchorY,
          };
        }
      }
      setFitMode(false);
      setZoom(clamped);
    },
    [],
  );

  useLayoutEffect(() => {
    const anchor = pendingAnchorRef.current;
    const viewport = viewportRef.current;
    const image = imageRef.current;
    if (!anchor || !viewport || !image) return;
    pendingAnchorRef.current = null;
    const rect = image.getBoundingClientRect();
    viewport.scrollLeft += rect.left + rect.width * anchor.xRatio - anchor.clientX;
    viewport.scrollTop += rect.top + rect.height * anchor.yRatio - anchor.clientY;
  }, [activeZoom]);

  useEffect(() => {
    const viewport = viewportRef.current;
    if (!viewport) return;
    const onWheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) return;
      event.preventDefault();
      if (event.deltaY === 0) return;
      const factor = event.deltaY < 0 ? ZOOM_STEP_FACTOR : 1 / ZOOM_STEP_FACTOR;
      applyManualZoom(activeZoom * factor, event.clientX, event.clientY);
    };
    viewport.addEventListener("wheel", onWheel, { passive: false });
    return () => viewport.removeEventListener("wheel", onWheel);
  }, [activeZoom, applyManualZoom]);

  const canPan = Boolean(
    displayWidth &&
      displayHeight &&
      (displayWidth > viewportSize.width || displayHeight > viewportSize.height),
  );

  const handlePointerDown = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (event.button !== 0 || !canPan) return;
    const viewport = viewportRef.current;
    if (!viewport) return;
    event.currentTarget.setPointerCapture(event.pointerId);
    panRef.current = {
      pointerId: event.pointerId,
      startX: event.clientX,
      startY: event.clientY,
      scrollLeft: viewport.scrollLeft,
      scrollTop: viewport.scrollTop,
    };
    setPanning(true);
  };

  const handlePointerMove = (event: ReactPointerEvent<HTMLDivElement>) => {
    const drag = panRef.current;
    const viewport = viewportRef.current;
    if (!drag || !viewport || drag.pointerId !== event.pointerId) return;
    viewport.scrollLeft = drag.scrollLeft - (event.clientX - drag.startX);
    viewport.scrollTop = drag.scrollTop - (event.clientY - drag.startY);
  };

  const handlePointerEnd = (event: ReactPointerEvent<HTMLDivElement>) => {
    if (panRef.current?.pointerId === event.pointerId) {
      panRef.current = null;
      setPanning(false);
    }
  };

  if (!effectiveSrc || imageFailed || loadError) {
    return (
      <div className="flex h-full min-h-0 flex-col items-center justify-center bg-[var(--cs-bg-card-solid)] p-6">
        <Empty
          image={<PictureOutlined className="text-5xl text-[var(--cs-text-tertiary)]" />}
          description={svgParseError ?? loadError ?? t("fileTabs.openFailed")}
        >
          {onOpenExternal ? (
            <Button icon={<FolderOpenOutlined />} onClick={onOpenExternal}>
              {t("common.openInAssociatedApp")}
            </Button>
          ) : null}
        </Empty>
      </div>
    );
  }

  const zoomPercent = Math.round(activeZoom * 100);
  const pixelated = activeZoom >= PIXEL_ZOOM_THRESHOLD;

  return (
    <div
      className="app-picture-preview group relative flex h-full min-h-0 flex-col bg-[var(--cs-bg-card-solid)] outline-none"
      tabIndex={0}
      onKeyDown={(event) => {
        if (!event.ctrlKey && !event.metaKey) return;
        if (event.key === "=" || event.key === "+") {
          event.preventDefault();
          applyManualZoom(activeZoom * ZOOM_STEP_FACTOR);
        } else if (event.key === "-") {
          event.preventDefault();
          applyManualZoom(activeZoom / ZOOM_STEP_FACTOR);
        } else if (event.key === "0") {
          event.preventDefault();
          setFitMode(true);
        }
      }}
    >
      <div
        ref={viewportRef}
        className={`app-thin-scrollbar flex min-h-0 flex-1 overflow-auto p-6 ${
          canPan ? (panning ? "cursor-grabbing select-none" : "cursor-grab") : "cursor-default"
        }`}
        onPointerDown={handlePointerDown}
        onPointerMove={handlePointerMove}
        onPointerUp={handlePointerEnd}
        onPointerCancel={handlePointerEnd}
        onDoubleClick={() => {
          if (fitMode) {
            applyManualZoom(1);
          } else {
            setFitMode(true);
          }
        }}
      >
        <div className="m-auto flex shrink-0 items-center justify-center">
          <div
            className={`relative overflow-hidden border border-[var(--cs-border-card)] ${
              transparent ? "app-picture-checkerboard" : "bg-[var(--cs-bg-card-solid)]"
            }`}
            style={{
              width: displayWidth,
              height: displayHeight,
            }}
          >
            <img
              ref={imageRef}
              src={effectiveSrc}
              alt={alt}
              draggable={false}
              className={
                displayWidth
                  ? "block h-full w-full select-none object-contain"
                  : "block max-h-[75vh] max-w-full min-h-[48px] min-w-[48px] select-none object-contain"
              }
              style={{ imageRendering: pixelated ? "pixelated" : "auto" }}
              onLoad={(event) => {
                const img = event.currentTarget;
                if (img.naturalWidth > 0 && img.naturalHeight > 0) {
                  setNaturalSize({ width: img.naturalWidth, height: img.naturalHeight });
                }
              }}
              onError={() => setImageFailed(true)}
            />
          </div>
        </div>
      </div>

      {svgParseError ? (
        <div className="shrink-0 px-4 pb-2">
          <Alert type="warning" showIcon title={svgParseError} />
        </div>
      ) : null}

      <div
        data-picture-zoom-pill
        className="app-preview-floating-pill pointer-events-auto absolute bottom-4 right-4 z-10 flex items-center gap-0.5 rounded-[8px] border border-[var(--cs-border-card)] bg-[var(--cs-bg-elevated)] px-1.5 py-1 opacity-80 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100"
      >
        {naturalSize ? (
          <>
            <span className="px-1.5 font-mono text-[12px] tabular-nums text-[var(--cs-text-secondary)]">
              {naturalSize.width}×{naturalSize.height}
              {formatLabel ? ` · ${formatLabel}` : ""}
            </span>
            <span className="mx-0.5 h-3.5 w-px bg-[var(--cs-border-sidebar)]" aria-hidden="true" />
          </>
        ) : null}
        <Tooltip title={t("fileTabs.pdfZoomOut")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn"
            aria-label={t("fileTabs.pdfZoomOut")}
            disabled={activeZoom <= MIN_ZOOM}
            onClick={() => applyManualZoom(activeZoom / ZOOM_STEP_FACTOR)}
          >
            <MinusOutlined />
          </button>
        </Tooltip>
        <Tooltip title={t("fileTabs.zoomReset")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn app-preview-pill-percent font-mono tabular-nums"
            aria-label={t("fileTabs.zoomReset")}
            onClick={() => setFitMode(true)}
          >
            {zoomPercent}%
          </button>
        </Tooltip>
        <Tooltip title={t("fileTabs.pdfZoomIn")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn"
            aria-label={t("fileTabs.pdfZoomIn")}
            disabled={activeZoom >= MAX_ZOOM}
            onClick={() => applyManualZoom(activeZoom * ZOOM_STEP_FACTOR)}
          >
            <PlusOutlined />
          </button>
        </Tooltip>
        <Tooltip title={t("fileTabs.zoomFit")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn"
            data-active={fitMode ? "true" : "false"}
            aria-label={t("fileTabs.zoomFit")}
            aria-pressed={fitMode}
            onClick={() => setFitMode(true)}
          >
            <ExpandOutlined />
          </button>
        </Tooltip>
      </div>
    </div>
  );
}
