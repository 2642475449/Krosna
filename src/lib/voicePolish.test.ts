import { expect, it } from "vitest";
import { normalizeVoicePolishStyle, resolveVoicePolishModel, VOICE_POLISH_MODELS, VOICE_POLISH_STYLES } from "./voicePolish";
import { createVoicePolishSlice, type VoicePolishSlice } from "@/store/slices/voicePolish";
import zh from "@/locales/zh-CN.json";
import en from "@/locales/en-US.json";
import ja from "@/locales/ja-JP.json";

it("limits cleanup to DeepSeek presets and defaults retired models to Flash", () => {
  expect(VOICE_POLISH_MODELS).toEqual(["deepseek-flash", "deepseek-v4-pro"]);
  expect(resolveVoicePolishModel(" deepseek-v4-pro ")).toBe("deepseek-v4-pro");
  expect(resolveVoicePolishModel("qwen-plus")).toBe("deepseek-flash");
  expect(resolveVoicePolishModel("mimo-v2.6-flash")).toBe("deepseek-flash");
});

it("only offers the three organization modes", () => {
  let state: VoicePolishSlice = createVoicePolishSlice((partial) => { state = { ...state, ...partial }; });
  expect(VOICE_POLISH_STYLES).toEqual(["continuous", "paragraphs", "structured"]);
  expect(state.voicePolishStyle).toBe("paragraphs");
  expect(normalizeVoicePolishStyle("unknown")).toBe("paragraphs");
  expect(normalizeVoicePolishStyle("custom")).toBe("paragraphs");
  expect(normalizeVoicePolishStyle("faithful")).toBe("continuous");
  expect(normalizeVoicePolishStyle("clear")).toBe("paragraphs");
  expect(normalizeVoicePolishStyle("academic")).toBe("paragraphs");
  expect(normalizeVoicePolishStyle("casual")).toBe("paragraphs");
  state.setVoicePolishStyle("structured");
  expect(state.voicePolishStyle).toBe("structured");
});

it("keeps user instructions independent of model and organization mode", () => {
  let state: VoicePolishSlice = createVoicePolishSlice((partial) => { state = { ...state, ...partial }; });
  expect(state.voicePolishInstructions).toBe("");
  state.setVoicePolishInstructions("中文使用简体。\nDon't translate Japanese: 良い天気。");
  state.setVoicePolishModel("deepseek-v4-pro");
  state.setVoicePolishStyle("structured");
  expect(state.voicePolishInstructions).toBe("中文使用简体。\nDon't translate Japanese: 良い天気。");
  state.setVoicePolishInstructions("");
  expect(state.voicePolishInstructions).toBe("");
});

it("provides the custom prompt label, example and behavior in every UI language", () => {
  for (const locale of [zh, en, ja]) {
    const voice = locale.settings.voiceRecognition;
    expect(voice.polishingInstructionsLabel.trim()).not.toBe("");
    expect(voice.polishingInstructionsPlaceholder.trim()).not.toBe("");
    expect(voice.polishingInstructionsHint.trim()).not.toBe("");
  }
});
