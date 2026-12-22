---
name: krosna-ui-interactions
description: Debug Krosna GPUI native or React/Tauri interactions involving overlay transitions, project switching, focus, dismissal, or asynchronous clicks. Use when an action fires but the next surface fails to appear.
---

# Krosna UI Interactions

Choose the implementation from the active binary and call site. For krosna-native follow the GPUI section. In hybrid mode identify which surface owns the interaction.

## GPUI native

- Trace the trigger, active overlay and destination in crates/gpui-shell/src/native/. Check the owning entity, render branch and focus handle. Update related state together and notify the entity that renders the destination.
- Use crate::ui backdrops and shells. Check whether the opening click also dismisses the new surface, whether an old backdrop still intercepts input, and whether the parent clips the popup.
- For asynchronous transitions retain the intended project or session identity and reject stale results. Surface errors and release pending state on all completion paths.
- In pnpm preview:gpui-native verify opening, cancellation, focus return, Esc, outside clicks and repeat activation where supported. For project switching check the relevant running-session and window choices.

## React and Tauri WebView only

Build overlay transitions as explicit React state, especially in the custom title bar.

### Overlay transition rules

1. Keep the destination overlay mounted in a stable component tree.
2. Represent the pending action as state, such as `pendingProjectPath`.
3. Close the source Popover/Dropdown first, then set the pending state that opens the destination Modal.
4. Prefer a controlled `<Modal open={...}>` over static `Modal.confirm()` when the Modal is triggered from another overlay's callback.
5. Do not keep the source overlay open while awaiting the complete destination workflow.
6. Do not depend on two nested `requestAnimationFrame` calls for correctness in a Tauri WebView. Use state transitions; use a zero-delay timer only when a render boundary is necessary.

### Async action rules

- Separate selection from execution. A list click should record intent; Modal buttons should execute it.
- Avoid preflight IPC when the final command can resolve the same condition idempotently. Extra IPC adds a silent failure or stall point before feedback appears.
- Surface every awaited failure with a message or diagnostic log. Never allow an awaited call before visible feedback to fail silently.
- Keep duplicate-window detection and focus behavior in the final Tauri command so frontend and backend state cannot race.

### Session state semantics

- Treat `session.active` as PTY/process availability only. It means the terminal is alive and accepts input; it does not mean an agent turn is executing.
- Treat only `status === "starting"` or `status === "running"` as a running agent turn.
- Treat `waiting` and `completed` as idle even when `active === true`.
- Centralize activity checks in `isSessionTurnRunning()` instead of repeating compound conditions in UI components.
- Phrase warnings according to the state actually measured: running turns, live terminals, unread activity, and unsaved files are different concepts.

### Validation

Type checking and production builds do not validate overlay lifecycle behavior. For overlay-to-overlay changes:

1. Verify the source overlay closes.
2. Verify the destination overlay renders in the packaged Tauri application.
3. Test cancel, current-window, new-window, remembered preference, running-turn warning, idle live PTY, and already-open target behavior.
4. Fully restart the installed application after Rust or bundled frontend changes.

Read [references/project-switcher-incident.md](references/project-switcher-incident.md) when diagnosing a click that closes a menu but produces no next UI.
