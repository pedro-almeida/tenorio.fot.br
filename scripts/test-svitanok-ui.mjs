#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para a interface mínima do operador Svitanok (svitanok.html e assets/js/svitanok.js).
[EN-GB]: Synthetic acceptance tests for the minimal Svitanok operator UI (svitanok.html and assets/js/svitanok.js).
[AI-CTX]:
@llm-context: Standalone Node.js acceptance test script at scripts/test-svitanok-ui.mjs (zero external npm dependencies).
@llm-invariant: Verifies Mozok headers, zero innerHTML/window.location.href/AI/SSO calls, isolated /api/svitanok/* client headers (X-Requested-With, Idempotency-Key), and batch payload validation.
@llm-workflow: Validates static safety constraints and runs createSvitanokClient against an ephemeral localhost stub.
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

const html = fs.readFileSync(path.join(repoRoot, 'svitanok.html'), 'utf8');
const js = fs.readFileSync(path.join(repoRoot, 'assets/js/svitanok.js'), 'utf8');
const ui = require(path.join(repoRoot, 'assets/js/svitanok.js'));

const stripHtmlComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/<!--[\s\S]*?-->/g, '');
  } while (next !== prev);
  return next;
};
const stripJsComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  } while (next !== prev);
  return next;
};

// 1. Mozok trilingual headers
for (const [name, content] of [['svitanok.html', html], ['assets/js/svitanok.js', js]]) {
  assert.ok(content.includes('[PT-BR]:'), `${name} must include [PT-BR] Mozok header`);
  assert.ok(content.includes('[EN-GB]:'), `${name} must include [EN-GB] Mozok header`);
  assert.ok(content.includes('[AI-CTX]:'), `${name} must include [AI-CTX] Mozok header`);
}

// 2. Static security & Mriya2 isolation checks
assert.ok(!/innerHTML/.test(stripHtmlComments(html)), 'svitanok.html must not use innerHTML');
assert.ok(!/innerHTML/.test(stripJsComments(js)), 'svitanok.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(js)), 'svitanok.js must not use window.location.href');
assert.ok(!/\/api\/v1\/auth/.test(stripJsComments(js)), 'svitanok.js must not use shared /api/v1/auth');
assert.ok(!/\/ai\//.test(stripJsComments(js)), 'svitanok.js must not call /ai/ endpoints');
assert.ok(!/assets\/img\/portfolio\//.test(html), 'svitanok.html must not reference real client photos');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost)/.test(stripHtmlComments(html)), 'svitanok.html must not load external CDNs');

const requiredIds = [
  'svt-login-form',
  'svt-workspace',
  'svt-jobs-list',
  'svt-create-job-form',
  'svt-delivery-form',
  'svt-warranty-form',
  'svt-batch-form',
  'svt-batches-list'
];
for (const id of requiredIds) {
  assert.ok(html.includes(`id="${id}"`), `svitanok.html must define #${id}`);
}

// 3. Pure helper validation
assert.throws(
  () => ui.buildBatchRequestPayload({ action: 'transition_state', jobIds: [], idempotencyKey: 'syn-1' }),
  /Selecione ao menos um trabalho/
);
assert.throws(
  () => ui.buildBatchRequestPayload({ action: 'open_warranty_claim', jobIds: ['syn-1'], idempotencyKey: 'syn-2', note: '' }),
  /motivo sintético/
);
const built = ui.buildBatchRequestPayload({
  action: 'update_delivery',
  jobIds: ['00000000-0000-0000-0000-000000000001'],
  idempotencyKey: 'syn-lote-test-01',
  deliveryStatus: 'ready',
  note: 'Pacote sintético conferido'
});
assert.equal(built.idempotency_key, 'syn-lote-test-01');
assert.equal(built.delivery_status, 'ready');
assert.ok(ui.formatBatchSummary({
  idempotency_key: 'syn-lote-test-01',
  idempotent_replay: true,
  succeeded_count: 1,
  total_count: 1,
  failed_count: 0
}).includes('replay idempotente'));

// 4. End-to-end HTTP client contract against ephemeral localhost stub
const seenBatches = new Map();
const server = http.createServer((req, res) => {
  let raw = '';
  req.on('data', (chunk) => { raw += chunk; });
  req.on('end', () => {
    const body = raw ? JSON.parse(raw) : null;
    if (req.url === '/api/svitanok/batches' && req.method === 'POST') {
      assert.equal(req.headers['x-requested-with'], 'svitanok-ui');
      const key = req.headers['idempotency-key'];
      assert.ok(key, 'Idempotency-Key header must be sent');
      if (seenBatches.has(key)) {
        const cached = Object.assign({}, seenBatches.get(key), { idempotent_replay: true });
        res.writeHead(200, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify(cached));
        return;
      }
      const created = {
        batch_id: '00000000-0000-0000-0000-000000000099',
        idempotency_key: key,
        action: body.action,
        total_count: body.job_ids.length,
        succeeded_count: body.job_ids.length,
        failed_count: 0,
        idempotent_replay: false,
        results: []
      };
      seenBatches.set(key, created);
      res.writeHead(201, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify(created));
      return;
    }
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'not found' }));
  });
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
try {
  const { port } = server.address();
  const client = ui.createSvitanokClient(`http://127.0.0.1:${port}`);
  const first = await client.executeBatch(built);
  assert.equal(first.status, 201);
  assert.equal(first.data.idempotent_replay, false);

  const second = await client.executeBatch(built);
  assert.equal(second.status, 200);
  assert.equal(second.data.idempotent_replay, true);
  assert.equal(second.data.batch_id, first.data.batch_id);
} finally {
  await new Promise((resolve) => server.close(resolve));
}

console.log('OK: Svitanok operator UI static safety, Mozok headers, Mriya2 isolation, and idempotent batch client verified.');
