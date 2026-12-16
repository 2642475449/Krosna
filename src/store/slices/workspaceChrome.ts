import { create } from "zustand";
import type { WorkspaceControl, WorkspaceControls } from "@/lib/api";

interface WorkspaceChromeState {
  inputs: string[];
  lists: string[];
  setLists: (ids: string[], pending?: boolean, inputs?: string[]) => void;
  title: boolean;
  rail: boolean;
  pet: boolean;
  tooltip: WorkspaceControl | null;
  setPresented: (controls: WorkspaceControls | null, pending?: boolean) => void;
  setTooltip: (control: WorkspaceControl | null) => void;
}

// 每个工作区独立，绝不持久化上一次进程的原生绘制状态。
export const useWorkspaceChromeStore = create<WorkspaceChromeState>((set) => ({
  title: false, rail: false, pet: false, tooltip: null, lists: [], inputs: [],
  setLists: (ids, pending = false, targets = []) => set((state) => {
    const lists = pending ? state.lists.filter((id) => ids.includes(id)) : ids;
    const inputs = pending ? state.inputs.filter((id) => targets.includes(id)) : targets;
    if (state.lists.length === lists.length && state.lists.every((id, i) => id === lists[i]) &&
        state.inputs.length === inputs.length && state.inputs.every((id, i) => id === inputs[i])) return state;
    return { lists, inputs };
  }),
  setPresented: (controls, pending = false) => set((state) => {
    // 等待新帧确认时只撤下失效的区域，其余控件不重新挂载网页图标。
    const title = controls?.maximized !== undefined && (!pending || state.title);
    const rail = !!controls?.rail && (!pending || state.rail);
    const pet = !!controls?.pet && (!pending || state.pet);
    const tooltip = (state.tooltip === "pet" ? pet : rail) ? state.tooltip : null;
    if (state.title === title && state.rail === rail && state.pet === pet && state.tooltip === tooltip) return state;
    return { title, rail, pet, tooltip };
  }),
  setTooltip: (tooltip) => set((state) => state.tooltip === tooltip ? state : { tooltip }),
}));
