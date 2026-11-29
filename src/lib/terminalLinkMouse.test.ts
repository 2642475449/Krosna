import type { Terminal } from "@xterm/xterm";
import { describe, expect, it } from "vitest";
import { installTerminalLinkMouseSuppression } from "./terminalLinkMouse";

function fixture(initial = false) {
  const window = new EventTarget();
  const document = Object.assign(new EventTarget(), { defaultView: window });
  let link = false;
  const element = Object.assign(new EventTarget(), {
    ownerDocument: document,
    classList: { contains: () => link },
    querySelector: () => ({ classList: { contains: () => link }, contains: (target: unknown) => target === element }),
  });
  const options = { mouseEventsRequireAlt: initial };
  const dispose = installTerminalLinkMouseSuppression({ element, options } as unknown as Pick<Terminal, "element" | "options">);
  const down = (properties: Record<string, unknown> = {}) => {
    const event = new Event("mousedown");
    Object.assign(event, { button: 0, altKey: false }, properties);
    element.dispatchEvent(event);
  };
  return { window, document, options, dispose, down, hover: (value = true) => { link = value; } };
}

describe("terminal link mouse suppression", () => {
  it("lets ordinary TUI clicks through and suppresses both halves of a link click", async () => {
    const f = fixture();
    f.down();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.hover();
    f.down();
    expect(f.options.mouseEventsRequireAlt).toBe(true);
    f.document.dispatchEvent(new Event("mouseup"));
    expect(f.options.mouseEventsRequireAlt).toBe(true);
    await Promise.resolve();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.hover(false);
    f.down();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.dispose();
  });

  it("preserves Alt bypass and non-left clicks over links", () => {
    const f = fixture();
    f.hover();
    f.down({ altKey: true });
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.down({ button: 2 });
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.dispose();
  });

  it("restores on blur, missing mouseup, and disposal", () => {
    const f = fixture();
    f.hover();
    f.down();
    f.window.dispatchEvent(new Event("blur"));
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.down();
    f.hover(false);
    f.down();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.hover();
    f.down();
    f.dispose();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    f.down();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
  });

  it("preserves an existing gate and ignores stale queued restores", async () => {
    const f = fixture(true);
    f.hover();
    f.down();
    f.document.dispatchEvent(new Event("mouseup"));
    f.dispose();
    f.options.mouseEventsRequireAlt = false;
    await Promise.resolve();
    expect(f.options.mouseEventsRequireAlt).toBe(false);
    const g = fixture(true);
    g.hover();
    g.down();
    g.document.dispatchEvent(new Event("mouseup"));
    await Promise.resolve();
    expect(g.options.mouseEventsRequireAlt).toBe(true);
    g.dispose();
  });
});
