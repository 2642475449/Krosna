import {
  resolveVoicePolishModel,
  normalizeVoicePolishStyle,
  type VoicePolishConfig,
} from "@/lib/voicePolish";

export interface VoicePolishSlice {
  voicePolishEnabled: boolean;
  voicePolishModel: string;
  voicePolishApiKey: string;
  voicePolishStyle: VoicePolishConfig["style"];
  voicePolishInstructions: string;
  setVoicePolishInstructions: (instructions: string) => void;
  setVoicePolishApiKey: (key: string) => void;
  setVoicePolishEnabled: (enabled: boolean) => void;
  setVoicePolishModel: (model: string) => void;
  setVoicePolishStyle: (style: VoicePolishConfig["style"]) => void;
}

export function createVoicePolishSlice(
  set: (partial: Partial<VoicePolishSlice>) => void,
): VoicePolishSlice {
  return {
    voicePolishEnabled: true,
    voicePolishModel: resolveVoicePolishModel(""),
    voicePolishApiKey: "",
    voicePolishStyle: "paragraphs",
    voicePolishInstructions: "",
    setVoicePolishInstructions: (instructions) => set({ voicePolishInstructions: instructions }),
    setVoicePolishApiKey: (key) => set({ voicePolishApiKey: key }),
    setVoicePolishEnabled: (enabled) => set({ voicePolishEnabled: enabled }),
    setVoicePolishStyle: (style) => set({ voicePolishStyle: normalizeVoicePolishStyle(style) }),
    setVoicePolishModel: (model) => set({ voicePolishModel: resolveVoicePolishModel(model) }),
  };
}
