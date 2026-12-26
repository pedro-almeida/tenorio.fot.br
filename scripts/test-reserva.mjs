#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para reserva.html, assets/css/reserva.css e assets/js/reserva.js (privacidade, anti-sobreposição, pré-reserva somente teste e cancelamento).
[EN-GB]: Synthetic acceptance tests for reserva.html, assets/css/reserva.css, and assets/js/reserva.js (privacy, anti-overlap, test-only holds, and cancellation).
[AI-CTX]:
@llm-context: Standalone Node.js test script at scripts/test-reserva.mjs (zero external dependencies).
@llm-invariant: Verifies zero innerHTML, zero window.location.href, zero PII/pricing literals, warm editorial tokens, ?v=20261226-3 stamp, and all 7 gates OFF.
@llm-workflow: Spins up an ephemeral localhost HTTP stub mirroring /api/mistse/* and tests createMistseReservaClient end-to-end.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');

const html = fs.readFileSync(path.join(repoRoot, 'reserva.html'), 'utf8');
const css = fs.readFileSync(path.join(repoRoot, 'assets/css/reserva.css'), 'utf8');
const js = fs.readFileSync(path.join(repoRoot, 'assets/js/reserva.js'), 'utf8');
const envExample = fs.readFileSync(path.join(repoRoot, '.env.example'), 'utf8');
const {
  formatSlotTimeRangePtBr,
  formatFriendlyReservaError,
  createMistseReservaClient
} = require(path.join(repoRoot, 'assets/js/reserva.js'));

const stripHtmlComments = (text) => text.replace(/<!--[\s\S]*?-->/g, '');
const stripJsComments = (text) => text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');

// 1. Mozok headers, brand, tagline, stamp, and safety checks
for (const [name, content] of [['reserva.html', html], ['reserva.css', css], ['reserva.js', js]]) {
  for (const marker of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(marker), `Missing Mozok marker ${marker} in ${name}`);
  }
}
assert.ok(html.includes('Tenório Fotografias'), 'reserva.html must use plural brand Tenório Fotografias');
assert.ok(html.includes('O que o olho esquece, a luz guarda.'), 'reserva.html must include exact tagline');
assert.ok(html.includes('Somente teste'), 'reserva.html must clearly label test-only mode');
assert.ok(html.includes('favicon.svg?v=20261226-3'), 'reserva.html must stamp favicon.svg?v=20261226-3');
assert.ok(html.includes('assets/css/reserva.css?v=20261226-3'), 'reserva.html must stamp reserva.css?v=20261226-3');
assert.ok(html.includes('assets/js/reserva.js?v=20261226-3'), 'reserva.html must stamp reserva.js?v=20261226-3');

assert.ok(!/innerHTML/.test(stripHtmlComments(html)), 'reserva.html must not use innerHTML');
assert.ok(!/innerHTML/.test(stripJsComments(js)), 'reserva.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(js)), 'reserva.js must not assign window.location.href');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost)/.test(stripHtmlComments(html)), 'reserva.html must not load external CDNs');

// Zero PII / pricing literals
const piiPatterns = [
  ['formatted CNPJ', /\b\d{2}\.\d{3}\.\d{3}\/\d{4}-\d{2}\b/],
  ['wa.me phone link', /wa\.me\/(?:c\/)?\d{8,}/],
  ['BR phone digits', /(?<!\d)(?:55\d{10,11}|\(\d{2}\)\s*9?\d{4}-?\d{4})(?!\d)/],
  ['email', /[A-Za-z0-9._%+-]+@[A-Za-z0-9.-]+\.[A-Za-z]{2,}/],
  ['BRL price literal', /R\$\s*\d[\d.]*,\d{2}/]
];
for (const [label, rx] of piiPatterns) {
  assert.ok(!rx.test(html), `reserva.html must not contain ${label}`);
  assert.ok(!rx.test(css), `reserva.css must not contain ${label}`);
  assert.ok(!rx.test(js), `reserva.js must not contain ${label}`);
}

// Warm editorial palette tokens and golden ratio
for (const token of ['#F7F4EF', '#EDE7DD', '#2C1F14', '#594A3E', '#8B5E3C', '#6B462B', '#D6CCC0']) {
  assert.ok(css.includes(token), `reserva.css must use warm token ${token}`);
}
assert.ok(css.includes('61.8fr') && css.includes('38.2fr'), 'reserva.css must use 61.8fr/38.2fr golden-ratio split');
assert.ok(css.includes('prefers-reduced-motion'), 'reserva.css must respect prefers-reduced-motion');
assert.ok(css.includes('overflow-x: clip'), 'reserva.css must prevent horizontal overflow');

// All 7 gate flags OFF
for (const flag of [
  'BOOKING_PUBLIC_ENABLED=false',
  'AUTENTIQUE_ENABLED=false',
  'INFINITEPAY_ENABLED=false',
  'GOOGLE_CALENDAR_ENABLED=false',
  'EXPIRATION_SWEEP_ENABLED=false',
  'DELIVERY_EMAIL_ENABLED=false',
  'CORPORATE_LINKTREE_ENABLED=false'
]) {
  assert.ok(envExample.includes(flag), `.env.example must keep ${flag}`);
}

// 2. Pure helper checks
assert.strictEqual(
  formatSlotTimeRangePtBr('2026-12-28T10:00:00Z', '2026-12-28T11:00:00Z'),
  '10:00 – 11:00'
);
for (const status of [400, 403, 404, 409, 422, 500]) {
  const msg = formatFriendlyReservaError({ status });
  assert.ok(!/HTTP\s*\d{3}/i.test(msg), `friendly error for ${status} must not expose raw HTTP code`);
}

// 3. End-to-end synthetic HTTP stub test for /api/mistse/*
const resources = [
  { resource_id: '00000000-0000-4000-8000-000000000001', name: 'Estúdio Principal', resource_kind: 'studio', description: 'Preview', capacity: 2 }
];
const occupied = new Set(['2026-12-28T09:00:00Z']);
const holds = new Map();

const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  res.setHeader('content-type', 'application/json');
  if (req.method === 'GET' && url.pathname === '/api/mistse/resources') {
    res.end(JSON.stringify(resources));
    return;
  }
  if (req.method === 'GET' && url.pathname === '/api/mistse/slots') {
    const slots = ['09:00:00', '10:00:00', '11:00:00'].map((t, i) => {
      const start = `2026-12-28T${t}Z`;
      const end = `2026-12-28T${String(10 + i).padStart(2, '0')}:00:00Z`;
      return { start_at: start, end_at: end, status: occupied.has(start) ? 'occupied' : 'free' };
    });
    res.end(JSON.stringify({ resource_id: resources[0].resource_id, date: '2026-12-28', slot_minutes: 60, test_only: true, gates_off: true, slots }));
    return;
  }
  if (req.method === 'POST' && url.pathname === '/api/mistse/test-holds') {
    let body = '';
    req.on('data', (c) => { body += c; });
    req.on('end', () => {
      const parsed = JSON.parse(body);
      if (occupied.has(parsed.start_at)) {
        res.statusCode = 409;
        res.end(JSON.stringify({ error: 'conflict' }));
        return;
      }
      const holdId = '00000000-0000-4000-8000-000000000099';
      occupied.add(parsed.start_at);
      holds.set(holdId, parsed.start_at);
      res.statusCode = 201;
      res.end(JSON.stringify({ hold_id: holdId, resource_id: parsed.resource_id, start_at: parsed.start_at, end_at: parsed.end_at, status: 'active', test_only: true, real_booking_confirmed: false, gates_off: true, notice_ptbr: 'Pré-reserva de teste criada.' }));
    });
    return;
  }
  const cancelMatch = /^\/api\/mistse\/test-holds\/([^/]+)\/cancel$/.exec(url.pathname);
  if (req.method === 'POST' && cancelMatch) {
    const start = holds.get(cancelMatch[1]);
    if (!start) {
      res.statusCode = 404;
      res.end(JSON.stringify({ error: 'not found' }));
      return;
    }
    occupied.delete(start);
    holds.delete(cancelMatch[1]);
    res.end(JSON.stringify({ hold_id: cancelMatch[1], status: 'cancelled', test_only: true, real_booking_confirmed: false, gates_off: true }));
    return;
  }
  res.statusCode = 404;
  res.end(JSON.stringify({ error: 'not found' }));
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const { port } = server.address();
try {
  const client = createMistseReservaClient(`http://127.0.0.1:${port}`);
  const list = await client.listResources();
  assert.strictEqual(list.length, 1);

  const day = await client.listDaySlots(list[0].resource_id, '2026-12-28', 60);
  assert.strictEqual(day.test_only, true);
  assert.strictEqual(day.gates_off, true);
  assert.deepStrictEqual(Object.keys(day.slots[0]).sort(), ['end_at', 'start_at', 'status']);
  assert.strictEqual(day.slots[0].status, 'occupied');
  assert.strictEqual(day.slots[1].status, 'free');

  await assert.rejects(
    () => client.createTestHold(list[0].resource_id, '2026-12-28T09:00:00Z', '2026-12-28T10:00:00Z'),
    (err) => err.status === 409
  );

  const hold = await client.createTestHold(list[0].resource_id, '2026-12-28T10:00:00Z', '2026-12-28T11:00:00Z');
  assert.strictEqual(hold.test_only, true);
  assert.strictEqual(hold.real_booking_confirmed, false);
  assert.strictEqual(hold.gates_off, true);

  const afterHold = await client.listDaySlots(list[0].resource_id, '2026-12-28', 60);
  assert.strictEqual(afterHold.slots[1].status, 'occupied');

  const cancelled = await client.cancelTestHold(hold.hold_id);
  assert.strictEqual(cancelled.status, 'cancelled');

  const afterCancel = await client.listDaySlots(list[0].resource_id, '2026-12-28', 60);
  assert.strictEqual(afterCancel.slots[1].status, 'free');
} finally {
  await new Promise((resolve) => server.close(resolve));
}

console.log('OK: reserva.html static safety, warm tokens, 7 gates OFF, privacy-only slots, anti-overlap 409, test hold creation, and cancellation verified.');
