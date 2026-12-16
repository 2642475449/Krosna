import { useCallback, useEffect, useState } from "react";
import { Button, Dropdown, Input, message, Modal, Tooltip } from "antd";
import type { MenuProps } from "antd";
import {
  CheckOutlined,
  DownOutlined,
  LoadingOutlined,
  SyncOutlined,
} from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import type { GitCommitMessageProfile, GitRepositoryOperationState } from "@/types";
import { getGitOperationLabelKey, isGitOperationInProgress } from "@/lib/gitOperationState";

import { useGitWidget } from "@/hooks/useWorkspaceRows";
import { getGitPrimaryAction } from "@/lib/gitPrimaryAction";

interface GitCommitComposerProps {
  remoteReady?: boolean;
  branchName: string;
  commitMessage: string;
  onCommitMessageChange: (value: string) => void;
  onClearCommitMessage: () => void;
  hasLocalChanges: boolean;
  stagedChangeCount: number;
  unstagedChangeCount: number;
  aheadCount: number;
  behindCount: number;
  hasSyncChanges: boolean;
  syncChangeCount: number;
  operationState: GitRepositoryOperationState;
  committing: boolean;
  canGenerateCommitMessage: boolean;
  generateCommitMessageHint?: string;
  generatingCommitMessage: boolean;
  commitMessageProfiles: GitCommitMessageProfile[];
  defaultCommitMessageProfileId: string;
  onCommit: (message: string) => Promise<void>;
  onCommitAmend: (message: string) => Promise<void>;
  onCommitAndPush: (message: string) => Promise<void>;
  onCommitAndSync: (message: string) => Promise<void>;
  onPush: () => Promise<void>;
  onPull: () => Promise<void>;
  onPullWithStash: () => Promise<void>;
  onSyncChanges: () => Promise<void>;
  onGenerateCommitMessage: (profileId?: string) => Promise<void>;
}

interface PendingCommitAction {
  action: (message: string) => Promise<void>;
  message: string;
}

