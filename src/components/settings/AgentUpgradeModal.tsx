import { useEffect, useRef, useState } from "react";
import { Button, Modal, Select, Spin, message } from "antd";
import { CopyOutlined, DeleteOutlined } from "@ant-design/icons";
import { useTranslation } from "react-i18next";
import { AgentIcon } from "@/components/AgentIcon";
import { getAgentUpgradePlan } from "@/lib/api";
import { AGENT_DEFINITIONS } from "@/lib/agents";
import { formatShortAgentVersion } from "@/lib/agentSettingsView";
import { useAgentUpgradesStore } from "@/store/slices/agentUpgrades";
import type { AgentCliInfo } from "@/types";
import type { AgentUpgradePlan } from "@/types/agentUpgrade";
import { upgradeStrategyLabel } from "./AgentUpgradeAction";

export interface UpgradeIntent { agent: AgentCliInfo; targetVersion: string | null; strategyId?: string; plan?: AgentUpgradePlan }
export function AgentUpgradeModal({ intent, onClose }: { intent: UpgradeIntent | null; onClose: () => void }) {
  const { t } = useTranslation();
  const [plan, setPlan] = useState<AgentUpgradePlan | null>(null);
  const [strategyId, setStrategyId] = useState("");
  const [planError, setPlanError] = useState<string | null>(null);
  const [follow, setFollow] = useState(true);
  const [cancelling, setCancelling] = useState(false);
  const logRef = useRef<HTMLDivElement>(null);
  const tasks = useAgentUpgradesStore((state) => state.tasks);
  const start = useAgentUpgradesStore((state) => state.start);
  const cancel = useAgentUpgradesStore((state) => state.cancel);
  const clearLogs = useAgentUpgradesStore((state) => state.clearLogs);
  const task = intent ? tasks[intent.agent.id] : undefined;
  const running = task?.status === "running";
  const strategy = plan?.strategies.find((item) => item.id === strategyId);
  useEffect(() => {
    let active = true;
    setPlan(null); setPlanError(null); setStrategyId(""); setFollow(true); setCancelling(false);
    if (!intent) return;
    const load = async () => {
      try {
        const next = intent.plan ?? await getAgentUpgradePlan(intent.agent.id, intent.agent.executablePath);
        if (!active) return;
        const existing = useAgentUpgradesStore.getState().tasks[intent.agent.id];
        const id = intent.strategyId ?? existing?.strategyId ?? next.recommendedStrategyId;
        setPlan(next); setStrategyId(id);
      } catch (error) { if (active) setPlanError(String(error)); }
    };
    void load();
    return () => { active = false; };
  }, [intent]);
  useEffect(() => {
    if (follow && logRef.current) logRef.current.scrollTop = logRef.current.scrollHeight;
  }, [task?.logs, follow]);
  if (!intent) return null;
  const { agent } = intent;
  const name = AGENT_DEFINITIONS[agent.id].displayName;
  const displayVersion = (version: string | null | undefined) => formatShortAgentVersion(version, name) ?? t("settings.agents.unknown");
  const path = task?.executablePath ?? plan?.executablePath ?? agent.executablePath ?? t("settings.agents.notFoundInPath");
  const copy = async (text: string) => {
    try { await navigator.clipboard.writeText(text); message.success(t("settings.agents.upgrade.copied")); }
    catch { message.error(t("settings.agents.upgrade.copyFailed")); }
  };
  const diagnostic = planError ?? (task?.status === "succeeded_unchanged" ? t("settings.agents.upgrade.unchangedHint", { version: displayVersion(task.afterVersion) }) : task?.status === "failed" ? t("settings.agents.upgrade.failedHint", { error: task.error === "verificationFailed" ? t("settings.agents.upgrade.verificationFailed") : task.error ?? "", code: task.exitCode ?? t("settings.agents.unknown") }) : null);
  return <Modal open title={<span className="app-agent-upgrade-title"><AgentIcon agentId={agent.id} size={18} /><span>{t("settings.agents.upgrade.title", { name })}</span></span>} width={500} className="app-agent-upgrade-modal" onCancel={onClose} footer={<div className="app-agent-upgrade-footer">
    {running ? (
      <Button danger loading={cancelling} disabled={!task.runId || task.verifying} onClick={() => {
        setCancelling(true);
        void cancel(agent.id).catch((error) => message.error(t("settings.agents.upgrade.cancelFailed", { error: String(error) }))).finally(() => setCancelling(false));
      }}>{t("settings.agents.upgrade.terminate")}</Button>
    ) : task?.status === "succeeded" && strategyId === task.strategyId ? (
      <Button type="primary" onClick={onClose}>{t("settings.agents.upgrade.done")}</Button>
    ) : (
      <>
        <Button onClick={onClose}>{t("common.close")}</Button>
        <Button type="primary" disabled={!strategy?.available} onClick={() => {
          void start({ ...agent, version: task?.afterVersion ?? agent.version, executablePath: path }, strategyId, intent.targetVersion);
          onClose();
        }}>{t(task ? "settings.agents.upgrade.retry" : "settings.agents.upgrade.start")}</Button>
      </>
    )}
  </div>}>
    <div className="app-agent-upgrade-body">
      <div className="app-agent-upgrade-summary"><code>{displayVersion(task?.fromVersion ?? agent.version)} → {displayVersion(task?.afterVersion ?? intent.targetVersion)}</code><span className={`app-agent-upgrade-status is-${task?.status ?? "idle"}`} role="status">{t(`settings.agents.upgrade.status.${task?.verifying ? "verifying" : task?.status ?? "idle"}`)}</span></div>
      <div className="app-agent-upgrade-environment">
        <div className="app-agent-upgrade-path"><code title={path}>{path}</code><Button type="text" size="small" icon={<CopyOutlined />} aria-label={t("settings.agents.details.copyPath")} onClick={() => void copy(path)} /></div>
        {plan ? <><label className="app-agent-upgrade-select"><span>{t("settings.agents.upgrade.chooseStrategy")}</span><Select aria-label={t("settings.agents.upgrade.chooseStrategy")} value={strategyId} disabled={running} options={plan.strategies.map((s) => ({ value: s.id, label: upgradeStrategyLabel(s, t), disabled: !s.available }))} onChange={setStrategyId} /></label>
          {plan.confidence === "low" && !task && <p className="app-agent-upgrade-hint">{t("settings.agents.upgrade.lowConfidence")}</p>}
          <div className="app-agent-upgrade-command"><code>{strategy?.commandPreview}</code><Button type="text" size="small" icon={<CopyOutlined />} aria-label={t("settings.agents.upgrade.copyCommand")} disabled={!strategy} onClick={() => strategy && void copy(strategy.commandPreview)} /></div></> : !planError && <Spin size="small" />}
      </div>
      <div className="app-agent-upgrade-log-section">
        <div className="app-agent-upgrade-log-tools"><span>{t("settings.agents.upgrade.logs")}</span><div><Button type="text" size="small" icon={<CopyOutlined />} aria-label={t("settings.agents.upgrade.copyLogs")} disabled={!task?.logs.length} onClick={() => void copy(task?.logs.map((l) => l.text).join("\n") ?? "")} /><Button type="text" size="small" icon={<DeleteOutlined />} aria-label={t("settings.agents.upgrade.clearLogs")} disabled={!task?.logs.length} onClick={() => clearLogs(agent.id)} /></div></div>
        <div className="app-agent-upgrade-log-wrap">
          <div ref={logRef} tabIndex={0} role="region" aria-label={t("settings.agents.upgrade.logs")} className={`app-agent-upgrade-logs ${task ? "has-run" : ""}`} onScroll={() => { const el = logRef.current; if (el) setFollow(el.scrollHeight - el.scrollTop - el.clientHeight < 24); }}>
            {task?.logs.length ? task.logs.map((line) => <pre key={line.id} className={`app-agent-upgrade-log-line is-${line.stream}`}>{line.text}</pre>) : <p className="app-agent-upgrade-hint">{t(running ? "settings.agents.upgrade.waitingLogs" : "settings.agents.upgrade.emptyLogs")}</p>}
          </div>
          {!follow && <button type="button" className="app-agent-upgrade-scroll-btn" onClick={() => setFollow(true)}>{t("settings.agents.upgrade.scrollBottom")}</button>}
        </div>
        {task?.finishedAt && <code className="app-agent-upgrade-timing">{t("settings.agents.upgrade.result", { seconds: ((task.finishedAt - task.startedAt) / 1000).toFixed(1), code: task.exitCode ?? t("settings.agents.unknown") })}</code>}
      </div>
      {diagnostic && <div role="alert" className={`app-agent-upgrade-diagnostic ${task?.status === "succeeded_unchanged" ? "is-warning" : ""}`}>{diagnostic}</div>}
    </div>
  </Modal>;
}
