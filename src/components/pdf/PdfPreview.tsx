import { FilePdfOutlined, FolderOpenOutlined, MenuFoldOutlined, MenuUnfoldOutlined, MinusOutlined, PlusOutlined } from "@ant-design/icons";
import { Alert, Button, Empty, Spin, Tooltip } from "antd";
import { PdfToolbarControls } from "@/components/pdf/PdfToolbarControls";
import { usePdfViewerToolbarStore, type PdfZoomMode } from "@/store/slices/pdfViewerToolbar";
import {
  useCallback,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type RefObject,
} from "react";
import { useTranslation } from "react-i18next";
import {
  GlobalWorkerOptions,
  getDocument,
  type PDFDocumentProxy,
  type PDFPageProxy,
  type RenderTask,
} from "pdfjs-dist";
import pdfWorkerUrl from "pdfjs-dist/build/pdf.worker.min.mjs?url";

GlobalWorkerOptions.workerSrc = pdfWorkerUrl;

const MIN_SCALE = 0.25;
const MAX_SCALE = 4;
const SCALE_STEP = 0.25;
const PAGE_PADDING = 24;
const THUMB_WIDTH = 96;
const THUMB_RAIL_MIN_AREA = 560;
const DEFAULT_PAGE_SIZE = { width: 612, height: 792 };

type ZoomMode = PdfZoomMode;

interface PageSize {
  width: number;
  height: number;
}

interface ZoomAnchor {
  pageNumber: number;
  xRatio: number;
  yRatio: number;
  clientX: number;
  clientY: number;
}

interface PdfPreviewProps {
  tabId?: string;
  data: Uint8Array | null;
  loadError?: string | null;
  onOpenExternal: () => void | Promise<void>;
}

interface PdfPageCanvasProps {
  pdfDocument: PDFDocumentProxy;
  pageNumber: number;
  scale: number;
  fallbackSize: PageSize;
  scrollContainerRef: RefObject<HTMLDivElement | null>;
  onRenderError: (error: string) => void;
}

function describePdfError(error: unknown, fallback: string): string {
  if (error instanceof Error && error.message.trim()) {
    return error.message;
  }
  return fallback;
}

function clampScale(scale: number): number {
  return Math.min(MAX_SCALE, Math.max(MIN_SCALE, Math.round(scale * 100) / 100));
}

function PdfPageCanvas({
  pdfDocument,
  pageNumber,
  scale,
  fallbackSize,
  scrollContainerRef,
  onRenderError,
}: PdfPageCanvasProps) {
  const { t } = useTranslation();
  const wrapperRef = useRef<HTMLDivElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const pageRef = useRef<PDFPageProxy | null>(null);
  const [pageSize, setPageSize] = useState(fallbackSize);
  const [shouldRender, setShouldRender] = useState(false);
  const [rendering, setRendering] = useState(false);

  useEffect(() => {
    const wrapper = wrapperRef.current;
    const root = scrollContainerRef.current;
    if (!wrapper || !root) {
      return;
    }

    if (typeof IntersectionObserver === "undefined") {
      setShouldRender(true);
      return;
    }

    const observer = new IntersectionObserver(
      ([entry]) => setShouldRender(entry.isIntersecting),
      {
        root,
        rootMargin: "150% 0px",
      },
    );
    observer.observe(wrapper);
    return () => observer.disconnect();
  }, [scrollContainerRef]);

  useEffect(() => {
    if (!shouldRender || !canvasRef.current) {
      return;
    }

    let disposed = false;
    let renderTask: RenderTask | null = null;
    setRendering(true);

    void (async () => {
      const page = pageRef.current ?? (await pdfDocument.getPage(pageNumber));
      pageRef.current = page;
      if (disposed || !canvasRef.current) {
        return;
      }

      const naturalViewport = page.getViewport({ scale: 1 });
      if (
        naturalViewport.width !== pageSize.width ||
        naturalViewport.height !== pageSize.height
      ) {
        setPageSize({
          width: naturalViewport.width,
          height: naturalViewport.height,
        });
      }

      const canvas = canvasRef.current;
      const context = canvas.getContext("2d");
      if (!context) {
        throw new Error(t("fileTabs.pdfCanvasUnavailable"));
      }

      const viewport = page.getViewport({ scale });
      const outputScale = window.devicePixelRatio || 1;
      canvas.width = Math.max(1, Math.floor(viewport.width * outputScale));
      canvas.height = Math.max(1, Math.floor(viewport.height * outputScale));
      renderTask = page.render({
        canvasContext: context,
        viewport,
        transform:
          outputScale === 1
            ? undefined
            : [outputScale, 0, 0, outputScale, 0, 0],
      });
      await renderTask.promise;
    })()
      .catch((reason) => {
        if (!disposed && reason?.name !== "RenderingCancelledException") {
          onRenderError(describePdfError(reason, t("fileTabs.pdfRenderFailed")));
        }
      })
      .finally(() => {
        if (!disposed) {
          setRendering(false);
        }
      });

    return () => {
      disposed = true;
      renderTask?.cancel();
    };
  }, [
    onRenderError,
    pageNumber,
    pageSize.height,
    pageSize.width,
    pdfDocument,
    scale,
    shouldRender,
    t,
  ]);

  return (
    <div
      ref={wrapperRef}
      data-pdf-page={pageNumber}
      className="relative shrink-0 overflow-hidden border border-[var(--cs-border-card)] bg-white"
      style={{
        width: Math.max(1, pageSize.width * scale),
        height: Math.max(1, pageSize.height * scale),
      }}
      aria-label={t("fileTabs.pdfPageAria", { page: pageNumber })}
    >
      {shouldRender ? (
        <>
          <canvas ref={canvasRef} className="block h-full w-full bg-white" />
          {rendering ? (
            <div className="pointer-events-none absolute inset-0 flex items-center justify-center bg-white/60">
              <Spin size="small" />
            </div>
          ) : null}
        </>
      ) : null}
    </div>
  );
}

