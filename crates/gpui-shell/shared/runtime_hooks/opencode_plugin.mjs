import { createHmac } from 'node:crypto';
import { createRequire } from 'node:module';
const requireRuntime = createRequire(import.meta.url);
let lastState = 'completed';
let lastEventType = 'assistant_complete';
let eventSequence = 0;
const stable = (value) => {
  if (value === null || typeof value !== 'object') return JSON.stringify(value);
  if (Array.isArray(value)) return `[${value.map(stable).join(',')}]`;
  return `{${Object.keys(value).sort().map((key) => `${JSON.stringify(key)}:${stable(value[key])}`).join(',')}}`;
};
const firstString = (...values) => values.find((value) => typeof value === 'string' && value.length > 0) || '';
const safeId = (value) => /^[a-zA-Z0-9._:-]{1,256}$/.test(value) ? value : undefined;
function digest(value) {
  const token = process.env.KROSNA_INGEST_TOKEN;
  return token ? createHmac('sha256', token).update(stable(value)).digest('hex') : '';
}
function correlation({ sessionID, callID, tool, args, permissionID } = {}) {
  const actorFingerprint = digest({ agent: 'opencode', sessionID: firstString(sessionID) });
  const permissionFingerprint = permissionID ? digest({ agent: 'opencode', permissionID }) : '';
  const toolFingerprint = tool ? digest({ agent: 'opencode', tool, args: args ?? {} }) : '';
  return {
    ...(safeId(firstString(callID)) ? { toolUseId: safeId(firstString(callID)) } : {}),
    ...(toolFingerprint ? { toolFingerprint } : {}),
    ...(permissionFingerprint ? { permissionFingerprint } : {}),
    ...(actorFingerprint ? { actorFingerprint } : {}),
    hasExplicitActor: Boolean(firstString(sessionID)),
  };
}
async function post(state, eventType, safePayload = {}) {
  const port = process.env.KROSNA_INGEST_PORT;
  const token = process.env.KROSNA_INGEST_TOKEN;
  const sessionId = process.env.KROSNA_SESSION_ID;
  if (!port || !token || !sessionId) return;
  const createdAt = Date.now();
  eventSequence += 1;
  try {
    await fetch(`http://127.0.0.1:${port}/internal/session-events`, {
      method: 'POST',
      headers: { 'content-type': 'application/json', 'x-krosna-token': token },
      body: JSON.stringify({ agent: 'opencode', state, event_type: eventType, event_id: `opencode:${sessionId}:${eventType}:${createdAt}:${eventSequence}`, session_id: sessionId, project_path: process.env.KROSNA_PROJECT_PATH || process.cwd(), source: 'opencode', created_at: createdAt, payload: safePayload }),
      signal: AbortSignal.timeout(1200),
    });
  } catch {}
}
async function setState(state, eventType, safePayload = {}, force = false) {
  if (!force && lastState === state && lastEventType === eventType) return;
  lastState = state;
  lastEventType = eventType;
  await post(state, eventType, safePayload);
}
export const KrosnaStatusPlugin = async () => ({
  'experimental.chat.system.transform': async (_input, output) => {
    if (!process.env.KROSNA_RUNTIME_HELPER) return;
    try {
      const context = await requireRuntime(process.env.KROSNA_RUNTIME_HELPER).getContext({ includeOutput: false });
      if (context && Array.isArray(output.system)) {
        if (output.system.length) output.system[0] += `\n\n${context.text}`;
        else output.system.push(context.text);
      }
    } catch {}
  },
  event: async ({ event }) => {
    if (!event?.type) return;
    const properties = event.properties || {};
    const sessionID = firstString(properties.sessionID, properties.sessionId);
    if (event.type === 'permission.asked' || event.type === 'permission.updated') {
      const permissionID = firstString(properties.id, properties.permissionID, properties.permissionId, properties.requestID, properties.requestId);
      const callID = firstString(properties.callID, properties.callId);
      return setState('waiting', 'permission_request', correlation({ sessionID, callID, permissionID }), true);
    }
    if (event.type === 'permission.replied') {
      const permissionID = firstString(properties.permissionID, properties.permissionId, properties.id, properties.requestID, properties.requestId);
      return setState('running', 'permission_replied', correlation({ sessionID, permissionID }), true);
    }
    if (event.type === 'question.asked') return setState('waiting', 'waiting_input', correlation({ sessionID }), true);
    if (event.type === 'question.replied' || event.type === 'question.rejected') return setState('running', 'working', correlation({ sessionID }), true);
    if (event.type === 'session.error') return setState('error', 'process_error', correlation({ sessionID }));
    if (event.type === 'session.idle') return setState('completed', 'assistant_complete', correlation({ sessionID }));
    if (event.type === 'session.status') {
      const type = properties.status?.type ?? event.status?.type;
      if (type === 'busy' || type === 'retry') return setState('running', 'working', correlation({ sessionID }));
      if (type === 'idle') return setState('completed', 'assistant_complete', correlation({ sessionID }));
    }
  },
  'tool.execute.before': async (input, output) => {
    const sessionID = firstString(input?.sessionID, input?.sessionId);
    const callID = firstString(input?.callID, input?.callId);
    const tool = firstString(input?.tool);
    await setState('running', 'pre_tool_use', correlation({ sessionID, callID, tool, args: output?.args }), true);
  },
  'tool.execute.after': async (input) => {
    const sessionID = firstString(input?.sessionID, input?.sessionId);
    const callID = firstString(input?.callID, input?.callId);
    const tool = firstString(input?.tool);
    await setState('running', 'post_tool_use', correlation({ sessionID, callID, tool, args: input?.args }), true);
  },
});
