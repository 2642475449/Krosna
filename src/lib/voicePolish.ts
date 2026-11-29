export type VoicePolishStyle = "continuous" | "paragraphs" | "structured";

export const VOICE_POLISH_STYLES: readonly VoicePolishStyle[] = ["continuous", "paragraphs", "structured"];

export function normalizeVoicePolishStyle(style: string | undefined): VoicePolishStyle {
  if (style === "faithful") return "continuous";
  return VOICE_POLISH_STYLES.find((option) => option === style) ?? "paragraphs";
}

export interface VoicePolishConfig {
  model: string;
  apiKey: string;
  style: VoicePolishStyle;
  instructions?: string;
}

export const VOICE_POLISH_MODELS: readonly string[] = ["deepseek-flash", "deepseek-v4-pro"];

export function resolveVoicePolishModel(configuredModel: string): string {
  const requested = configuredModel.trim();
  return VOICE_POLISH_MODELS.includes(requested) ? requested : VOICE_POLISH_MODELS[0];
}
