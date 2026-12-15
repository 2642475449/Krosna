import { DiffViewer } from "@/components/editors/DiffViewer";
import { Alert, Button, Empty, Image } from "antd";
import {
  ExportOutlined,
} from "@ant-design/icons";
import {
  openInAssociatedApplication,
} from "@/lib/api";
import { shouldRenderGitDiffSideBySide } from "@/lib/gitDiffLayout";
import { useAppStore } from "@/store";
import { useTranslation } from "react-i18next";
import { GitConflictTabView } from "@/components/GitConflictTabView";


interface GitDiffTabViewProps {
  tabId: string;
  isActive?: boolean;
}

function resolveProjectFilePath(projectPath: string, filePath: string) {
  const normalized = filePath.replace(/\\/g, "/");
  if (/^[a-zA-Z]:\//.test(normalized) || normalized.startsWith("//") || normalized.startsWith("/")) {
    return filePath;
  }
  return `${projectPath.replace(/[\\/]+$/, "")}\\${filePath.replace(/^[\\/]+/, "")}`;
}

function GitDiffTabView({ tabId, isActive = true }: GitDiffTabViewProps) {
  const { t } = useTranslation();
  const document = useAppStore((s) => s.gitDiffDocuments[tabId]);
  const currentProject = useAppStore((s) => s.currentProject);
  if (!document) {
    return <Empty className="mt-16" description={t("sidebar.gitClickToViewDiff")} />;
  }

  if (document.changeKind === "conflicted" && currentProject) {
    return (
      <GitConflictTabView
        projectPath={currentProject.path}
        filePath={document.path}
        isBinary={document.isBinary}
      />
    );
  }

  if (document.contentKind === "image") {
    const imageVersions = [
      { label: document.originalLabel, src: document.originalImage },
      { label: document.modifiedLabel, src: document.modifiedImage },
    ];

    return (
      <div className="flex h-full min-h-0 flex-col">
        <div
          className="flex min-h-[36px] items-center justify-between gap-3 border-b border-[var(--cs-border-sidebar)] px-3 py-2 text-[11px]"
        >
          <span className="min-w-0 truncate text-[var(--cs-text-primary)]">
            {document.name}
          </span>
          <span className="max-w-[38vw] truncate text-[var(--cs-text-tertiary)]">
            {document.path}
          </span>
        </div>
        <div className="app-thin-scrollbar grid min-h-0 flex-1 grid-cols-1 gap-px overflow-auto bg-[var(--cs-border-sidebar)] md:grid-cols-2">
          {imageVersions.map((version) => (
            <section
              key={version.label}
              className="flex min-h-[240px] min-w-0 flex-col bg-[var(--cs-bg-card-solid)]"
            >
              <div className="shrink-0 border-b border-[var(--cs-border-sidebar)] px-3 py-2 text-[11px] font-medium text-[var(--cs-text-secondary)]">
                {version.label}
              </div>
              <div className="flex min-h-0 flex-1 items-center justify-center overflow-auto p-4">
                {version.src ? (
                  <Image
                    src={version.src}
                    alt={`${document.name} (${version.label})`}
                    className="max-h-full max-w-full object-contain"
                    classNames={{ root: "flex h-full min-h-0 w-full items-center justify-center" }}
                  />
                ) : (
                  <Empty
                    image={Empty.PRESENTED_IMAGE_SIMPLE}
                    description={t("sidebar.gitImageVersionUnavailable")}
                  />
                )}
              </div>
            </section>
          ))}
        </div>
      </div>
    );
  }

  if (document.isBinary) {
    return (
      <div className="flex h-full min-h-0 flex-col p-4">
        <Alert
          type="info"
          showIcon
          title={t("common.binaryUnsupported")}
          action={
            <Button
              size="small"
              type="text"
              icon={<ExportOutlined />}
              onClick={() => {
                const path = currentProject
                  ? resolveProjectFilePath(currentProject.path, document.path)
                  : document.path;
                void openInAssociatedApplication(path);
              }}
            >
              {t("common.openInAssociatedApp")}
            </Button>
          }
        />
      </div>
    );
  }

  return (
    <div className="flex h-full min-h-0 flex-col">
      <div
        className="flex items-center justify-between px-3 py-2 text-[11px]"
        style={{ borderBottom: "1px solid var(--cs-border-sidebar)" }}
      >
        <div className="flex min-w-0 flex-1 items-center gap-3">
          <span className="truncate" style={{ color: "var(--cs-text-primary)" }}>
            {document.name}
          </span>
          <span style={{ color: "var(--cs-text-tertiary)" }}>
            {document.originalLabel}
            {" -> "}
            {document.modifiedLabel}
          </span>
        </div>
        <div className="flex min-w-0 items-center gap-1">
          <span className="max-w-[38vw] truncate" style={{ color: "var(--cs-text-tertiary)" }}>
            {document.path}
          </span>
        </div>
      </div>

      <DiffViewer
        tabId={tabId}
        filePath={document.path}
        isActive={isActive}
        original={document.originalContent}
        modified={document.modifiedContent}
        originalLabel={document.originalLabel}
        modifiedLabel={document.modifiedLabel}
        sideBySide={shouldRenderGitDiffSideBySide(document.changeKind)}
      />
    </div>
  );
}

export default GitDiffTabView;
