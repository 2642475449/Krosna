import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { Button, Popover, Tooltip, Input, message, Modal, type InputRef } from "antd";
import {
  PlusOutlined,
  CheckOutlined,
  DownOutlined,
  EditOutlined,
  DeleteOutlined,
  CodeOutlined,
  RobotOutlined,
  SearchOutlined,
} from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { useAppStore } from "@/store";
import { launchRunner } from "@/store/slices/bottomRunnerRuntime";
import { refreshQuickCommandUsage, useQuickCommandUsageStore } from "@/store/slices/quickCommandUsage";
import { useProjectQuickCommandsStore, persistQuickCommand, deletePersistedQuickCommand } from "@/store/slices/projectQuickCommands";
import type { AgentCliInfo, AntigravitySessionLaunchOptions, ClaudeSessionLaunchOptions, GrokSessionLaunchOptions, QoderSessionLaunchOptions, TerminalQuickCommand } from "@/types";
import {
  isQuickCommandComplete,
  flattenQuickCommand,
  createQuickCommandDraft,
  quickCommandMatchesRepository,
} from "@/lib/quickCommands";
import { searchQuickCommands } from "@/lib/quickCommandSearch";
import { inspectAgentClis, spawnPty } from "@/lib/api";
import {
  getAgentCommandShell,
  getAgentDisplayName,
  getAgentStartupCommand,
  getDefaultAgentLaunchOptions,
} from "@/lib/agents";
import { QuickCommandDialog } from "./QuickCommandDialog";
import { AgentIcon } from "@/components/AgentIcon";

function PlayTriangleIcon() {
  return (
    <svg
      width="13"
      height="13"
      viewBox="0 0 10 10"
      fill="none"
      aria-hidden="true"
      className="quick-command-trigger-play-icon"
    >
      <path
        d="M2.2 1.65C2.2 1.13 2.77 0.82 3.21 1.09L8.75 4.44C9.17 4.7 9.17 5.3 8.75 5.56L3.21 8.91C2.77 9.18 2.2 8.87 2.2 8.35V1.65Z"
        fill="currentColor"
      />
    </svg>
  );
}

