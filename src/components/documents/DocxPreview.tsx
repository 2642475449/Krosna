import { useEffect, useMemo, useState } from "react";
import { Button, Empty, Spin } from "antd";
import { FileWordOutlined, FolderOpenOutlined, ReloadOutlined } from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { useDelayedLoading } from "@/hooks/useDelayedLoading";
import { parseProjectDocx } from "@/lib/api";
import MarkdownPreview from "@/components/markdown/MarkdownPreview";
import type { DocxPreviewPayload } from "@/types";

export interface DocxPreviewProps {
  projectPath: string;
  path: string;
  modifiedAtMs?: number | null;
  sizeBytes?: number | null;
  onOpenExternal?: () => void;
}

export default function DocxPreview({
  projectPath,
  path,
  modifiedAtMs,
  sizeBytes,
  onOpenExternal,
}: DocxPreviewProps) {
  const { t } = useTranslation();
  const [payload, setPayload] = useState<DocxPreviewPayload | null>(null);
  const [loading, setLoading] = useState(true);
  const showSpinner = useDelayedLoading(loading);
  const [error, setError] = useState<string | null>(null);
  const [reloadVersion, setReloadVersion] = useState(0);

  useEffect(() => {
    let cancelled = false;
    setLoading(true);
    setError(null);
    void parseProjectDocx(projectPath, path)
      .then((result) => {
        if (!cancelled) setPayload(result);
      })
      .catch((reason) => {
        if (!cancelled) setError(reason instanceof Error ? reason.message : String(reason));
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });
    return () => {
      cancelled = true;
    };
  }, [modifiedAtMs, path, projectPath, reloadVersion, sizeBytes]);

  const resolvedMarkdown = useMemo(() => {
    if (!payload) return "";
    return payload.markdown.replace(/docx-media:\/\/([^\s)]+)/g, (_match, key: string) => {
      return payload.media[key] ?? "";
    });
  }, [payload]);

  if (loading) {
    if (!showSpinner) return <div className="h-full" />;
    return (
      <div className="flex h-full items-center justify-center">
        <Spin description={t("fileTabs.loading")} />
      </div>
    );
  }

  if (error || !payload) {
    return (
      <div className="flex h-full items-center justify-center px-6">
        <Empty
          image={<FileWordOutlined className="text-5xl text-[var(--cs-text-tertiary)]" />}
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

  return (
    <div
      data-docx-preview
      className="app-markdown-preview-shell app-thin-scrollbar h-full min-h-0 overflow-auto p-6"
    >
      <MarkdownPreview
        content={resolvedMarkdown}
        emptyText={t("fileTabs.docxEmpty")}
        filePath={path}
        projectPath={projectPath}
        className="app-markdown-preview-surface"
      />
    </div>
  );
}
