import { onWorkspaceTerminalsPresented, syncWorkspaceTerminals } from "./api";
import { TERMINAL_FRAME, workspaceTerminals, type TerminalFrame, type TerminalSource } from "./workspaceTerminal";
import { workspaceViewport } from "./workspaceViewport";

const selector = "[data-gpui-terminal]";

export function connectWorkspaceTerminals(shell: HTMLElement, signal: AbortSignal, measure = (scale: number) => workspaceViewport(scale)) {
  let available = false;
  let generation = 0;
  let pending = 0;
  let sending = false;
  let queued = false;
  let last = "";
  let timeout = 0;
  let retry = 0;
  let blocked = true;
  let popups: DOMRect[] = [];
  let requested = new Map<TerminalSource, { since: number; rect: string }>();
  const schedule = () => {
    if (signal.aborted || !available || pending || retry) return;
    if (sending) { queued = true; return; }
    pending = requestAnimationFrame(draw);
  };
  const sizes = new ResizeObserver(schedule);
  const observed = new Set<HTMLElement>();
  const release = () => {
    clearTimeout(timeout);
    timeout = 0;
    for (const source of requested.keys()) source.present(false);
    requested.clear();
    last = "";
  };
  const clear = () => {
    release();
    void syncWorkspaceTerminals({ width: 1, height: 1, grids: [], generation: ++generation }).catch(() => {});
  };
  function fail() {
    if (signal.aborted || retry) return;
    clear();
    retry = window.setTimeout(() => { retry = 0; schedule(); }, 1000);
  }
  function draw() {
    pending = 0;
    if (signal.aborted) return;
    const scale = devicePixelRatio;
    const { width, height, right, bottom } = measure(scale);
    const grids: TerminalFrame["grids"] = [];
    const next: typeof requested = new Map();
    for (const host of observed) {
      if (!host.isConnected || !host.matches(selector)) {
        sizes.unobserve(host);
        observed.delete(host);
      }
    }
    if (!blocked && width && height && !document.hidden) {
      for (const host of shell.querySelectorAll<HTMLElement>(selector)) {
        const source = workspaceTerminals.get(host);
        if (!source) continue;
        if (!observed.has(host)) { sizes.observe(host); observed.add(host); }
        const box = host.getBoundingClientRect();
        if (!box.width || !box.height || popups.some((p) => p.width && p.height &&
          box.left < p.right && box.right > p.left && box.top < p.bottom && box.bottom > p.top)) continue;
        try {
          const grid = source.read(scale);
          if (!grid) continue;
          const rect = grid.rect.join(",");
          const previous = requested.get(source);
          next.set(source, previous?.rect === rect ? previous : { since: generation + 1, rect });
          grids.push(grid);
        } catch {
          // 不能让一个已经销毁的终端阻止其他分屏或原渲染器恢复。
          source.present(false);
        }
      }
    }
    if (!grids.length && !requested.size) return;
    const voice = shell.querySelector<HTMLElement>("[data-voice-trigger]")?.getBoundingClientRect();
    const frame: TerminalFrame = { width: width || 1, height: height || 1, grids, generation: 0 };
    if (voice?.width && voice.height && voice.left >= 0 && voice.top >= 0 &&
        voice.bottom <= bottom && voice.right <= right) {
      const x = Math.round(voice.left * scale);
      const y = Math.round(voice.top * scale);
      frame.voice = [x, y, Math.round(voice.right * scale) - x, Math.round(voice.bottom * scale) - y];
    }
    const key = JSON.stringify(frame);
    if (last === key && next.size === requested.size && [...next.keys()].every((source) => requested.has(source))) return;
    for (const [source, entry] of requested) {
      if (next.get(source) !== entry) source.present(false);
    }
    last = key;
    requested = next;
    frame.generation = ++generation;
    if (!requested.size) { clearTimeout(timeout); timeout = 0; }
    else if (!timeout) timeout = window.setTimeout(fail, 1800);
    sending = true;
    void syncWorkspaceTerminals(frame).then((mounted) => {
      if (!mounted && generation === frame.generation) fail();
    }).catch(fail).finally(() => {
      sending = false;
      if (queued) { queued = false; schedule(); }
    });
  }

  void onWorkspaceTerminalsPresented((id) => {
    if (signal.aborted || id > generation) return;
    // 连续输出时无需等待最新内容帧，但首帧必须属于当前实例和当前几何。
    for (const [source, entry] of requested) {
      if (id >= entry.since) source.present(true);
    }
    clearTimeout(timeout);
    timeout = id < generation && requested.size ? window.setTimeout(fail, 1800) : 0;
  }).then((off) => {
    if (signal.aborted) { off(); return; }
    available = true;
    signal.addEventListener("abort", off, { once: true });
    schedule();
  }).catch(() => release());

  window.addEventListener(TERMINAL_FRAME, schedule, { signal });
  for (const event of ["resize", "focus", "blur"]) window.addEventListener(event, schedule, { signal });
  document.addEventListener("scroll", schedule, { capture: true, signal });
  signal.addEventListener("abort", () => {
    clearTimeout(retry);
    cancelAnimationFrame(pending);
    sizes.disconnect();
    if (requested.size) clear();
  }, { once: true });
  return (hidden: boolean, overlays: DOMRect[]) => {
    blocked = hidden;
    popups = overlays;
    schedule();
  };
}