function PdfThumbnailItem({
  pdfDocument,
  pageNumber,
  active,
  fallbackSize,
  railRef,
  onSelect,
}: {
  pdfDocument: PDFDocumentProxy;
  pageNumber: number;
  active: boolean;
  fallbackSize: PageSize;
  railRef: RefObject<HTMLDivElement | null>;
  onSelect: (page: number) => void;
}) {
  const { t } = useTranslation();
  const itemRef = useRef<HTMLButtonElement | null>(null);
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const [shouldRender, setShouldRender] = useState(false);

  const aspect = fallbackSize.height / Math.max(1, fallbackSize.width);
  const thumbHeight = Math.max(40, Math.round(THUMB_WIDTH * aspect));

  useEffect(() => {
    const el = itemRef.current;
    const root = railRef.current;
    if (!el || !root) return;
    if (typeof IntersectionObserver === "undefined") {
      setShouldRender(true);
      return;
    }
    const observer = new IntersectionObserver(
      ([entry]) => {
        if (entry.isIntersecting) setShouldRender(true);
      },
      { root, rootMargin: "200px 0px" },
    );
    observer.observe(el);
    return () => observer.disconnect();
  }, [railRef]);

  useEffect(() => {
    if (!shouldRender || !canvasRef.current) return;
    let disposed = false;
    let task: RenderTask | null = null;
    void (async () => {
      const page = await pdfDocument.getPage(pageNumber);
      if (disposed || !canvasRef.current) return;
      const base = page.getViewport({ scale: 1 });
      const thumbScale = THUMB_WIDTH / Math.max(1, base.width);
      const viewport = page.getViewport({ scale: thumbScale });
      const dpr = window.devicePixelRatio || 1;
      const canvas = canvasRef.current;
      const ctx = canvas.getContext("2d");
      if (!ctx) return;
      canvas.width = Math.max(1, Math.floor(viewport.width * dpr));
      canvas.height = Math.max(1, Math.floor(viewport.height * dpr));
      task = page.render({
        canvasContext: ctx,
        viewport,
        transform: dpr === 1 ? undefined : [dpr, 0, 0, dpr, 0, 0],
      });
      await task.promise;
    })().catch(() => {});
    return () => {
      disposed = true;
      task?.cancel();
    };
  }, [pageNumber, pdfDocument, shouldRender]);

  return (
    <button
      ref={itemRef}
      type="button"
      data-pdf-thumb={pageNumber}
      data-active={active ? "true" : "false"}
      aria-current={active ? "page" : undefined}
      aria-label={t("fileTabs.pdfPageAria", { page: pageNumber })}
      onClick={() => onSelect(pageNumber)}
      className="app-pdf-thumb-item flex w-full shrink-0 flex-col items-center gap-1 rounded-[6px] bg-transparent p-1.5 text-center transition-colors"
    >
      <div
        className={`overflow-hidden bg-white ${
          active
            ? "ring-2 ring-[var(--cs-primary)]"
            : "border border-[var(--cs-border-card)]"
        }`}
        style={{ width: THUMB_WIDTH, height: thumbHeight }}
      >
        <canvas ref={canvasRef} className="block h-full w-full" />
      </div>
      <span
        className={`font-mono text-[12px] tabular-nums leading-[20px] ${
          active ? "font-medium text-[var(--cs-text-primary)]" : "text-[var(--cs-text-secondary)]"
        }`}
      >
        {pageNumber}
      </span>
    </button>
  );
}

