export const DEFAULT_OPENAI_ASR_BASE_URL = "https://api.openai.com/v1";
export const DEFAULT_OPENAI_ASR_MODEL = "gpt-4o-transcribe";

export const OPENAI_ASR_MODELS = [
  "gpt-4o-transcribe",
  "gpt-4o-mini-transcribe",
] as const;

export type OpenAiAsrModel = (typeof OPENAI_ASR_MODELS)[number];

const OPENAI_ASR_MODEL_SET = new Set<string>(OPENAI_ASR_MODELS);

export function isOpenAiAsrModel(model: string): boolean {
  return OPENAI_ASR_MODEL_SET.has(model.trim());
}

export function normalizeOpenAiBaseUrl(baseUrl?: string | null): string {
  const trimmed = baseUrl?.trim() ?? "";
  return trimmed.replace(/\/+$/, "");
}
