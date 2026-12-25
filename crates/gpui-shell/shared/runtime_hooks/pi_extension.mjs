// Krosna managed Pi status extension
import http from 'node:http';
import { createRequire } from 'node:module';
const requireRuntime = createRequire(import.meta.url);
let sequence = 0;
let outcome = 'completed';
let turnInFlight = false;

function post(state, eventType, ctx) {
  const port = Number(process.env.KROSNA_INGEST_PORT);
  const token = process.env.KROSNA_INGEST_TOKEN;
  const sessionId = process.env.KROSNA_SESSION_ID;
  if (!port || !token || !sessionId) return Promise.resolve();
  const createdAt = Date.now();
  sequence += 1;
  let providerSessionId;
  try {
    providerSessionId = ctx?.sessionManager?.getSessionId?.();
  } catch {}
  const body = JSON.stringify({
    agent: 'pi', state, event_type: eventType,
    event_id: `pi:${sessionId}:${eventType}:${createdAt}:${sequence}`,
    session_id: sessionId,
    project_path: process.env.KROSNA_PROJECT_PATH || process.cwd(),
    ...(providerSessionId ? { provider_session_id: providerSessionId } : {}),
    source: 'pi', created_at: createdAt,
  });
  return new Promise((resolve) => {
    try {
      const req = http.request({
        hostname: '127.0.0.1',
        port,
        path: '/internal/session-events',
        method: 'POST',
        headers: {
          'content-type': 'application/json',
          'content-length': Buffer.byteLength(body),
          'x-krosna-token': token,
        },
        timeout: 1200,
      }, (res) => {
        res.resume();
        resolve();
      });
      req.on('error', () => resolve());
      req.on('timeout', () => { req.destroy(); resolve(); });
      req.end(body);
    } catch {
      resolve();
    }
  });
}

export default function (pi) {
  pi.on('before_agent_start', async (event) => {
    if (!process.env.KROSNA_RUNTIME_HELPER || event.messageType === 'custom') return;
    try {
      const context = await requireRuntime(process.env.KROSNA_RUNTIME_HELPER).getContext({ prompt: event.prompt });
      if (!context) return;
      let systemPrompt;
      if (event.systemPromptOptions) {
        const guidelines = event.systemPromptOptions.promptGuidelines ??= [];
        if (Array.isArray(guidelines) && !guidelines.includes(context.guidance)) guidelines.push(context.guidance);
      } else if (typeof event.systemPrompt === 'string') {
        systemPrompt = `${event.systemPrompt}\n\n${context.guidance}`;
      }
      return {
        ...(systemPrompt ? { systemPrompt } : {}),
        message: { customType: 'krosna-runtime-context', content: context.text, display: false },
      };
    } catch {}
  });
  pi.on('agent_start', async (_event, ctx) => {
    turnInFlight = true;
    outcome = 'completed';
    await post('running', 'working', ctx);
  });
  pi.on('agent_before_settle', (event) => {
    if (event && typeof event.outcome === 'string') outcome = event.outcome;
  });
  pi.on('agent_settled', async (event, ctx) => {
    turnInFlight = false;
    if (event?.aborted === true) outcome = 'aborted';
    if (outcome === 'error') await post('error', 'process_error', ctx);
    else if (outcome === 'aborted') await post('waiting', 'agent_aborted', ctx);
    else await post('completed', 'assistant_complete', ctx);
  });
  pi.on('ui_prompt_start', async (_event, ctx) => {
    if (!turnInFlight) return;
    await post('waiting', 'waiting_input', ctx);
  });
  pi.on('ui_prompt_end', async (_event, ctx) => {
    if (!turnInFlight) return;
    await post('running', 'working', ctx);
  });
}
