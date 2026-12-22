#!/usr/bin/env node
const fs = require('fs');
const http = require('http');
const os = require('os');
const path = require('path');
const { spawnSync } = require('child_process');

let inputData = '';
try {
  inputData = fs.readFileSync(0, 'utf8');
} catch {}

let input = {};
try {
  input = inputData ? JSON.parse(inputData) : {};
} catch {}

function readSettings(filePath) {
  try {
    return JSON.parse(fs.readFileSync(filePath, 'utf8'));
  } catch {
    return null;
  }
}

function resolveOriginalStatusLine() {
  const projectDir = input?.workspace?.project_dir;
  const candidates = [path.join(process.env.CLAUDE_CONFIG_DIR || path.join(os.homedir(), '.claude'), 'settings.json')];
  if (process.env.KROSNA_GPUI_QUOTA !== '1' && typeof projectDir === 'string' && projectDir.length > 0) {
    candidates.push(
      path.join(projectDir, '.claude', 'settings.json'),
      path.join(projectDir, '.claude', 'settings.local.json'),
    );
  }

  let resolved = null;
  for (const candidate of candidates) {
    const settings = readSettings(candidate);
    if (settings && Object.prototype.hasOwnProperty.call(settings, 'statusLine')) {
      resolved = settings.statusLine;
    }
  }
  return resolved;
}

function normalizeWindow(window) {
  if (!window || window.used_percentage == null || !Number.isFinite(Number(window.used_percentage))) return null;
  const resetsAt = Number(window.resets_at);
  return {
    usedPercent: Number(window.used_percentage),
    resetsAt: Number.isFinite(resetsAt) && resetsAt > 0 ? resetsAt : null,
  };
}

function reportRateLimits() {
  // GPUI 只在私有的临时目录中保存当前进程的额度数字。
  if (process.env.KROSNA_GPUI_QUOTA === '1') {
    const rateLimits = {};
    for (const [key, value] of Object.entries(input?.rate_limits || {}).slice(0, 64)) {
      if (!/^(five_hour|seven_day(?:_[a-z0-9_]{1,40})?|extra_usage|spend_limit)$/.test(key)) continue;
      const used = value?.used_percentage ?? value?.utilization;
      if (typeof used !== 'number' || !Number.isFinite(used)) continue;
      rateLimits[key] = {used_percentage: used};
      if (Number.isFinite(value?.resets_at)) rateLimits[key].resets_at = value.resets_at;
    }
    const target = path.join(__dirname, 'quota.json');
    const tmp = target + '.' + process.pid;
    try {
      fs.writeFileSync(tmp, JSON.stringify({rateLimits, updatedAt: Date.now()}), {mode: 0o600});
      fs.renameSync(tmp, target);
    } catch { try { fs.unlinkSync(tmp); } catch {} }
    return;
  }
  const sessionId = process.env.KROSNA_SESSION_ID || '';
  const port = Number(process.env.KROSNA_INGEST_PORT);
  const token = process.env.KROSNA_INGEST_TOKEN || '';
  if (!sessionId || !Number.isFinite(port) || port <= 0 || !token) return;

  const body = JSON.stringify({
    sessionId,
    fiveHour: normalizeWindow(input?.rate_limits?.five_hour),
    sevenDay: normalizeWindow(input?.rate_limits?.seven_day),
    // Forward only quota fields, never arbitrary status-line/session contents.
    rateLimits: Object.fromEntries(Object.entries(input?.rate_limits || {}).slice(0, 64).map(([key, value]) => [key, {
      used_percentage: value?.used_percentage,
      utilization: value?.utilization,
      resets_at: value?.resets_at,
      window_minutes: value?.window_minutes,
      used_usd: value?.used_usd,
      limit_usd: value?.limit_usd,
      period: value?.period,
    }])),
    updatedAt: Date.now(),
  });
  const request = http.request({
    hostname: '127.0.0.1',
    port,
    path: '/internal/claude-rate-limits',
    method: 'POST',
    headers: {
      'Content-Type': 'application/json',
      'Content-Length': Buffer.byteLength(body),
      'X-KROSNA-TOKEN': token,
    },
    timeout: 1200,
  });
  request.on('error', () => {});
  request.on('timeout', () => request.destroy());
  request.end(body);
}

function renderOriginalStatusLine() {
  const original = resolveOriginalStatusLine();
  const command = original && original.type === 'command' && typeof original.command === 'string'
    ? original.command.trim()
    : '';
  if (!command || command.includes('krosna-statusline.cjs')) return;

  const result = spawnSync(command, {
    input: inputData,
    encoding: 'utf8',
    shell: true,
    windowsHide: true,
    timeout: 5000,
    maxBuffer: 1024 * 1024,
  });
  if (typeof result.stdout === 'string' && result.stdout.length > 0) {
    process.stdout.write(result.stdout);
  }
}

reportRateLimits();
renderOriginalStatusLine();
