import { Tooltip } from "antd";
import { useTranslation } from "react-i18next";
import {
  normalizePreviewMode,
  type FilePreviewMode,
  type LegacyCompatiblePreviewMode,
} from "@/lib/filePreviewMode";

export type MarkdownViewMode = LegacyCompatiblePreviewMode;

interface MarkdownModeButtonsProps {
  mode: MarkdownViewMode;
  onChange: (mode: FilePreviewMode) => void;
}

/** Winc 风格三态切换（源码 / 分栏 / 预览），供主标签栏与辅助栏复用。 */
export function MarkdownModeButtons({ mode, onChange }: MarkdownModeButtonsProps) {
  const { t } = useTranslation();
  const normalized = normalizePreviewMode(mode);

  return (
    <div
      className="flex items-center gap-0.5"
      role="group"
      aria-label={t("fileTabs.previewModeGroup")}
    >
      <Tooltip title={t("fileTabs.previewModeSource")} mouseEnterDelay={0.4}>
        <button
          type="button"
          className="app-tabbar-mode-button"
          data-active={normalized === "source" ? "true" : "false"}
          aria-pressed={normalized === "source"}
          aria-label={t("fileTabs.previewModeSource")}
          onClick={() => onChange("source")}
        >
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.35" strokeLinecap="round" strokeLinejoin="round" focusable="false">
            <path d="M5.4 4.6L2.4 8l3 3.4M10.6 4.6L13.6 8l-3 3.4M8.8 3.6L7.2 12.4" />
          </svg>
        </button>
      </Tooltip>
      <Tooltip title={t("fileTabs.previewModeSplit")} mouseEnterDelay={0.4}>
        <button
          type="button"
          className="app-tabbar-mode-button"
          data-active={normalized === "split" ? "true" : "false"}
          aria-pressed={normalized === "split"}
          aria-label={t("fileTabs.previewModeSplit")}
          onClick={() => onChange("split")}
        >
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" focusable="false">
            <rect x="2" y="2.75" width="12" height="10.5" rx="1.8" />
            <path d="M8 3.25v9.5" />
          </svg>
        </button>
      </Tooltip>
      <Tooltip title={t("fileTabs.previewModePreview")} mouseEnterDelay={0.4}>
        <button
          type="button"
          className="app-tabbar-mode-button"
          data-active={normalized === "preview" ? "true" : "false"}
          aria-pressed={normalized === "preview"}
          aria-label={t("fileTabs.previewModePreview")}
          onClick={() => onChange("preview")}
        >
          <svg viewBox="0 0 16 16" fill="none" stroke="currentColor" strokeWidth="1.3" strokeLinecap="round" strokeLinejoin="round" focusable="false">
            <path d="M1.8 8s2.3-4.2 6.2-4.2S14.2 8 14.2 8s-2.3 4.2-6.2 4.2S1.8 8 1.8 8z" />
            <circle cx="8" cy="8" r="1.9" />
          </svg>
        </button>
      </Tooltip>
    </div>
  );
}
