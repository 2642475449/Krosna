import { create } from "zustand";
import { cancelAgentUpgrade, inspectAgentClis, onAgentUpgradeFinished, onAgentUpgradeLog, startAgentUpgrade } from "@/lib/api";
import { compareAgentVersion } from "@/lib/agentVersions";
import type { AgentCliInfo, AiAgentId } from "@/types";
import type { AgentUpgradeFinishedEvent, AgentUpgradeLogEvent } from "@/types/agentUpgrade";

export type UpgradeStatus = "idle" | "running" | "succeeded" | "succeeded_unchanged" | "failed" | "cancelled";
export interface UpgradeTask {
  status: UpgradeStatus;
  runId: string | null;
  strategyId: string;
  fromVersion: string | null;
  toVersion: string | null;
  afterVersion: string | null;
  executablePath: string | null;
  logs: Array<{ id: number; stream: AgentUpgradeLogEvent["stream"]; text: string }>;
  exitCode: number | null;
  error: string | null;
  verifying: boolean;
  startedAt: number;
  finishedAt: number | null;
}
interface UpgradeState {
  tasks: Partial<Record<AiAgentId, UpgradeTask>>;
  inspectedAgents: AgentCliInfo[] | null;
  start: (agent: AgentCliInfo, strategyId: string, toVersion: string | null) => Promise<void>;
  cancel: (agentId: AiAgentId) => Promise<void>;
  clearLogs: (agentId: AiAgentId) => void;
  clearInspectedAgents: () => void;
}
let listeners: Promise<void> | null = null;
const pending = new Map<AiAgentId, Array<AgentUpgradeLogEvent | AgentUpgradeFinishedEvent>>();
let logId = 0;

export function upgradeVerificationStatus(from: string | null, after: string | null, target: string | null): UpgradeStatus {
  if (!after) return "failed";
  if (from && compareAgentVersion(from, after) === "updateAvailable") return "succeeded";
  if (target && ["upToDate", "ahead"].includes(compareAgentVersion(after, target))) return "succeeded";
  return "succeeded_unchanged";
}
function updateTask(agentId: AiAgentId, runId: string, update: Partial<UpgradeTask>) {
  useAgentUpgradesStore.setState((state) => {
    const task = state.tasks[agentId];
    return task?.runId === runId ? { tasks: { ...state.tasks, [agentId]: { ...task, ...update } } } : state;
  });
}
function buffer(event: AgentUpgradeLogEvent | AgentUpgradeFinishedEvent): boolean {
  const queue = pending.get(event.agentId);
  if (!queue) return false;
  queue.push(event);
  if (queue.length > 256) queue.splice(0, queue.length - 256);
  return true;
}
export function handleUpgradeLog(event: AgentUpgradeLogEvent) {
  if (buffer(event)) return;
  const task = useAgentUpgradesStore.getState().tasks[event.agentId];
  if (!task || task.runId !== event.runId || task.status !== "running") return;
  // Bound both row count and individual chunks (including installers that never emit newlines).
  const rows: UpgradeTask["logs"] = [];
  for (const line of event.chunk.split("\n")) {
    for (let offset = 0; offset < line.length; offset += 2048) rows.push({ id: ++logId, stream: event.stream, text: line.slice(offset, offset + 2048) });
  }
  updateTask(event.agentId, event.runId, { logs: [...task.logs, ...rows].slice(-2000) });
}
export async function handleUpgradeFinished(event: AgentUpgradeFinishedEvent) {
  if (buffer(event)) return;
  const task = useAgentUpgradesStore.getState().tasks[event.agentId];
  if (!task || task.runId !== event.runId || task.status !== "running" || task.verifying) return;
  if (event.status !== "succeeded") {
    updateTask(event.agentId, event.runId, { status: event.status, exitCode: event.exitCode, error: event.error, finishedAt: Date.now() });
    return;
  }
  updateTask(event.agentId, event.runId, { verifying: true, exitCode: event.exitCode });
  try {
    const agents = await inspectAgentClis({ forceRefresh: true });
    const after = agents.find((agent) => agent.id === event.agentId);
    const status = upgradeVerificationStatus(task.fromVersion, after?.version ?? null, task.toVersion);
    updateTask(event.agentId, event.runId, { status, afterVersion: after?.version ?? null, executablePath: after?.executablePath ?? task.executablePath, verifying: false, finishedAt: Date.now(), error: status === "failed" ? (after?.error ?? "verificationFailed") : null });
    useAgentUpgradesStore.setState({ inspectedAgents: agents });
  } catch (error) {
    updateTask(event.agentId, event.runId, { status: "failed", verifying: false, error: String(error), finishedAt: Date.now() });
  }
}
async function ensureListeners() {
  if (!listeners) listeners = (async () => {
    const unlistenLog = await onAgentUpgradeLog(handleUpgradeLog);
    try { await onAgentUpgradeFinished((event) => { void handleUpgradeFinished(event); }); }
    catch (error) { unlistenLog(); throw error; }
  })().catch((error) => { listeners = null; throw error; });
  return listeners;
}
export const useAgentUpgradesStore = create<UpgradeState>((set, get) => ({
  tasks: {},
  inspectedAgents: null,
  start: async (agent, strategyId, toVersion) => {
    if (get().tasks[agent.id]?.status === "running") return;
    const task: UpgradeTask = { status: "running", runId: null, strategyId, fromVersion: agent.version, toVersion, afterVersion: null, executablePath: agent.executablePath, logs: [], exitCode: null, error: null, verifying: false, startedAt: Date.now(), finishedAt: null };
    set((state) => ({ tasks: { ...state.tasks, [agent.id]: task } }));
    pending.set(agent.id, []);
    try {
      await ensureListeners();
      const { runId } = await startAgentUpgrade(agent.id, strategyId);
      set((state) => ({ tasks: { ...state.tasks, [agent.id]: { ...state.tasks[agent.id]!, runId } } }));
      const queued = pending.get(agent.id) ?? [];
      pending.delete(agent.id);
      for (const event of queued) {
        if ("chunk" in event) handleUpgradeLog(event);
        else void handleUpgradeFinished(event);
      }
    } catch (error) {
      pending.delete(agent.id);
      set((state) => ({ tasks: { ...state.tasks, [agent.id]: { ...state.tasks[agent.id]!, status: "failed", error: String(error), finishedAt: Date.now() } } }));
    }
  },
  cancel: async (agentId) => {
    const task = get().tasks[agentId];
    if (task?.runId && task.status === "running" && !task.verifying) await cancelAgentUpgrade(agentId, task.runId);
  },
  clearLogs: (agentId) => set((state) => {
    const task = state.tasks[agentId];
    return task ? { tasks: { ...state.tasks, [agentId]: { ...task, logs: [] } } } : state;
  }),
  clearInspectedAgents: () => set({ inspectedAgents: null }),
}));