export function GitCommitComposer({
  remoteReady = true,
  branchName,
  commitMessage,
  onCommitMessageChange,
  onClearCommitMessage,
  hasLocalChanges,
  stagedChangeCount,
  unstagedChangeCount,
  hasSyncChanges,
  aheadCount,
  behindCount,
  operationState,
  committing,
  canGenerateCommitMessage,
  generateCommitMessageHint,
  generatingCommitMessage,
  commitMessageProfiles,
  defaultCommitMessageProfileId,
  onCommit,
  onCommitAmend,
  onCommitAndPush,
  onCommitAndSync,
  onPush,
  onPull,
  onPullWithStash,
  onSyncChanges,
  onGenerateCommitMessage,
}: GitCommitComposerProps) {
  const { t } = useTranslation();
  const [pendingStageAllAction, setPendingStageAllAction] =
    useState<PendingCommitAction | null>(null);
  const [commitMenuOpen, setCommitMenuOpen] = useState(false);
  const [pullConfirmOpen, setPullConfirmOpen] = useState(false);

  const trimmedMessage = commitMessage.trim();
  const hasStagedChanges = stagedChangeCount > 0;
  const hasUnstagedChanges = unstagedChangeCount > 0;
  const willStageAllBeforeCommit = !hasStagedChanges && hasUnstagedChanges;
  const hasMixedChanges = hasStagedChanges && hasUnstagedChanges;
  const operationInProgress = isGitOperationInProgress(operationState);
  const operationLabel = t(getGitOperationLabelKey(operationState));
  const operationBlockedReason = t("sidebar.gitOperationInProgress", {
    operation: operationLabel,
  });
  const canCommit =
    !committing && !operationInProgress && hasLocalChanges && trimmedMessage.length > 0;
  const canSync =
    !committing && !operationInProgress && remoteReady && hasSyncChanges;
  const canOpenCommitMenu =
    !committing && !operationInProgress;
  const primaryAction = getGitPrimaryAction({ hasLocalChanges, remoteReady, ahead: aheadCount, behind: behindCount });
  const canPrimaryAction = primaryAction === "commit" ? canCommit : primaryAction !== "none" && !committing && !operationInProgress;

  const primaryCommitText = willStageAllBeforeCommit
    ? t("sidebar.gitStageAllAndCommit", { defaultValue: "暂存并提交" })
    : t("sidebar.gitCommit");

  const commitDisabledReason = operationInProgress
    ? operationBlockedReason
    : committing
    ? t("sidebar.gitBusy")
    : !hasLocalChanges
      ? t("sidebar.gitNoChanges")
      : !trimmedMessage
        ? t("sidebar.gitCommitEmptyMessage")
        : null;

  const syncDisabledReason = operationInProgress
    ? operationBlockedReason
    : committing
    ? t("sidebar.gitBusy")
    : !hasSyncChanges
      ? t("sidebar.gitNoSyncChanges")
      : null;

  const primaryActionDisabledReason = primaryAction === "commit" ? commitDisabledReason : operationInProgress ? operationBlockedReason : committing ? t("sidebar.gitBusy") : t("sidebar.gitNoChanges");
  const primaryActionText = primaryAction === "commit" ? primaryCommitText
    : primaryAction === "push" ? `↑ ${t("sidebar.remoteActions.push")} ${aheadCount}`
    : primaryAction === "pull" ? `↓ ${t("sidebar.remoteActions.pull")} ${behindCount}`
    : primaryAction === "sync" ? `${t("sidebar.remoteActions.sync")} ↑${aheadCount} ↓${behindCount}`
    : t("sidebar.gitNoChanges");

  const executeCommitAction = useCallback(
    async (
      action: (message: string) => Promise<void>,
      messageText: string,
    ) => {
      try {
        await action(messageText);
        onClearCommitMessage();
      } catch {
        // The Git operation owns its global Toast feedback.
      }
    },
    [onClearCommitMessage]
  );

  const [composerShake, setComposerShake] = useState(false);
  useEffect(() => {
    if (!composerShake) return;
    const timer = window.setTimeout(() => setComposerShake(false), 260);
    return () => window.clearTimeout(timer);
  }, [composerShake]);

  const runCommitAction = useCallback(
    async (action: (message: string) => Promise<void>) => {
      if (!trimmedMessage) {
        setComposerShake(false);
        requestAnimationFrame(() => setComposerShake(true));
        message.warning(t("sidebar.gitCommitEmptyMessage"));
        return;
      }
      if (operationInProgress) {
        message.warning(operationBlockedReason);
        return;
      }
      if (!hasLocalChanges) {
        message.warning(t("sidebar.gitNoChanges"));
        return;
      }

      if (willStageAllBeforeCommit) {
        setPendingStageAllAction({
          action,
          message: trimmedMessage,
        });
        return;
      }

      await executeCommitAction(action, trimmedMessage);
    },
    [
      executeCommitAction,
      hasLocalChanges,
      operationBlockedReason,
      operationInProgress,
      t,
      trimmedMessage,
      willStageAllBeforeCommit,
    ]
  );

  const handleConfirmStageAllCommit = useCallback(() => {
    const pending = pendingStageAllAction;
    if (!pending) return;

    setPendingStageAllAction(null);
    void executeCommitAction(pending.action, pending.message);
  }, [executeCommitAction, pendingStageAllAction]);

  const handleCommit = useCallback(
    () => runCommitAction(onCommit),
    [onCommit, runCommitAction]
  );

  const handleCommitAmend = useCallback(
    () => runCommitAction(onCommitAmend),
    [onCommitAmend, runCommitAction]
  );

  const handleCommitAndPush = useCallback(
    () => runCommitAction(onCommitAndPush),
    [onCommitAndPush, runCommitAction]
  );

  const handleCommitAndSync = useCallback(
    () => runCommitAction(onCommitAndSync),
    [onCommitAndSync, runCommitAction]
  );

  const requestPull = useCallback(() => {
    if (operationInProgress) {
      message.warning(operationBlockedReason);
      return;
    }
    setCommitMenuOpen(false);
    if (!hasLocalChanges) {
      void onPull().catch(() => undefined);
      return;
    }

    // Give the Dropdown one render boundary to close before opening the Modal.
    window.setTimeout(() => setPullConfirmOpen(true), 0);
  }, [hasLocalChanges, onPull, operationBlockedReason, operationInProgress]);

  const handleConfirmPullWithStash = useCallback(async () => {
    if (operationInProgress) {
      message.warning(operationBlockedReason);
      return;
    }
    await onPullWithStash();
    setPullConfirmOpen(false);
  }, [onPullWithStash, operationBlockedReason, operationInProgress]);

  const commitMenuItems: MenuProps["items"] = [
    {
      key: "commit",
      label: t("sidebar.gitCommit"),
      disabled: !canCommit,
    },
    {
      key: "commit-amend",
      label: t("sidebar.gitCommitAmend"),
      disabled: !canCommit,
    },
    {
      key: "commit-and-push",
      label: t("sidebar.gitCommitAndPush"),
      disabled: !canCommit || !remoteReady,
    },
    {
      key: "commit-and-sync",
      label: t("sidebar.gitCommitAndSync"),
      disabled: !canCommit || !remoteReady,
    },
    { type: "divider" },
    { key: "push", label: t("sidebar.remoteActions.push"), disabled: committing || operationInProgress || !remoteReady || aheadCount === 0 },
    {
      key: "pull",
      label: t("sidebar.gitPull"),
      disabled: committing || operationInProgress || !remoteReady,
      title: operationInProgress ? operationBlockedReason : undefined,
    },
    {
      key: "sync-changes",
      label: t("sidebar.gitSyncChanges"),
      disabled: !canSync,
      title: syncDisabledReason ?? undefined,
    },
  ];

  const handleCommitMenuClick = useCallback(
    ({ key }: { key: string }) => {
      switch (key) {
        case "commit":
          void handleCommit();
          break;
        case "commit-amend":
          void handleCommitAmend();
          break;
        case "commit-and-push":
          void handleCommitAndPush();
          break;
        case "commit-and-sync":
          void handleCommitAndSync();
          break;
        case "push":
          setCommitMenuOpen(false);
          void onPush().catch(() => undefined);
          break;
        case "pull":
          requestPull();
          break;
        case "sync-changes":
          void onSyncChanges().catch(() => undefined);
          break;
        default:
          break;
      }
    },
    [handleCommit, handleCommitAmend, handleCommitAndPush, handleCommitAndSync, onPush, onSyncChanges, requestPull]
  );

  const handleGenerateCommitMessage = useCallback(async (profileId?: string) => {
    if (!canGenerateCommitMessage || generatingCommitMessage) return;
    try {
      await onGenerateCommitMessage(profileId);
    } catch {
      // The generator owns its global Toast feedback.
    }
  }, [canGenerateCommitMessage, generatingCommitMessage, onGenerateCommitMessage]);

  const defaultCommitMessageProfile = commitMessageProfiles.find(
    (profile) => profile.id === defaultCommitMessageProfileId,
  ) ?? commitMessageProfiles[0];
  const commitMessageProfileMenuItems: MenuProps["items"] = commitMessageProfiles.map(
    (profile) => ({
      key: profile.id,
      label: (
        <span className="flex min-w-0 items-center gap-2">
          <span className="min-w-0 flex-1 truncate">{profile.name}</span>
          {profile.id === defaultCommitMessageProfileId && (
            <span className="text-[10px]" style={{ color: "var(--cs-text-tertiary)" }}>
              {t("sidebar.gitCommitMessageProfileDefault")}
            </span>
          )}
        </span>
      ),
    }),
  );

  const commitScopeText = hasMixedChanges
    ? t("sidebar.gitCommitScopeStagedOnly", { count: stagedChangeCount })
    : hasStagedChanges
      ? t("sidebar.gitCommitScopeStaged", { count: stagedChangeCount })
      : hasUnstagedChanges
        ? t("sidebar.gitCommitScopeAll", { count: unstagedChangeCount })
        : t("sidebar.gitCommitShortcut", { defaultValue: "Ctrl+Enter" });

  const placeholder = t("sidebar.gitCommitPlaceholderShort", { branch: branchName });
  const aiLabel = t("sidebar.gitGenerateShort");
  const composer = useGitWidget((el) => ({
    kind: "composer", text: commitMessage || placeholder, placeholder: !commitMessage,
    scroll: Math.round(el.querySelector("textarea")?.scrollTop ?? 0),
    scope: commitScopeText, mixed: hasMixedChanges, ai: aiLabel,
    enabled: canGenerateCommitMessage, loading: generatingCommitMessage,
    hot: el.querySelector(".git-commit-ai-btn:hover") ? "generate"
      : el.querySelector(".git-commit-ai-menu-btn:hover") ? "profiles" : undefined,
  }));
  const actions = useGitWidget((el) => ({
    kind: "actions", name: primaryActionText, action: primaryAction, ready: canPrimaryAction,
    menu: canOpenCommitMenu, loading: committing,
    hot: el.querySelector(".git-commit-primary-btn:hover") ? "primary"
      : el.querySelector(".git-commit-menu-btn:hover") ? "menu" : undefined,
  }));

  return (
    <div className="git-composer-shell">
      {/* 超长草稿留在原始输入框，避免超出宿主的单控件字节上限。 */}
      <div ref={composer.ref} data-gpui-web={commitMessage.length > 16_384 || undefined} className={`git-commit-composer mb-2 ${composerShake ? "app-error-shake" : ""}`}>
        <div className="git-commit-composer-body">
          <Input.TextArea
            className="git-commit-composer-input"
            aria-label={placeholder}
            value={commitMessage}
            onChange={(e) => onCommitMessageChange(e.target.value)}
            placeholder={placeholder}
            autoSize={{ minRows: 2, maxRows: 8 }}
            variant="borderless"
            onKeyDown={(e) => {
              if (!e.nativeEvent.isComposing && (e.ctrlKey || e.metaKey) && e.key === "Enter" && canCommit) {
                e.preventDefault();
                void handleCommit();
              }
            }}
          />
        </div>
        <div className="git-commit-composer-footer">
          <span
            className="git-commit-composer-scope"
            data-accent={hasMixedChanges ? "true" : "false"}
            title={
              hasMixedChanges
                ? t("sidebar.gitCommitStagedOnlyHint", {
                    defaultValue: "将仅提交已暂存更改，未暂存更改会保留。",
                  })
                : undefined
            }
          >
            {commitScopeText}
          </span>
          <div className="git-commit-ai-group">
            <Tooltip
              title={
                generatingCommitMessage
                  ? t("sidebar.gitGenerateCommitMessageLoading")
                  : `${generateCommitMessageHint ?? t("sidebar.gitGenerateCommitMessage")} · ${defaultCommitMessageProfile?.name ?? ""}`
              }
              mouseEnterDelay={0.4}
            >
              <Button
                type="text"
                size="small"
                className="git-commit-ai-btn"
                aria-label={
                  generatingCommitMessage
                    ? t("sidebar.gitGenerateCommitMessageLoading")
                    : generateCommitMessageHint ?? t("sidebar.gitGenerateCommitMessage")
                }
                onClick={() => void handleGenerateCommitMessage()}
                disabled={!canGenerateCommitMessage}
              >
                {generatingCommitMessage && !composer.native ? <LoadingOutlined /> : aiLabel}
              </Button>
            </Tooltip>
            <Dropdown
              trigger={["click"]}
              disabled={!canGenerateCommitMessage}
              menu={{
                items: commitMessageProfileMenuItems,
                onClick: ({ key }) => void handleGenerateCommitMessage(key),
              }}
              placement="bottomRight"
            >
              <Button
                type="text"
                size="small"
                className="git-commit-ai-menu-btn"
                aria-label={t("sidebar.gitChooseCommitMessageProfile")}
                icon={composer.native ? undefined : <DownOutlined className="text-[10px]" />}
              />
            </Dropdown>
          </div>
        </div>
      </div>

      <div ref={actions.ref} className="git-commit-actions">
        <Tooltip title={canPrimaryAction ? primaryActionText : primaryActionDisabledReason} mouseEnterDelay={0.4}>
          <span className="flex min-w-0 flex-1">
            <Button
              className="git-commit-primary-btn"
              data-ready={canPrimaryAction ? "true" : "false"}
              size="middle"
              aria-label={primaryActionText}
              icon={actions.native ? undefined : primaryAction === "commit" || primaryAction === "none" ? <CheckOutlined /> : primaryAction === "sync" ? <SyncOutlined /> : undefined}
              loading={committing}
              disabled={!canPrimaryAction}
              onClick={() => {
                if (!canPrimaryAction) return;
                if (primaryAction === "commit") void handleCommit();
                else if (primaryAction === "pull") requestPull();
                else void (primaryAction === "push" ? onPush() : onSyncChanges()).catch(() => undefined);
              }}
            >
              {!actions.native && <span key={primaryAction} className="app-text-swap">{primaryActionText}</span>}
            </Button>
          </span>
        </Tooltip>
        <Dropdown
          trigger={["click"]}
          menu={{ items: commitMenuItems, onClick: handleCommitMenuClick }}
          open={commitMenuOpen}
          onOpenChange={setCommitMenuOpen}
        >
          <Button
            className="git-commit-menu-btn"
            data-ready={canPrimaryAction ? "true" : "false"}
            aria-label={t("sidebar.moreActions", { defaultValue: "更多提交操作" })}
            size="middle"
            disabled={!canOpenCommitMenu}
          >
            {!actions.native && <DownOutlined className="text-[10px]" />}
          </Button>
        </Dropdown>
      </div>

      <Modal
        centered
        title={t("sidebar.gitStageAllCommitConfirmTitle", {
          defaultValue: "暂存所有更改并提交？",
        })}
        open={pendingStageAllAction !== null}
        okText={t("sidebar.gitStageAllAndCommit", { defaultValue: "暂存并提交" })}
        cancelText={t("common.cancel")}
        confirmLoading={committing}
        onOk={handleConfirmStageAllCommit}
        onCancel={() => setPendingStageAllAction(null)}
      >
        <p>
          {t("sidebar.gitStageAllCommitConfirmContent", {
            count: unstagedChangeCount,
            defaultValue: "当前没有已暂存文件，将先暂存全部未暂存更改，再执行提交。",
          })}
        </p>
      </Modal>
      <Modal
        centered
        title={t("sidebar.gitPullWithStashTitle")}
        open={pullConfirmOpen}
        okText={t("sidebar.gitPullWithStashAction")}
        cancelText={t("common.cancel")}
        confirmLoading={committing}
        cancelButtonProps={{ disabled: committing }}
        closable={!committing}
        mask={{ closable: !committing }}
        onOk={() => void handleConfirmPullWithStash()}
        onCancel={() => setPullConfirmOpen(false)}
      >
        <p>{t("sidebar.gitPullWithStashDescription")}</p>
        <p className="mt-2 text-xs text-[color:var(--cs-text-secondary)]">
          {t("sidebar.gitPullWithStashSummary", {
            staged: stagedChangeCount,
            unstaged: unstagedChangeCount,
          })}
        </p>
      </Modal>
    </div>
  );
}
