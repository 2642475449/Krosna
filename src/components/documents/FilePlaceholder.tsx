import type { ReactNode } from "react";
import { Button, Empty } from "antd";
import { CodeOutlined, FileOutlined, FolderOpenOutlined, ReloadOutlined } from "@ant-design/icons";
import { useTranslation } from "react-i18next";

export interface FilePlaceholderProps {
  icon?: ReactNode;
  description: ReactNode;
  onRetry?: () => void;
  onOpenHex?: () => void;
  onOpenExternal?: () => void;
}

export default function FilePlaceholder({
  icon,
  description,
  onRetry,
  onOpenHex,
  onOpenExternal,
}: FilePlaceholderProps) {
  const { t } = useTranslation();

  return (
    <div className="flex h-full min-h-0 items-center justify-center bg-[var(--cs-bg-card-solid)] px-6 py-8">
      <Empty
        image={icon ?? <FileOutlined className="text-5xl text-[var(--cs-text-tertiary)]" />}
        description={<span className="text-[13px] text-[var(--cs-text-secondary)]">{description}</span>}
      >
        {(onRetry || onOpenHex || onOpenExternal) ? (
          <div className="flex flex-wrap items-center justify-center gap-2">
            {onRetry ? (
              <Button icon={<ReloadOutlined />} onClick={onRetry}>
                {t("common.retry")}
              </Button>
            ) : null}
            {onOpenHex ? (
              <Button icon={<CodeOutlined />} onClick={onOpenHex}>
                {t("fileTabs.openHexView")}
              </Button>
            ) : null}
            {onOpenExternal ? (
              <Button icon={<FolderOpenOutlined />} onClick={onOpenExternal}>
                {t("common.openInAssociatedApp")}
              </Button>
            ) : null}
          </div>
        ) : null}
      </Empty>
    </div>
  );
}