export default function PdfPreview({
  tabId,
  data,
  loadError = null,
  onOpenExternal,
}: PdfPreviewProps) {
  const { t } = useTranslation();
  const rootRef = useRef<HTMLDivElement | null>(null);
  const thumbRailRef = useRef<HTMLDivElement | null>(null);
  const scrollContainerRef = useRef<HTMLDivElement | null>(null);
  const pendingZoomAnchorRef = useRef<ZoomAnchor | null>(null);
  const lastWheelZoomRef = useRef(0);
  const [pdfDocument, setPdfDocument] = useState<PDFDocumentProxy | null>(null);
  const [fallbackPageSize, setFallbackPageSize] =
    useState<PageSize>(DEFAULT_PAGE_SIZE);
  const [pageNumber, setPageNumber] = useState(1);
  const [scale, setScale] = useState(1);
  const [zoomMode, setZoomMode] = useState<ZoomMode>("page");
  const [containerSize, setContainerSize] = useState({ width: 0, height: 0 });
  const [rootWidth, setRootWidth] = useState(0);
  const [thumbnailsVisible, setThumbnailsVisible] = useState(true);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(loadError);

  useEffect(() => {
    setPdfDocument(null);
    setFallbackPageSize(DEFAULT_PAGE_SIZE);
    setPageNumber(1);
    setScale(1);
    setZoomMode("page");
    setError(loadError);

    if (!data || loadError) {
      setLoading(false);
      return;
    }

    let disposed = false;
    setLoading(true);
    const loadingTask = getDocument({ data: data.slice() });

    void loadingTask.promise
      .then(async (nextDocument) => {
        const firstPage = await nextDocument.getPage(1);
        if (disposed) {
          await nextDocument.destroy();
          return;
        }
        const viewport = firstPage.getViewport({ scale: 1 });
        setFallbackPageSize({
          width: viewport.width,
          height: viewport.height,
        });
        setPdfDocument(nextDocument);
        setError(null);
      })
      .catch((reason) => {
        if (!disposed) {
          setError(describePdfError(reason, t("fileTabs.pdfLoadFailed")));
        }
      })
      .finally(() => {
        if (!disposed) {
          setLoading(false);
        }
      });

    return () => {
      disposed = true;
      void loadingTask.destroy();
    };
  }, [data, loadError, t]);

  useEffect(() => {
    const container = scrollContainerRef.current;
    const rootEl = rootRef.current;
    if (!container) {
      return;
    }

    const updateSize = () => {
      setContainerSize({
        width: container.clientWidth,
        height: container.clientHeight,
      });
      if (rootEl) {
        setRootWidth(rootEl.clientWidth);
      }
    };
    updateSize();

    const observer = new ResizeObserver(updateSize);
    observer.observe(container);
    if (rootEl) observer.observe(rootEl);
    return () => observer.disconnect();
  }, [pdfDocument]);

  useEffect(() => {
    const container = scrollContainerRef.current;
    if (!container || !pdfDocument) {
      return;
    }

    const visiblePages = new Map<number, number>();
    const pageElements = Array.from(
      container.querySelectorAll<HTMLElement>("[data-pdf-page]"),
    );

    if (typeof IntersectionObserver === "undefined") {
      return;
    }

    const observer = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          const page = Number((entry.target as HTMLElement).dataset.pdfPage);
          if (entry.isIntersecting) {
            visiblePages.set(page, entry.intersectionRect.height);
          } else {
            visiblePages.delete(page);
          }
        }

        let mostVisiblePage = 1;
        let largestVisibleHeight = -1;
        for (const [page, visibleHeight] of visiblePages) {
          if (visibleHeight > largestVisibleHeight) {
            mostVisiblePage = page;
            largestVisibleHeight = visibleHeight;
          }
        }
        if (largestVisibleHeight >= 0) {
          setPageNumber(mostVisiblePage);
        }
      },
      {
        root: container,
        threshold: [0, 0.1, 0.25, 0.5, 0.75, 1],
      },
    );

    pageElements.forEach((element) => observer.observe(element));
    return () => observer.disconnect();
  }, [pdfDocument]);

  const findZoomAnchor = useCallback(
    (clientX?: number, clientY?: number): ZoomAnchor | null => {
      const container = scrollContainerRef.current;
      if (!container) {
        return null;
      }

      const containerRect = container.getBoundingClientRect();
      const anchorX = clientX ?? containerRect.left + containerRect.width / 2;
      const anchorY = clientY ?? containerRect.top + containerRect.height / 2;
      const pointedElement = globalThis.document.elementFromPoint(anchorX, anchorY);
      const pointedPage = pointedElement?.closest<HTMLElement>("[data-pdf-page]");
      const pageElement =
        pointedPage ??
        container.querySelector<HTMLElement>(
          `[data-pdf-page="${pageNumber}"]`,
        );
      if (!pageElement) {
        return null;
      }

      const pageRect = pageElement.getBoundingClientRect();
      return {
        pageNumber: Number(pageElement.dataset.pdfPage),
        xRatio: Math.min(1, Math.max(0, (anchorX - pageRect.left) / pageRect.width)),
        yRatio: Math.min(1, Math.max(0, (anchorY - pageRect.top) / pageRect.height)),
        clientX: anchorX,
        clientY: anchorY,
      };
    },
    [pageNumber],
  );

  const changeScale = useCallback(
    (
      nextScale: number,
      nextMode: ZoomMode = "manual",
      clientX?: number,
      clientY?: number,
    ) => {
      const clampedScale = clampScale(nextScale);
      if (clampedScale === scale && nextMode === zoomMode) {
        return;
      }
      pendingZoomAnchorRef.current = findZoomAnchor(clientX, clientY);
      setZoomMode(nextMode);
      setScale(clampedScale);
    },
    [findZoomAnchor, scale, zoomMode],
  );

  useLayoutEffect(() => {
    const anchor = pendingZoomAnchorRef.current;
    const container = scrollContainerRef.current;
    if (!anchor || !container) {
      return;
    }

    pendingZoomAnchorRef.current = null;
    const pageElement = container.querySelector<HTMLElement>(
      `[data-pdf-page="${anchor.pageNumber}"]`,
    );
    if (!pageElement) {
      return;
    }

    const pageRect = pageElement.getBoundingClientRect();
    container.scrollLeft +=
      pageRect.left + pageRect.width * anchor.xRatio - anchor.clientX;
    container.scrollTop +=
      pageRect.top + pageRect.height * anchor.yRatio - anchor.clientY;
  }, [scale]);

  useEffect(() => {
    if (zoomMode === "manual" || !containerSize.width || !containerSize.height) {
      return;
    }

    const widthScale =
      (containerSize.width - PAGE_PADDING * 2) / fallbackPageSize.width;
    const nextScale =
      zoomMode === "width"
        ? widthScale
        : Math.min(
            widthScale,
            (containerSize.height - PAGE_PADDING * 2) /
              fallbackPageSize.height,
          );
    changeScale(nextScale, zoomMode);
  }, [
    changeScale,
    containerSize.height,
    containerSize.width,
    fallbackPageSize.height,
    fallbackPageSize.width,
    zoomMode,
  ]);

  useEffect(() => {
    const container = scrollContainerRef.current;
    if (!container) {
      return;
    }

    const handleWheel = (event: WheelEvent) => {
      if (!event.ctrlKey && !event.metaKey) {
        return;
      }

      event.preventDefault();
      const now = performance.now();
      if (now - lastWheelZoomRef.current < 50 || event.deltaY === 0) {
        return;
      }
      lastWheelZoomRef.current = now;
      changeScale(
        scale + (event.deltaY < 0 ? SCALE_STEP : -SCALE_STEP),
        "manual",
        event.clientX,
        event.clientY,
      );
    };

    container.addEventListener("wheel", handleWheel, { passive: false });
    return () => container.removeEventListener("wheel", handleWheel);
  }, [changeScale, scale]);

  const openExternal = useCallback(() => {
    void Promise.resolve(onOpenExternal());
  }, [onOpenExternal]);

  const goToPage = useCallback((nextPage: number, behavior: ScrollBehavior = "smooth") => {
    if (!pdfDocument) {
      return;
    }
    const targetPage = Math.min(pdfDocument.numPages, Math.max(1, nextPage));
    const container = scrollContainerRef.current;
    const pageElement = container?.querySelector<HTMLElement>(
      `[data-pdf-page="${targetPage}"]`,
    );
    if (container && pageElement) {
      container.scrollTo({
        top: Math.max(0, pageElement.offsetTop - PAGE_PADDING),
        behavior,
      });
    }
    setPageNumber(targetPage);
  }, [pdfDocument]);

  useEffect(() => {
    if (!tabId) return;
    if (!pdfDocument || loading) {
      usePdfViewerToolbarStore.getState().removeViewerToolbar(tabId);
      return;
    }
    usePdfViewerToolbarStore.getState().setViewerToolbar(tabId, {
      pageNumber,
      pageCount: pdfDocument.numPages,
      zoomPercent: Math.round(scale * 100),
      zoomMode,
      canZoomOut: scale > MIN_SCALE,
      canZoomIn: scale < MAX_SCALE,
      onPrevPage: () => goToPage(pageNumber - 1),
      onNextPage: () => goToPage(pageNumber + 1),
      onJumpToPage: (page) => goToPage(page),
      onZoomOut: () => changeScale(scale - SCALE_STEP),
      onZoomIn: () => changeScale(scale + SCALE_STEP),
      onFitWidth: () => setZoomMode("width"),
      onFitPage: () => setZoomMode("page"),
      onOpenExternal: openExternal,
    });
  }, [tabId, pdfDocument, loading, pageNumber, scale, zoomMode, goToPage, changeScale, openExternal]);

  useEffect(() => {
    if (!tabId) return;
    return () => {
      usePdfViewerToolbarStore.getState().removeViewerToolbar(tabId);
    };
  }, [tabId]);

  if (loading) {
    return (
      <div className="flex h-full items-center justify-center">
        <Spin description={t("fileTabs.pdfLoading")} />
      </div>
    );
  }

  if (!pdfDocument) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <Empty
          image={
            <FilePdfOutlined
              style={{ fontSize: 52, color: "var(--cs-text-tertiary)" }}
            />
          }
          description={
            <div className="flex flex-col items-center gap-3">
              <span>{error ?? t("fileTabs.pdfLoadFailed")}</span>
              <Button icon={<FolderOpenOutlined />} onClick={openExternal}>
                {t("common.openInAssociatedApp")}
              </Button>
            </div>
          }
        />
      </div>
    );
  }

  const pageCount = pdfDocument.numPages;
  const zoomPercent = Math.round(scale * 100);
  const stripFits = pageCount > 1 && rootWidth >= THUMB_RAIL_MIN_AREA;
  const showThumbnails = stripFits && thumbnailsVisible;

  return (
    <div
      ref={rootRef}
      tabIndex={0}
      onKeyDown={(event) => {
        if (event.ctrlKey || event.metaKey) {
          if (event.key === "=" || event.key === "+") {
            event.preventDefault();
            changeScale(scale + SCALE_STEP);
          } else if (event.key === "-") {
            event.preventDefault();
            changeScale(scale - SCALE_STEP);
          } else if (event.key === "0") {
            event.preventDefault();
            setZoomMode("page");
          }
          return;
        }
        if (event.key === "PageDown" || event.key === "ArrowRight") {
          event.preventDefault();
          goToPage(pageNumber + 1);
        } else if (event.key === "PageUp" || event.key === "ArrowLeft") {
          event.preventDefault();
          goToPage(pageNumber - 1);
        }
      }}
      className="group relative flex h-full min-h-0 flex-col bg-[var(--cs-bg-card-solid)] outline-none"
    >
      {!tabId ? (
        <div className="flex min-h-10 shrink-0 items-center justify-end border-b border-[var(--cs-border-sidebar)] px-3 py-1.5">
          <PdfToolbarControls
            pageNumber={pageNumber}
            pageCount={pageCount}
            zoomPercent={zoomPercent}
            zoomMode={zoomMode}
            canZoomOut={scale > MIN_SCALE}
            canZoomIn={scale < MAX_SCALE}
            onPrevPage={() => goToPage(pageNumber - 1)}
            onNextPage={() => goToPage(pageNumber + 1)}
            onJumpToPage={(page) => goToPage(page)}
            onZoomOut={() => changeScale(scale - SCALE_STEP)}
            onZoomIn={() => changeScale(scale + SCALE_STEP)}
            onFitWidth={() => setZoomMode("width")}
            onFitPage={() => setZoomMode("page")}
            onOpenExternal={openExternal}
          />
        </div>
      ) : null}
      {error ? (
        <Alert
          className="m-3 shrink-0"
          type="error"
          showIcon
          closable
          title={error}
          action={
            <Button size="small" onClick={openExternal}>
              {t("common.openInAssociatedApp")}
            </Button>
          }
          onClose={() => setError(null)}
        />
      ) : null}
      <div className="relative flex min-h-0 flex-1">
        {showThumbnails ? (
          <aside
            ref={thumbRailRef}
            data-pdf-thumbnail-rail
            className="app-thin-scrollbar flex w-[136px] shrink-0 flex-col gap-2 overflow-y-auto border-r border-[var(--cs-border-sidebar)] bg-[var(--cs-bg-header)] px-2 py-3"
          >
            {Array.from({ length: pageCount }, (_, index) => {
              const currentPage = index + 1;
              return (
                <PdfThumbnailItem
                  key={currentPage}
                  pdfDocument={pdfDocument}
                  pageNumber={currentPage}
                  active={currentPage === pageNumber}
                  fallbackSize={fallbackPageSize}
                  railRef={thumbRailRef}
                  onSelect={(targetPage) => goToPage(targetPage)}
                />
              );
            })}
          </aside>
        ) : null}
        <div
          ref={scrollContainerRef}
          onDoubleClick={() => {
            if (zoomMode === "page") changeScale(1, "manual");
            else setZoomMode("page");
          }}
          className="app-thin-scrollbar min-h-0 flex-1 overflow-auto bg-[var(--cs-bg-card-solid)]"
          style={{ overflowAnchor: "none" }}
        >
          <div className="flex w-max min-w-full flex-col items-center gap-4 p-6">
            {Array.from({ length: pageCount }, (_, index) => {
              const currentPage = index + 1;
              return (
                <PdfPageCanvas
                  key={currentPage}
                  pdfDocument={pdfDocument}
                  pageNumber={currentPage}
                  scale={scale}
                  fallbackSize={fallbackPageSize}
                  scrollContainerRef={scrollContainerRef}
                  onRenderError={setError}
                />
              );
            })}
          </div>
        </div>
      </div>
      <div
        data-pdf-floating-pill
        className="app-preview-floating-pill pointer-events-auto absolute bottom-4 right-4 z-10 flex items-center gap-0.5 rounded-[8px] border border-[var(--cs-border-card)] bg-[var(--cs-bg-elevated)] px-1.5 py-1 opacity-80 transition-opacity duration-150 group-hover:opacity-100 group-focus-within:opacity-100"
      >
        {stripFits ? (
          <>
            <Tooltip title={t("fileTabs.pdfToggleThumbnails")} mouseEnterDelay={0.4}>
              <button
                type="button"
                className="app-preview-pill-btn"
                data-active={showThumbnails ? "true" : "false"}
                aria-label={t("fileTabs.pdfToggleThumbnails")}
                aria-pressed={showThumbnails}
                onClick={() => setThumbnailsVisible((visible) => !visible)}
              >
                {showThumbnails ? <MenuFoldOutlined /> : <MenuUnfoldOutlined />}
              </button>
            </Tooltip>
            <span className="mx-0.5 h-3.5 w-px bg-[var(--cs-border-sidebar)]" aria-hidden="true" />
          </>
        ) : null}
        <Tooltip title={t("fileTabs.pdfZoomOut")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn"
            aria-label={t("fileTabs.pdfZoomOut")}
            disabled={scale <= MIN_SCALE}
            onClick={() => changeScale(scale - SCALE_STEP)}
          >
            <MinusOutlined />
          </button>
        </Tooltip>
        <Tooltip title={t("fileTabs.zoomReset")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn app-preview-pill-percent font-mono tabular-nums"
            aria-label={t("fileTabs.zoomReset")}
            onClick={() => setZoomMode("page")}
          >
            {zoomPercent}%
          </button>
        </Tooltip>
        <Tooltip title={t("fileTabs.pdfZoomIn")} mouseEnterDelay={0.4}>
          <button
            type="button"
            className="app-preview-pill-btn"
            aria-label={t("fileTabs.pdfZoomIn")}
            disabled={scale >= MAX_SCALE}
            onClick={() => changeScale(scale + SCALE_STEP)}
          >
            <PlusOutlined />
          </button>
        </Tooltip>
        {pageCount > 1 ? (
          <>
            <span className="mx-0.5 h-3.5 w-px bg-[var(--cs-border-sidebar)]" aria-hidden="true" />
            <span className="px-1.5 font-mono text-[12px] tabular-nums text-[var(--cs-text-secondary)]">
              {pageNumber} / {pageCount}
            </span>
          </>
        ) : null}
      </div>
    </div>
  );
}
