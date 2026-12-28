#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para a interface isolada do Svitlo (svitlo.html e assets/js/svitlo.js).
[EN-GB]: Synthetic acceptance tests for the standalone isolated Svitlo UI (svitlo.html and assets/js/svitlo.js).
[AI-CTX]:
@llm-context: Standalone Node.js acceptance test script at scripts/test-svitlo-ui.mjs (zero external npm dependencies).
@llm-invariant: Verifies Mozok headers, zero innerHTML/window.location.href/shared-SSO calls, unchecked AI/cloud consent default, verifiable citation formatting, and isolated /api/svitlo/... client contract.
@llm-workflow: Validates static security/isolation invariants and tests createSvitloClient against an ephemeral localhost stub.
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

const html = fs.readFileSync(path.join(repoRoot, 'svitlo.html'), 'utf8');
const js = fs.readFileSync(path.join(repoRoot, 'assets/js/svitlo.js'), 'utf8');
const ui = require(path.join(repoRoot, 'assets/js/svitlo.js'));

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
for (const [name, content] of [['svitlo.html', html], ['assets/js/svitlo.js', js]]) {
  assert.ok(content.includes('[PT-BR]:'), `${name} must include [PT-BR] Mozok header`);
  assert.ok(content.includes('[EN-GB]:'), `${name} must include [EN-GB] Mozok header`);
  assert.ok(content.includes('[AI-CTX]:'), `${name} must include [AI-CTX] Mozok header`);
}

// 2. Static security, Mriya2 isolation, and unchecked consent checks
assert.ok(!/innerHTML/.test(stripHtmlComments(html)), 'svitlo.html must not use innerHTML');
assert.ok(!/innerHTML/.test(stripJsComments(js)), 'svitlo.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(js)), 'svitlo.js must not use window.location.href');
assert.ok(!/\/api\/v1\/auth/.test(stripJsComments(js)), 'svitlo.js must not use shared /api/v1/auth');
assert.ok(!/assets\/img\/portfolio\//.test(html), 'svitlo.html must not reference real client photos');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost)/.test(stripHtmlComments(html)), 'svitlo.html must not load external CDNs');
assert.ok(
  !/id="svl-source-ai-consent"[^>]*checked/i.test(stripHtmlComments(html)),
  'AI/cloud consent checkbox must default to unchecked'
);
assert.ok(
  !/id="svl-dialog-use-ai"[^>]*checked/i.test(stripHtmlComments(html)),
  'Diálogo AI/cloud toggle must default to unchecked'
);

const requiredIds = [
  'svl-login-form',
  'svl-workspace',
  'svl-acervo',
  'svl-dialogo',
  'svl-bancada',
  'svl-source-form',
  'svl-dialog-form',
  'svl-note-form',
  'svl-card-form',
  'svl-quiz-form',
  'svl-audio-form'
];
for (const id of requiredIds) {
  assert.ok(html.includes(`id="${id}"`), `svitlo.html must define #${id}`);
}

// 3. Pure helper validation
assert.throws(
  () => ui.buildSourcePayload({ title: '  ', reference: 'synthetic://1', content: 'abc' }),
  /título/
);
const defaultSource = ui.buildSourcePayload({
  title: 'Fonte Sintética',
  sourceKind: 'pdf_extract',
  origin: 'author_original',
  reference: 'synthetic://doc/01',
  content: '[p.1] Conteúdo sintético.'
});
assert.equal(defaultSource.ai_cloud_consent_explicit, false);
assert.equal(defaultSource.consent_scope, 'local_synthesis_allowed');
assert.equal(defaultSource.contains_personal_data, false);

const citLine = ui.formatCitationLine({
  source_title: 'Manual Rust',
  chunk_index: 2,
  page_number: 4,
  content_hash: 'abcdef1234567890abcdef1234567890'
});
assert.ok(citLine.includes('Manual Rust'));
assert.ok(citLine.includes('chunk #2'));
assert.ok(citLine.includes('p. 4'));
assert.ok(citLine.includes('abcdef123456'));

const tsLine = ui.formatCitationLine({
  source_title: 'Áudio FSRS',
  chunk_index: 1,
  timestamp_ms: 65000,
  content_hash: '11223344556677889900'
});
assert.ok(tsLine.includes('01:05'));

// 4. End-to-end HTTP client contract against ephemeral localhost stub
const server = http.createServer((req, res) => {
  let raw = '';
  req.on('data', (chunk) => { raw += chunk; });
  req.on('end', () => {
    const body = raw ? JSON.parse(raw) : null;
    if (req.url === '/api/svitlo/notebooks/nb-1/dialog' && req.method === 'POST') {
      assert.equal(req.headers['x-requested-with'], 'svitlo-ui');
      if (body && body.use_ai_cloud) {
        res.writeHead(403, { 'Content-Type': 'application/json' });
        res.end(JSON.stringify({ error: 'AI provider adapter is OFF by default' }));
        return;
      }
      res.writeHead(201, { 'Content-Type': 'application/json' });
      res.end(JSON.stringify({
        turn_id: '00000000-0000-0000-0000-000000000001',
        notebook_id: 'nb-1',
        question: body.question,
        answer: 'Resposta local ancorada.',
        citations: [{
          source_title: 'Manual Rust',
          chunk_index: 0,
          page_number: 1,
          content_hash: 'a'.repeat(64)
        }],
        uses_external_ai: false
      }));
      return;
    }
    res.writeHead(404, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ error: 'not found' }));
  });
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
try {
  const { port } = server.address();
  const client = ui.createSvitloClient({ apiBase: `http://127.0.0.1:${port}` });
  const localTurn = await client.askDialog('nb-1', { question: 'O que é MVCC?', use_ai_cloud: false });
  assert.equal(localTurn.uses_external_ai, false);
  assert.equal(localTurn.citations.length, 1);

  await assert.rejects(
    () => client.askDialog('nb-1', { question: 'Usar nuvem', use_ai_cloud: true }),
    (err) => err.status === 403
  );
} finally {
  server.close();
}

console.log('PASS: svitlo UI acceptance tests (Mozok, isolation, unchecked consent, citations, AI OFF by default)');
