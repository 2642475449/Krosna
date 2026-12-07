import { Alert, Button, Empty, Image, Spin, message } from "antd";
import { CopyOutlined, HistoryOutlined, LockOutlined } from "@ant-design/icons";
import { useCallback, useEffect, useMemo, useState } from "react";
import { useTranslation } from "react-i18next";
import MonacoTextEditor from "@/components/editors/MonacoTextEditor";
import { gitFileAtCommit } from "@/lib/api";
import { useAppStore } from "@/store";
import {
  parseFileVersionTabId,
  useGitFileHistoryStore,
} from "@/store/slices/gitFileHistory";
import type { GitFileAtCommitResult } from "@/types";
import "./GitFileHistoryTabView.css";

interface GitFileVersionTabViewProps {
  tabId: string;
  projectPath: string;
  filePath: string;
  isActive?: boolean;
}

const NOOP = () => {};

export default function GitFileVersionTabView({
  tabId,
  projectPath,
  filePath,
  isActive = true,
}: GitFileVersionTabViewProps) {
  const { t } = useTranslation();
  const openGitFileHistoryTab = useAppStore((s) => s.openGitFileHistoryTab);
  const storedMeta = useGitFileHistoryStore((s) => s.fileVersionsByTabId[tabId]);

  const parsedMeta = useMemo(() => {
    if (storedMeta) {
      return storedMeta;
    }
    const parsed = parseFileVersionTabId(tabId);
    if (!parsed) return null;
    return {
      tabId,
      projectPath,
      oid: parsed.oid,
      shortOid: parsed.shortOid,
      filePath: filePath || parsed.filePath,
    };
  }, [storedMeta, tabId, projectPath, filePath]);

  const [snapshot, setSnapshot] = useState<GitFileAtCommitResult | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);

  const loadSnapshot = useCallback(async () => {
    if (!parsedMeta) return;
    setLoading(true);
    setError(null);
    try {
      const result = await gitFileAtCommit(
        parsedMeta.projectPath,
        parsedMeta.oid,
        parsedMeta.filePath,
      );
      setSnapshot(result);
    } catch (err) {
      setSnapshot(null);
      setError(err instanceof Error ? err.message : String(err));
    } finally {
      setLoading(false);
    }
  }, [parsedMeta]);

  useEffect(() => {
    void loadSnapshot();
  }, [loadSnapshot]);

  const handleCopyHash = useCallback(async () => {
    if (!parsedMeta) return;
    try {
      await navigator.clipboard.writeText(parsedMeta.oid);
      message.success(t("gitFileHistory.hashCopied", { hash: parsedMeta.shortOid }));
    } catch {
      message.error(t("common.copyFailed"));
    }
  }, [parsedMeta, t]);

  if (!parsedMeta) {
    return (
      <div className="flex h-full w-full items-center justify-center p-6">
        <Empty description={t("gitFileHistory.versionLoadFailed")} />
      </div>
    );
  }

  return (
    <div className="app-file-history-root">
      <div className="app-file-version-banner">
        <div className="flex min-w-0 items-center gap-2">
          <LockOutlined className="text-[var(--cs-text-tertiary)] shrink-0" />
          <span className="text-xs font-medium text-[var(--cs-text-secondary)] shrink-0">
            {t("gitFileHistory.readOnlyVersionBanner")}
          </span>
          <button
            type="button"
            className="app-file-history-hash-btn shrink-0"
            onClick={() => void handleCopyHash()}
          >
            <span>@{parsedMeta.shortOid}</span>
            <CopyOutlined className="text-[11px]" />
          </button>
          <span className="font-mono text-xs text-[var(--cs-text-primary)] truncate">
            {parsedMeta.filePath}
          </span>
        </div>

        <Button
          size="small"
          icon={<HistoryOutlined />}
          onClick={() => openGitFileHistoryTab(parsedMeta.filePath)}
        >
          {t("gitFileHistory.backToHistory")}
        </Button>
      </div>

      <div className="flex flex-1 min-h-0 flex-col">
        {loading ? (
          <div className="flex flex-1 items-center justify-center p-6">
            <Spin size="small" tip={t("gitFileHistory.loadingVersion")} />
          </div>
        ) : error ? (
          <div className="p-4">
            <Alert
              type="error"
              showIcon
              message={t("gitFileHistory.versionLoadFailed")}
              description={error}
              action={
                <Button size="small" onClick={() => void loadSnapshot()}>
                  {t("gitFileHistory.retry")}
                </Button>
              }
            />
          </div>
        ) : !snapshot ? null : snapshot.contentKind === "image" && snapshot.imageDataUrl ? (
          <div className="flex flex-1 items-center justify-center overflow-auto p-6">
            <Image src={snapshot.imageDataUrl} alt={snapshot.filePath} />
          </div>
        ) : snapshot.isBinary ? (
          <div className="flex flex-1 items-center justify-center p-6">
            <Empty
              image={Empty.PRESENTED_IMAGE_SIMPLE}
              description={t("gitFileHistory.binaryVersionNotice")}
            />
          </div>
        ) : (
          <MonacoTextEditor
            isActive={isActive}
            statusTabId={tabId}
            filePath={snapshot.filePath}
            value={snapshot.content}
            readOnly
            onChange={NOOP}
          />
        )}
      </div>
    </div>
  );
}
