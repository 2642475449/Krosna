import { beforeEach, expect, it, vi } from "vitest";
import { inspectAgentClis, onAgentUpgradeFinished, onAgentUpgradeLog, startAgentUpgrade, cancelAgentUpgrade } from "@/lib/api";
import { handleUpgradeFinished, handleUpgradeLog, upgradeVerificationStatus, useAgentUpgradesStore } from "./agentUpgrades";
import type { AgentCliInfo } from "@/types";
vi.mock("@/lib/api", () => ({ inspectAgentClis: vi.fn(), onAgentUpgradeFinished: vi.fn(), onAgentUpgradeLog: vi.fn(), startAgentUpgrade: vi.fn(), cancelAgentUpgrade: vi.fn() }));
const agent: AgentCliInfo = { id: "codex", name: "Codex", command: "codex", installed: true, version: "codex-cli 0.172.0", executablePath: "C:/npm/codex.cmd", checkedAt: 1, error: null };
beforeEach(() => {
  vi.clearAllMocks();
  useAgentUpgradesStore.setState({ tasks: {}, inspectedAgents: null });
  vi.mocked(onAgentUpgradeLog).mockResolvedValue(() => {});
  vi.mocked(onAgentUpgradeFinished).mockResolvedValue(() => {});
  vi.mocked(startAgentUpgrade).mockResolvedValue({ runId: "run-1" });
});
it("does not report unchanged, missing, unknown or downgraded versions as successful", () => {
  expect(upgradeVerificationStatus("1.2.3", "1.2.3", "1.2.4")).toBe("succeeded_unchanged");
  expect(upgradeVerificationStatus("1.2.3", null, "1.2.4")).toBe("failed");
  expect(upgradeVerificationStatus("1.2.3", "1.2.2", "1.2.4")).toBe("succeeded_unchanged");
  expect(upgradeVerificationStatus("1.2.3", "unknown", "1.2.4")).toBe("succeeded_unchanged");
  expect(upgradeVerificationStatus("v1.2.3", "tool 1.2.4", "1.2.5")).toBe("succeeded");
});
it("buffers early log/finish events and verifies after a fast process completes", async () => {
  vi.mocked(startAgentUpgrade).mockImplementation(async () => {
    handleUpgradeLog({ agentId: "codex", runId: "run-1", stream: "stdout", chunk: "done" });
    void handleUpgradeFinished({ agentId: "codex", runId: "run-1", status: "succeeded", exitCode: 0, error: null });
    return { runId: "run-1" };
  });
  vi.mocked(inspectAgentClis).mockResolvedValue([{ ...agent, version: "codex-cli 0.173.0" }]);
  await useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0");
  await vi.waitFor(() => expect(useAgentUpgradesStore.getState().tasks.codex?.status).toBe("succeeded"));
  expect(useAgentUpgradesStore.getState().tasks.codex?.logs[0].text).toBe("done");
  expect(inspectAgentClis).toHaveBeenCalledWith({ forceRefresh: true });
  expect(useAgentUpgradesStore.getState().inspectedAgents).toHaveLength(1);
  useAgentUpgradesStore.getState().clearInspectedAgents();
  expect(useAgentUpgradesStore.getState().inspectedAgents).toBeNull();
});
it("deduplicates starts and ignores old run events", async () => {
  await Promise.all([useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0"), useAgentUpgradesStore.getState().start(agent, "bun", "0.173.0")]);
  expect(startAgentUpgrade).toHaveBeenCalledTimes(1);
  handleUpgradeLog({ agentId: "codex", runId: "old", stream: "stdout", chunk: "stale" });
  await handleUpgradeFinished({ agentId: "codex", runId: "old", status: "failed", error: "stale", exitCode: 1 });
  expect(useAgentUpgradesStore.getState().tasks.codex?.status).toBe("running");
  expect(useAgentUpgradesStore.getState().tasks.codex?.logs).toEqual([]);
});
it("bounds logs and cancels the current run, permitting a retry", async () => {
  await useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0");
  handleUpgradeLog({ agentId: "codex", runId: "run-1", stream: "stderr", chunk: ("x".repeat(5000) + "\n").repeat(2100) });
  const logs = useAgentUpgradesStore.getState().tasks.codex!.logs;
  expect(logs).toHaveLength(2000);
  expect(logs.every((row) => row.text.length <= 2048)).toBe(true);
  await useAgentUpgradesStore.getState().cancel("codex");
  expect(cancelAgentUpgrade).toHaveBeenCalledWith("codex", "run-1");
  await handleUpgradeFinished({ agentId: "codex", runId: "run-1", status: "cancelled", error: null, exitCode: 1 });
  await useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0");
  expect(startAgentUpgrade).toHaveBeenCalledTimes(2);
});
it("reports unchanged versions and failed verification separately", async () => {
  await useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0");
  vi.mocked(inspectAgentClis).mockResolvedValue([agent]);
  await handleUpgradeFinished({ agentId: "codex", runId: "run-1", status: "succeeded", error: null, exitCode: 0 });
  expect(useAgentUpgradesStore.getState().tasks.codex?.status).toBe("succeeded_unchanged");
  await useAgentUpgradesStore.getState().start(agent, "npm", "0.173.0");
  vi.mocked(inspectAgentClis).mockRejectedValue(new Error("offline"));
  await handleUpgradeFinished({ agentId: "codex", runId: "run-1", status: "succeeded", error: null, exitCode: 0 });
  expect(useAgentUpgradesStore.getState().tasks.codex?.status).toBe("failed");
});