export function QuickCommandsButton() {
  const { t } = useTranslation();
  const currentProject = useAppStore((s) => s.currentProject);
  const terminalQuickCommands = useAppStore((s) => s.terminalQuickCommands);
  const usageByProject = useQuickCommandUsageStore((s) => s.usageByProject);
  const selectedByProject = useQuickCommandUsageStore((s) => s.selectedByProject);
  const setSelectedCommand = useQuickCommandUsageStore((s) => s.setSelectedCommand);
  const saving = useProjectQuickCommandsStore((s) => s.saving);
  const addSession = useAppStore((s) => s.addSession);
  const openTab = useAppStore((s) => s.openTab);
  const updateSession = useAppStore((s) => s.updateSession);
  const agentPermissionDefaults = useAppStore((s) => s.agentPermissionDefaults);
  const defaultTerminalShell = useAppStore((s) => s.defaultTerminalShell);

  const [menuOpen, setMenuOpen] = useState(false);
  const [selectTooltipOpen, setSelectTooltipOpen] = useState(false);
  const [searchQuery, setSearchQuery] = useState("");
  const [selectedIndex, setSelectedIndex] = useState(0);
  const [dialogOpen, setDialogOpen] = useState(false);
  const [editingCommand, setEditingCommand] = useState<TerminalQuickCommand | null>(null);
  const [deletingCommand, setDeletingCommand] = useState<TerminalQuickCommand | null>(null);

  const searchInputRef = useRef<InputRef | null>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const lastRunTimestampRef = useRef(-Infinity);
  const workspaceFocusRef = useRef<HTMLElement | null>(null);
  const restoreRunnerFocusRef = useRef(false);
  useEffect(() => {
    if (!menuOpen && restoreRunnerFocusRef.current) {
      restoreRunnerFocusRef.current = false;
      if (workspaceFocusRef.current?.isConnected) workspaceFocusRef.current.focus({ preventScroll: true });
    }
  }, [menuOpen]);

  const repositoryId = currentProject?.path ?? null;

  useEffect(() => {
    if (repositoryId) void refreshQuickCommandUsage(repositoryId);
  }, [repositoryId]);

  // 终端入口只展示当前项目的完整命令。
  const allVisible = useMemo(() => {
    const visible = terminalQuickCommands.filter((command) =>
      isQuickCommandComplete(command) && quickCommandMatchesRepository(command, repositoryId),
    );
    return searchQuickCommands("", visible, usageByProject);
  }, [terminalQuickCommands, repositoryId, usageByProject]);

  // 搜索过滤
  const filteredCommands = useMemo(() => {
    return searchQuickCommands(searchQuery, allVisible);
  }, [searchQuery, allVisible]);

  // 当前选中命令：优先采用用户显式选择的命令，否则回退到最近使用顺序的首项。
  const selectedCommandId = repositoryId ? selectedByProject[repositoryId] ?? null : null;
  const activeCommand = useMemo(() => {
    if (allVisible.length === 0) return null;
    if (selectedCommandId) {
      const matched = allVisible.find((command) => command.id === selectedCommandId);
      if (matched) return matched;
    }
    return allVisible[0];
  }, [allVisible, selectedCommandId]);

  // 在下拉列表中切换当前选中的快捷命令（仅选中，不立即启动）
  const selectCommand = useCallback(
    (command: TerminalQuickCommand) => {
      if (repositoryId) {
        setSelectedCommand(repositoryId, command.id);
      }
      setMenuOpen(false);
    },
    [repositoryId, setSelectedCommand],
  );

  // 运行命令
  const runCommand = useCallback(
    async (command: TerminalQuickCommand) => {
      if (!currentProject || !quickCommandMatchesRepository(command, currentProject.path)
        || Date.now() - lastRunTimestampRef.current < 300) return;
      lastRunTimestampRef.current = Date.now();
      setMenuOpen(false);
      if (command.action === "terminal-command") {
        restoreRunnerFocusRef.current = menuOpen;
        try {
          await launchRunner(currentProject.path, { ...command, command: flattenQuickCommand(command.command) }, defaultTerminalShell);
        } catch (error) {
          message.error(t("bottomRunner.launchFailed", { error: String(error) }));
        }
        return;
      }
      const isAgentPrompt = command.action === "agent-prompt";
      const commandText = isAgentPrompt
        ? command.command.trim()
        : flattenQuickCommand(command.command);
      // Claude Code requires --session-id to be a valid UUID. Keep the app/PTY
      // session id aligned with Claude's conversation id, just like regular sessions.
      const sessionId = crypto.randomUUID();
      const sessionCreatedAt = Date.now();
      const projectPath = currentProject!.path;
      let selectedAgent: AgentCliInfo | null = null;

      if (isAgentPrompt) {
        if (!command.agentId) {
          message.warning(t("quickCommands.agentRequired"));
          return;
        }
        const agents = await inspectAgentClis();
        selectedAgent = agents.find(
          (agent) => agent.id === command.agentId && agent.installed,
        ) ?? null;
        if (!selectedAgent) {
          message.error(t("quickCommands.boundAgentUnavailable", { name: getAgentDisplayName(command.agentId) }));
          return;
        }
      }

      const launchOptions = isAgentPrompt && selectedAgent
        ? getDefaultAgentLaunchOptions(selectedAgent.id, agentPermissionDefaults)
        : undefined;
      const claudeOptions = selectedAgent?.id === "claude"
        ? (launchOptions as ClaudeSessionLaunchOptions | undefined)
        : undefined;
      const antigravityOptions = selectedAgent?.id === "antigravity"
        ? (launchOptions as AntigravitySessionLaunchOptions | undefined)
        : undefined;
      const qoderOptions = selectedAgent?.id === "qoder"
        ? (launchOptions as QoderSessionLaunchOptions | undefined)
        : undefined;
      const grokOptions = selectedAgent?.id === "grok"
        ? (launchOptions as GrokSessionLaunchOptions | undefined)
        : undefined;
      const claudeSkipPermissions = claudeOptions?.skipPermissions ?? false;

      addSession({
        id: sessionId,
        path: projectPath,
        name: command.label,
        createdAt: sessionCreatedAt,
        active: true,
        ephemeral: !isAgentPrompt,
        hasPromptHistory: isAgentPrompt,
        status: "starting",
        titleSource: "manual",
        agentId: isAgentPrompt ? selectedAgent!.id : defaultTerminalShell,
        agentExecutablePath: isAgentPrompt ? selectedAgent!.executablePath : null,
        agentSessionId: isAgentPrompt && selectedAgent!.id === "pi" ? sessionId : null,
        claudeSkipPermissions: selectedAgent?.id === "claude" ? claudeSkipPermissions : null,
        antigravityDangerouslySkipPermissions:
          selectedAgent?.id === "antigravity" ? antigravityOptions?.dangerouslySkipPermissions ?? false : null,
        antigravitySandbox: selectedAgent?.id === "antigravity" ? antigravityOptions?.sandbox ?? false : null,
        antigravityMode: selectedAgent?.id === "antigravity" ? antigravityOptions?.mode ?? "inherit" : null,
        qoderPermissionMode: selectedAgent?.id === "qoder" ? qoderOptions?.permissionMode ?? "inherit" : null,
        grokAlwaysApprove: selectedAgent?.id === "grok" ? grokOptions?.alwaysApprove ?? false : null,
        grokSandbox: selectedAgent?.id === "grok" ? grokOptions?.sandbox ?? "inherit" : null,
        grokPermissionMode: selectedAgent?.id === "grok" ? grokOptions?.permissionMode ?? "inherit" : null,
      });
      openTab(sessionId);

      try {
        await spawnPty(
          sessionId,
          projectPath,
          false,
          claudeSkipPermissions,
          isAgentPrompt
            ? getAgentStartupCommand(
                selectedAgent!.id,
                selectedAgent!.executablePath,
                selectedAgent!.id === "pi" ? sessionId : null,
                commandText,
                launchOptions,
              )
            : commandText,
          isAgentPrompt ? commandText : undefined,
          isAgentPrompt
            ? getAgentCommandShell(selectedAgent!.id)
            : defaultTerminalShell,
          undefined,
          isAgentPrompt ? selectedAgent!.id : defaultTerminalShell,
          undefined,
          { label: command.label, kind: isAgentPrompt ? "agent" : "terminal" },
        );
        updateSession(sessionId, {
          active: true, status: "running",
          ...(isAgentPrompt ? { lastActivityAt: Date.now() } : {}),
        });
        void useQuickCommandUsageStore.getState().setCommandUsed(projectPath, command.id);
      } catch (error) {
        updateSession(sessionId, { active: false, status: "error" });
        console.error("快速命令执行失败:", error);
        message.error(t("quickCommands.runFailed"));
      }

      setMenuOpen(false);
    },
    [currentProject, addSession, agentPermissionDefaults, defaultTerminalShell, openTab, t, updateSession, menuOpen],
  );

  // 保存命令（新增或编辑）
  const saveCommand = useCallback(
    async (command: TerminalQuickCommand) => {
      try {
        await persistQuickCommand(command, editingCommand?.scope);
        if (repositoryId) {
          setSelectedCommand(repositoryId, command.id);
        }
        message.success(t("quickCommands.saveSuccess"));
        setDialogOpen(false);
        setEditingCommand(null);
      } catch (error) {
        message.error(t("quickCommands.saveFailed", { error: String(error) }));
      }
    },
    [editingCommand, repositoryId, setSelectedCommand, t],
  );

  // 删除命令
  const deleteCommand = useCallback(
    (command: TerminalQuickCommand) => {
      setDeletingCommand(command);
      setMenuOpen(false);
    },
    [],
  );

  const confirmDeleteCommand = useCallback(async () => {
    if (!deletingCommand) return;
    try {
      await deletePersistedQuickCommand(deletingCommand);
      setSelectedIndex((index) => Math.max(0, index - 1));
      setDeletingCommand(null);
      message.success(t("quickCommands.deleteSuccess"));
    } catch (error) {
      message.error(t("quickCommands.deleteFailed", { error: String(error) }));
    }
  }, [deletingCommand, t]);

  // 打开新增对话框
  const openAddDialog = useCallback(() => {
    if (!repositoryId) return;
    setMenuOpen(false);
    setEditingCommand(createQuickCommandDraft({ type: "repository", repositoryId }));
    setDialogOpen(true);
  }, [repositoryId]);

  // 打开编辑对话框
  const openEditDialog = useCallback((command: TerminalQuickCommand) => {
    setMenuOpen(false);
    setEditingCommand(command);
    setDialogOpen(true);
  }, []);

  // 键盘导航
  const handleKeyDown = useCallback(
    (e: React.KeyboardEvent) => {
      const total = filteredCommands.length;
      if (total === 0) return;

      switch (e.key) {
        case "ArrowDown":
          e.preventDefault();
          setSelectedIndex((prev) => (prev + 1) % total);
          break;
        case "ArrowUp":
          e.preventDefault();
          setSelectedIndex((prev) => (prev - 1 + total) % total);
          break;
        case "Enter":
          e.preventDefault();
          if (filteredCommands[selectedIndex]) {
            selectCommand(filteredCommands[selectedIndex]);
          }
          break;
        case "Escape":
          e.preventDefault();
          setMenuOpen(false);
          break;
      }
    },
    [filteredCommands, selectedIndex, selectCommand],
  );

  // 滚动选中项到视图
  const scrollToSelected = useCallback((index: number) => {
    const list = listRef.current;
    if (!list) return;
    const items = list.querySelectorAll("[data-qc-item]");
    const item = items[index] as HTMLElement | undefined;
    if (item) {
      item.scrollIntoView({ block: "nearest" });
    }
  }, []);

  // 菜单打开时重置状态
  const handleOpenChange = useCallback(
    (open: boolean) => {
      setMenuOpen(open);
      if (open) {
        setSelectTooltipOpen(false);
        if (repositoryId) void refreshQuickCommandUsage(repositoryId);
        setSearchQuery("");
        const activeIndex = activeCommand
          ? allVisible.findIndex((command) => command.id === activeCommand.id)
          : 0;
        setSelectedIndex(activeIndex >= 0 ? activeIndex : 0);
        // 聚焦搜索框
        requestAnimationFrame(() => {
          searchInputRef.current?.focus();
        });
      }
    },
    [repositoryId, activeCommand, allVisible],
  );

  // 渲染命令图标
  const renderCommandIcon = (command: TerminalQuickCommand | null, iconClassName = "text-[12px] shrink-0") => {
    if (command?.action === "agent-prompt") {
      if (command.agentId) {
        return <AgentIcon agentId={command.agentId} size={14} />;
      }
      return <RobotOutlined className={`${iconClassName} text-[var(--cs-primary)]`} />;
    }
    return <CodeOutlined className={`${iconClassName} text-[var(--cs-text-secondary)]`} />;
  };

  // 渲染命令项
  const renderCommandItem = (command: TerminalQuickCommand, index: number) => {
    const isHighlighted = index === selectedIndex;
    const isActive = activeCommand?.id === command.id;

    return (
      <div
        key={command.id}
        data-qc-item
        data-highlighted={isHighlighted ? "true" : "false"}
        data-active={isActive ? "true" : "false"}
        role="option"
        aria-selected={isActive}
        className="quick-command-menu-item flex items-center gap-2 px-2.5 py-1.5 cursor-pointer rounded-[6px] transition-colors"
        onClick={() => selectCommand(command)}
        onMouseEnter={() => {
          setSelectedIndex(index);
          scrollToSelected(index);
        }}
      >
        {renderCommandIcon(command)}
        <div className="flex-1 min-w-0">
          <div className="text-xs font-medium truncate flex items-center gap-1.5 text-[var(--cs-text-primary)]">
            <span className="truncate">{command.label}</span>
          </div>
          <div className="text-xs truncate text-[var(--cs-text-tertiary)] font-mono">
            <span className="font-sans">
              {t(
                command.action === "agent-prompt"
                  ? "quickCommands.actionAgent"
                  : "quickCommands.actionTerminal",
              )} · {command.action === "agent-prompt" && command.agentId
                ? `${getAgentDisplayName(command.agentId)} · `
                : ""}
            </span>
            {command.command}
          </div>
        </div>
        <div className="flex items-center gap-0.5 shrink-0">
          <div className="quick-command-menu-actions flex items-center gap-0.5 transition-opacity">
            <Button
              type="text"
              size="small"
              icon={<EditOutlined className="text-xs" />}
              onClick={(e) => {
                e.stopPropagation();
                openEditDialog(command);
              }}
              aria-label={t("quickCommands.editCommand")}
            />
            <Button
              type="text"
              size="small"
              danger
              icon={<DeleteOutlined className="text-xs" />}
              onMouseDown={(e) => {
                e.preventDefault();
                e.stopPropagation();
              }}
              onClick={(e) => {
                e.stopPropagation();
                deleteCommand(command);
              }}
              aria-label={t("common.delete")}
            />
          </div>
          {isActive && (
            <CheckOutlined
              className="text-xs text-[var(--cs-primary)] ml-0.5"
              aria-hidden="true"
            />
          )}
        </div>
      </div>
    );
  };

  // 菜单内容
  const menuContent = (
    <div
      className="quick-command-menu flex flex-col"
      onKeyDown={handleKeyDown}
    >
      {/* 搜索框 */}
      {allVisible.length > 1 && (
        <div className="px-2 pt-2 pb-1">
          <Input
            ref={searchInputRef}
            prefix={<SearchOutlined className="text-[12px] text-[var(--cs-text-tertiary)]" />}
            placeholder={t("quickCommands.searchPlaceholder")}
            value={searchQuery}
            onChange={(e) => {
              setSearchQuery(e.target.value);
              setSelectedIndex(0);
            }}
            size="small"
            allowClear
            className="rounded-[6px]"
          />
        </div>
      )}

      {/* 命令列表 */}
      <div
        ref={listRef}
        role="listbox"
        aria-label={t("quickCommands.selectCommand")}
        className="quick-command-menu-list app-thin-scrollbar flex-1 overflow-y-auto px-1 py-1"
      >
        {filteredCommands.length === 0 ? (
          <div className="text-xs text-center py-4 text-[var(--cs-text-tertiary)]">
            {t("quickCommands.noCommands")}
          </div>
        ) : (
          filteredCommands.map((command, index) => renderCommandItem(command, index))
        )}
      </div>

      {/* 底部添加按钮 */}
      <div className="quick-command-menu-footer px-2 py-1.5">
        <Button
          type="text"
          block
          size="small"
          icon={<PlusOutlined className="text-xs" />}
          onClick={openAddDialog}
          className="!justify-start text-xs"
        >
          {t("quickCommands.addCommand")}
        </Button>
      </div>
    </div>
  );

  // 所有 Hook 都执行后再隐藏无项目上下文的入口。
  if (!repositoryId) return null;

  // 空状态：显示添加按钮
  if (allVisible.length === 0) {
    return (
      <>
        <Tooltip title={t("quickCommands.addTooltip")}>
          <button
            type="button"
            className="quick-command-trigger quick-command-trigger-single"
            onClick={openAddDialog}
          >
            <PlusOutlined className="text-[10px]" />
            <span className="leading-none">{t("quickCommands.addCommand")}</span>
          </button>
        </Tooltip>
        <QuickCommandDialog
          saving={saving}
          open={dialogOpen}
          command={editingCommand ?? createQuickCommandDraft({ type: "repository", repositoryId })}
          onSave={saveCommand}
          onCancel={() => {
            setDialogOpen(false);
            setEditingCommand(null);
          }}
          repositoryId={editingCommand?.scope.repositoryId ?? repositoryId}
        />
      </>
    );
  }

  // 非空状态：两段式控件（左侧下拉选择 + 右侧三角启动按钮）
  return (
    <>
      <div
        className="quick-command-trigger-group"
        data-open={menuOpen ? "true" : "false"}
      >
        {/* 左侧：下拉选择当前快捷命令 */}
        <Tooltip
          open={!menuOpen && selectTooltipOpen}
          onOpenChange={setSelectTooltipOpen}
          title={
            activeCommand
              ? `${activeCommand.label}: ${activeCommand.command}`
              : t("quickCommands.selectCommand")
          }
        >
          <Popover
            content={menuContent}
            trigger="click"
            open={menuOpen}
            onOpenChange={handleOpenChange}
            placement="bottomRight"
            styles={{ container: { padding: 0 } }}
            arrow={false}
          >
            <button
              type="button"
              className="quick-command-trigger-part quick-command-trigger-select"
              onMouseDown={(event) => {
                if (document.activeElement instanceof HTMLElement) {
                  workspaceFocusRef.current = document.activeElement;
                }
                event.preventDefault();
              }}
              data-open={menuOpen ? "true" : "false"}
              aria-label={t("quickCommands.selectCommand")}
              aria-haspopup="listbox"
              aria-expanded={menuOpen}
            >
              {renderCommandIcon(activeCommand)}
              <span className="truncate leading-none font-medium">
                {activeCommand?.label ?? ""}
              </span>
              <DownOutlined className="quick-command-trigger-chevron" aria-hidden="true" />
            </button>
          </Popover>
        </Tooltip>

        {/* 右侧：三角启动按钮 */}
        <Tooltip
          title={
            activeCommand
              ? `${t("quickCommands.runCommand", { label: activeCommand.label })}: ${activeCommand.command}`
              : undefined
          }
        >
          <button
            type="button"
            className="quick-command-trigger-part quick-command-trigger-run"
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => {
              if (activeCommand) {
                void runCommand(activeCommand);
              }
            }}
            disabled={!activeCommand}
            aria-label={
              activeCommand
                ? t("quickCommands.runCommand", { label: activeCommand.label })
                : t("settings.menu.quickCommands")
            }
          >
            <PlayTriangleIcon />
          </button>
        </Tooltip>
      </div>

      <QuickCommandDialog
        saving={saving}
        open={dialogOpen}
        command={editingCommand ?? createQuickCommandDraft({ type: "repository", repositoryId })}
        onSave={saveCommand}
        onCancel={() => {
          setDialogOpen(false);
          setEditingCommand(null);
        }}
        repositoryId={editingCommand?.scope.repositoryId ?? repositoryId}
      />

      <Modal
        centered
        open={deletingCommand !== null}
        title={t("quickCommands.deleteConfirmTitle")}
        okText={t("common.confirm")}
        cancelText={t("common.cancel")}
        okButtonProps={{ danger: true }}
        onOk={confirmDeleteCommand}
        confirmLoading={saving}
        onCancel={() => setDeletingCommand(null)}
        destroyOnHidden
      >
        {deletingCommand && (
          <p>{t("quickCommands.deleteConfirmContent", { label: deletingCommand.label })}</p>
        )}
      </Modal>
    </>
  );
}
