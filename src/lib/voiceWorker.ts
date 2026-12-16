import { emit, emitTo } from "@tauri-apps/api/event";
import i18n from "@/i18n";
import { configureNativeVoice, controlNativeVoice } from "./api";
import { getAsrLanguageContext, type AsrLanguage } from "./asrLanguage";
import { getAsrTransport, isLiveAsrModel } from "./asrRuntime";
import type { DashScopeRegion } from "./dashscopeAsr";
import type { MimoAuthMode } from "./mimoAsr";
import { resolveVoicePolishModel, type VoicePolishConfig } from "./voicePolish";
import { chromeColor } from "./workspaceColor";

export type VoiceWorkerAction = "press" | "release" | "toggle" | "cancel";

export interface VoiceWorkerConfigPayload {
  apiKey: string;
  authMode: MimoAuthMode;
  model: string;
  region?: DashScopeRegion;
  baseUrl?: string;
  language: AsrLanguage;
  polishEnabled: boolean;
  polishModel: string;
  polishApiKey: VoicePolishConfig["apiKey"];
  polishStyle: VoicePolishConfig["style"];
  polishInstructions: string;
  shortcut: string;
  inputTarget: "terminal" | "system";
}

function nativeVoiceEnabled() {
  return typeof window !== "undefined" && "__KROSNA_GPUI__" in window;
}

export function controlVoiceWorker(action: VoiceWorkerAction) {
  return nativeVoiceEnabled()
    ? controlNativeVoice(action)
    : emit("voice-worker-control", { action });
}

export function requestVoicePhase(label: string) {
  return nativeVoiceEnabled()
    ? controlNativeVoice("sync")
    : emitTo("voice-worker", "voice-worker-phase-request", label);
}

const LABELS = [
  "startupTimeout", "transcribing", "compactTranscribing", "errorTooltip",
  "permissionDenied", "noMicrophone", "noApiKey", "notSupported", "networkError",
  "timeout", "emptyAudio", "systemInputFailed", "inputFocusChanged", "inputUnconfirmed",
] as const;

export function nativeVoiceSettings(
  settings: VoiceWorkerConfigPayload,
  style: Pick<CSSStyleDeclaration, "getPropertyValue">,
  reducedMotion: boolean,
) {
  const color = (token: string) => {
    const value = chromeColor(style.getPropertyValue("--cs-" + token));
    if (value === undefined) throw new Error("Invalid voice theme token " + token);
    return value;
  };
  const { model, language } = settings;
  return {
    apiKey: settings.apiKey,
    authMode: settings.authMode,
    model,
    region: settings.region ?? "beijing",
    baseUrl: settings.baseUrl ?? "",
    transport: isLiveAsrModel(model) ? "live" as const : getAsrTransport(model),
    languageContext: getAsrLanguageContext(language) ?? null,
    polishEnabled: settings.polishEnabled,
    polishModel: resolveVoicePolishModel(settings.polishModel),
    polishApiKey: settings.polishApiKey,
    polishStyle: settings.polishStyle,
    polishInstructions: settings.polishInstructions,
    inputTarget: settings.inputTarget,
    labels: Object.fromEntries(LABELS.map((key) => [key, i18n.t("settings.voice." + key)])),
    theme: {
      background: color("bg-card-solid"), border: color("border-card"),
      foreground: color("text-primary"), error: color("error"), primary: color("primary"),
      reducedMotion,
    },
  };
}

export type NativeVoiceSettings = ReturnType<typeof nativeVoiceSettings>;

export function configureVoiceWorker(settings: VoiceWorkerConfigPayload) {
  if (!nativeVoiceEnabled()) {
    void emit("voice-worker-config", settings).catch(() => undefined);
    return;
  }
  // 预览版只把设置定向交给进程内的 Rust 服务，不向其他项目广播密钥。
  const root = document.documentElement;
  const motion = window.matchMedia("(prefers-reduced-motion: reduce)");
  const sync = () => {
    void configureNativeVoice(nativeVoiceSettings(settings, getComputedStyle(root), motion.matches))
      .catch(() => console.warn("Native voice configuration failed"));
  };
  sync();
  const observer = new MutationObserver(sync);
  observer.observe(root, { attributes: true, attributeFilter: ["data-theme", "lang"] });
  motion.addEventListener("change", sync);
  return () => {
    observer.disconnect();
    motion.removeEventListener("change", sync);
  };
}
