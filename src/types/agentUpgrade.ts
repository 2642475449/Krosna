import type { AiAgentId } from "./index";

export type InstallSourceKind = "native" | "npm" | "pnpm" | "bun" | "volta" | "scoop" | "winget" | "homebrew" | "unknown";
export interface AgentUpgradeStrategy {
  id: string;
  sourceKind: InstallSourceKind;
  commandPreview: string;
  matched: boolean;
  available: boolean;
  runner: string;
}
export interface AgentUpgradePlan {
  detectedSource: InstallSourceKind;
  confidence: "high" | "low";
  recommendedStrategyId: string;
  executablePath: string;
  strategies: AgentUpgradeStrategy[];
}
export interface AgentUpgradeLogEvent {
  runId: string;
  agentId: AiAgentId;
  stream: "stdout" | "stderr" | "system";
  chunk: string;
}
export interface AgentUpgradeFinishedEvent {
  runId: string;
  agentId: AiAgentId;
  status: "succeeded" | "failed" | "cancelled";
  exitCode: number | null;
  error: string | null;
}
