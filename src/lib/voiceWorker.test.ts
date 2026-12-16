import { afterEach, beforeEach, expect, it, vi } from "vitest";
import { emit, emitTo } from "@tauri-apps/api/event";
import { configureNativeVoice, controlNativeVoice } from "./api";
import { configureVoiceWorker, controlVoiceWorker, nativeVoiceSettings, requestVoicePhase, type VoiceWorkerConfigPayload } from "./voiceWorker";

vi.mock("@tauri-apps/api/event", () => ({
  emit: vi.fn().mockResolvedValue(undefined),
  emitTo: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("./api", () => ({
  configureNativeVoice: vi.fn().mockResolvedValue(undefined),
  controlNativeVoice: vi.fn().mockResolvedValue(undefined),
}));
vi.mock("@/i18n", () => ({ default: { t: (key: string) => key } }));

const settings: VoiceWorkerConfigPayload = {
  apiKey: "test", authMode: "token-plan", model: "mimo-v2.5-asr", language: "zh",
  polishEnabled: false, polishModel: "", polishApiKey: "", polishStyle: "continuous",
  polishInstructions: "", inputTarget: "system", shortcut: "Ctrl+Shift+V",
};
const style = { getPropertyValue: (name: string) => name === "--cs-error" ? "#f00" : "#123456" };
beforeEach(() => { vi.clearAllMocks(); });
afterEach(() => { vi.unstubAllGlobals(); });

it("常规窗口保留语音事件和补发请求", async () => {
  configureVoiceWorker(settings);
  await controlVoiceWorker("press");
  await requestVoicePhase("project:12");
  expect(emit).toHaveBeenCalledWith("voice-worker-config", settings);
  expect(emit).toHaveBeenCalledWith("voice-worker-control", { action: "press" });
  expect(emitTo).toHaveBeenCalledWith("voice-worker", "voice-worker-phase-request", "project:12");
  expect(controlNativeVoice).not.toHaveBeenCalled();
  expect(configureNativeVoice).not.toHaveBeenCalled();
});

it("GPUI 的按键、状态补发及配置通过原生命令，清理主题监听器", async () => {
  const disconnect = vi.fn();
  const motion = { matches: true, addEventListener: vi.fn(), removeEventListener: vi.fn() };
  vi.stubGlobal("window", { __KROSNA_GPUI__: true, matchMedia: () => motion });
  vi.stubGlobal("getComputedStyle", () => style);
  vi.stubGlobal("document", { documentElement: {} });
  vi.stubGlobal("MutationObserver", class { observe = vi.fn(); disconnect = disconnect; });
  const dispose = configureVoiceWorker(settings);
  for (const action of ["press", "release", "toggle", "cancel"] as const) await controlVoiceWorker(action);
  await requestVoicePhase("main");
  expect(vi.mocked(controlNativeVoice).mock.calls.flat()).toEqual(["press", "release", "toggle", "cancel", "sync"]);
  expect(configureNativeVoice).toHaveBeenCalledWith(expect.objectContaining({
    theme: expect.objectContaining({ background: 0x123456, error: 0xff0000, reducedMotion: true }),
    labels: expect.objectContaining({ emptyAudio: "settings.voice.emptyAudio" }),
  }));
  expect(emit).not.toHaveBeenCalled();
  expect(emitTo).not.toHaveBeenCalled();
  dispose?.();
  expect(disconnect).toHaveBeenCalledOnce();
  expect(motion.removeEventListener).toHaveBeenCalledOnce();
});

it.each([
  ["mimo-v2.5-asr", "native-proxy"], ["qwen3-asr-flash", "dashscope"],
  ["gpt-4o-transcribe", "openai"], ["fun-asr-realtime", "live"],
])("复用模型和语种映射 %s", (model, transport) => {
  const native = nativeVoiceSettings({ ...settings, model }, style, false);
  expect(native.transport).toBe(transport);
  expect(native.languageContext).toContain("简体中文");
  expect(native.polishModel).toBe("deepseek-flash");
});
