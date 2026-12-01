import { useRef, useState } from "react";
import {
  ArrowUpOutlined,
  CloseCircleOutlined,
  DownOutlined,
  ExclamationCircleOutlined,
  LoadingOutlined,
  StopOutlined,
} from "@ant-design/icons";
import { Dropdown, message } from "antd";
import { useTranslation } from "react-i18next";
import { getAgentUpgradePlan } from "@/lib/api";
import type { AgentCliInfo } from "@/types";
import type { AgentUpgradePlan, AgentUpgradeStrategy } from "@/types/agentUpgrade";
import { useAgentUpgradesStore } from "@/store/slices/agentUpgrades";

export function upgradeStrategyLabel(strategy: AgentUpgradeStrategy, t: (key: string) => string): string {
  return `${t(`settings.agents.upgrade.strategies.${strategy.id}`)}${strategy.matched ? ` · ${t("settings.agents.upgrade.matched")}` : ""}${!strategy.available ? ` · ${t("settings.agents.upgrade.unavailable")}: ${strategy.runner}` : ""}`;
}
export function AgentUpgradeAction({ agent, targetVersion, updatable, starting, onQuickUpgrade, onOpen, onMenuOpen }: {
  agent: AgentCliInfo;
  targetVersion: string | null;
  updatable: boolean;
  starting: boolean;
  onQuickUpgrade: () => void;
  onOpen: (strategyId?: string, plan?: AgentUpgradePlan) => void;
  onMenuOpen: () => void;
}) {
  const { t } = useTranslation();
  const task = useAgentUpgradesStore((state) => state.tasks[agent.id]);
  const startUpgrade = useAgentUpgradesStore((state) => state.start);
  const [plan, setPlan] = useState<AgentUpgradePlan | null>(null);
  const [open, setOpen] = useState(false);
  const [loading, setLoading] = useState(false);
  const requestSeq = useRef(0);
  if (task?.status === "running" || starting) {
    return (
      <button
        type="button"
        className="app-agent-upgrade-state"
        disabled={starting && task?.status !== "running"}
        title={t("settings.agents.upgrade.viewLogs")}
        onClick={() => onOpen()}
      >
        <LoadingOutlined />
        <span>{t("settings.agents.upgrade.running")}</span>
      </button>
    );
  }
  if (task && (task.status === "failed" || task.status === "succeeded_unchanged" || task.status === "cancelled")) {
    const labelKey = task.status === "failed"
      ? "settings.agents.upgrade.rowFailed"
      : task.status === "succeeded_unchanged"
        ? "settings.agents.upgrade.rowUnchanged"
        : "settings.agents.upgrade.rowCancelled";
    const icon = task.status === "failed"
      ? <CloseCircleOutlined />
      : task.status === "succeeded_unchanged"
        ? <ExclamationCircleOutlined />
        : <StopOutlined />;
    const statusLabel = t(labelKey);
    return (
      <button
        type="button"
        className={`app-agent-upgrade-state is-${task.status}`}
        title={t("settings.agents.upgrade.viewLogs")}
        aria-label={`${statusLabel} · ${t("settings.agents.upgrade.viewLogs")}`}
        onClick={() => onOpen()}
      >
        {icon}
        <span>{statusLabel}</span>
      </button>
    );
  }
  if (!updatable) return null;
  return <div className="app-agent-upgrade-split">
    <button type="button" className="app-agent-upgrade-trigger" onClick={onQuickUpgrade}><ArrowUpOutlined /><span>{t("settings.agents.upgrade.upgrade")}</span></button>
    <Dropdown open={open} onOpenChange={(next) => {
      setOpen(next);
      if (!next) { requestSeq.current++; return; }
      onMenuOpen(); setLoading(true);
      const seq = ++requestSeq.current;
      void getAgentUpgradePlan(agent.id, agent.executablePath).then((result) => { if (seq === requestSeq.current) setPlan(result); }).catch((error) => { if (seq === requestSeq.current) { setOpen(false); message.error(t("settings.agents.upgrade.planFailed", { error: String(error) })); } }).finally(() => { if (seq === requestSeq.current) setLoading(false); });
    }} trigger={["click"]} getPopupContainer={() => document.body} menu={{ items: loading || !plan ? [{ key: "loading", label: t("settings.agents.upgrade.loading"), disabled: true }] : plan.strategies.map((strategy) => ({ key: strategy.id, label: upgradeStrategyLabel(strategy, t), disabled: !strategy.available })), onClick: ({ key }) => { setOpen(false); requestSeq.current++; void startUpgrade(agent, key, targetVersion); } }}>
      <button type="button" className="app-agent-upgrade-menu-trigger" aria-label={t("settings.agents.upgrade.chooseStrategy")} aria-expanded={open}><DownOutlined /></button>
    </Dropdown>
  </div>;
}
