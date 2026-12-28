#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para a interface galeria.html e o cliente API compatível com Zorya Photo (selections.json).
[EN-GB]: Synthetic acceptance tests for galeria.html and the Zorya Photo (selections.json) compatible client API.
[AI-CTX]:
@llm-context: Standalone Node.js acceptance test script at scripts/test-client-gallery.mjs (zero external npm dependencies).
@llm-invariant: Verifies synthetic-only fixtures, explicit empty/loading/error states, zero innerHTML/window.location.href, and disabled-by-default AI gate.
@llm-workflow: Spins up an ephemeral localhost HTTP stub mirroring the Rust backend contract and tests createApiClient end-to-end.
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

const galleryHtml = fs.readFileSync(path.join(repoRoot, 'galeria.html'), 'utf8');
const galleryJs = fs.readFileSync(path.join(repoRoot, 'assets/js/client-gallery.js'), 'utf8');
const {
  CONSERVATIVE_RETOUCH_NOTE,
  GALLERY_TOKEN_HEADER,
  SYNTHETIC_GALLERY_FIXTURE,
  buildGalleryItemAlt,
  parseGalleryLinkParams,
  formatGalleryAuthError,
  createApiClient,
  createGalleryStore
} = require(path.join(repoRoot, 'assets/js/client-gallery.js'));

// 1. Static safety checks on galeria.html and client-gallery.js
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

assert.ok(!/innerHTML/.test(stripHtmlComments(galleryHtml)), 'galeria.html must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripHtmlComments(galleryHtml)), 'galeria.html must not use window.location.href');
assert.ok(!/innerHTML/.test(stripJsComments(galleryJs)), 'client-gallery.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(galleryJs)), 'client-gallery.js must not use window.location.href');
assert.ok(!/localStorage|sessionStorage/.test(stripJsComments(galleryJs)), 'client-gallery.js must not persist tokens in web storage');
assert.ok(!/assets\/img\/portfolio\//.test(galleryHtml), 'galeria.html must not reference real client portfolio photos');

for (const stateId of [
  'gallery-loading',
  'gallery-error',
  'gallery-empty',
  'ai-gate-toggle',
  'ai-gate-panel',
  'client-token-form',
  'client-token-input',
  'token-error',
  'gallery-lightbox',
  'btn-download-json'
]) {
  assert.ok(galleryHtml.includes(`id="${stateId}"`), `galeria.html must define #${stateId}`);
}
assert.ok(galleryHtml.includes('assets/css/studio-tokens.css'), 'galeria.html must load studio-tokens.css');
assert.ok(galleryJs.includes("setAttribute('role', 'img')") && galleryJs.includes("setAttribute('aria-label', buildGalleryItemAlt(item))"), 'client-gallery.js must attach role="img" and buildGalleryItemAlt aria-label to frames');

assert.strictEqual(buildGalleryItemAlt({ item_id: 'i1', filename: 'f1.webp', alt: 'Texto alternativo da plataforma' }), 'Texto alternativo da plataforma');
assert.strictEqual(buildGalleryItemAlt({ item_id: 'i2', filename: 'f2.webp', alt_text: 'Descrição alt_text' }), 'Descrição alt_text');
assert.strictEqual(buildGalleryItemAlt({ item_id: 'i3', filename: 'SYN_0003.webp', label: 'Quadro sintético 03' }), 'Quadro sintético 03 — arquivo SYN_0003.webp (código i3)');
assert.strictEqual(buildGalleryItemAlt({ item_id: 'i4', filename: 'SYN_0004.webp' }), 'Item da galeria — arquivo SYN_0004.webp (código i4)');

assert.strictEqual(GALLERY_TOKEN_HEADER, 'X-Gallery-Token');
assert.deepStrictEqual(parseGalleryLinkParams('?gallery=syn-g-1&token=syn-tok-1'), {
  galleryId: 'syn-g-1',
  token: 'syn-tok-1'
});
assert.ok(formatGalleryAuthError({ status: 401 }, true).includes('expirado'));
assert.ok(formatGalleryAuthError({ status: 403 }, true).includes('não autoriza'));

// 2. Pure state store transitions and conservative retouch defaults
const store = createGalleryStore();
assert.strictEqual(store.getState().status, 'empty');
assert.strictEqual(store.getState().aiGateEnabled, false);
assert.strictEqual(store.getState().conservativeRetouch, true);

store.setLoading();
assert.strictEqual(store.getState().status, 'loading');

store.setError('Falha simulada');
assert.strictEqual(store.getState().status, 'error');
assert.strictEqual(store.getState().errorMessage, 'Falha simulada');

store.setGallery(SYNTHETIC_GALLERY_FIXTURE);
assert.strictEqual(store.getState().status, 'ready');
assert.deepStrictEqual(store.getCounts(), { selected: 0, limit: 2, extra: 0 });

assert.strictEqual(store.toggleItem('syn-item-001'), true);
assert.strictEqual(store.toggleItem('syn-item-002'), true);
assert.strictEqual(store.toggleItem('syn-item-003'), true);
assert.deepStrictEqual(store.getCounts(), { selected: 3, limit: 2, extra: 1 });

assert.strictEqual(store.toggleItem('syn-item-002'), false);
assert.deepStrictEqual(store.getCounts(), { selected: 2, limit: 2, extra: 0 });

const payload = store.buildSelectionPayload('syn-client-01', 'teste');
assert.deepStrictEqual(payload.selected_ids, ['syn-item-001', 'syn-item-003']);
assert.ok(payload.notes.includes(CONSERVATIVE_RETOUCH_NOTE), 'Conservative retouch note must be included by default');
assert.ok(payload.notes.includes('teste'));

// 3. End-to-end API client test against local HTTP stub matching Rust backend contract
const galleries = new Map();
const selectionsByGallery = new Map();
const seenUrls = [];

const server = http.createServer((req, res) => {
  seenUrls.push(req.url);
  const url = new URL(req.url, 'http://127.0.0.1');
  const sendJson = (status, body) => {
    res.writeHead(status, { 'content-type': 'application/json' });
    res.end(JSON.stringify(body));
  };

  let rawBody = '';
  req.on('data', (chunk) => {
    rawBody += chunk;
  });
  req.on('end', () => {
    if (req.method === 'GET' && url.pathname === '/health') {
      return sendJson(200, { status: 'ok', ai_enabled: false });
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/galleries') {
      const body = JSON.parse(rawBody);
      const record = {
        ...body,
        created_at: '2026-12-20T00:00:00Z',
        updated_at: '2026-12-20T00:00:00Z'
      };
      galleries.set(record.gallery_id, record);
      return sendJson(201, record);
    }
    const tokenHeader = req.headers['x-gallery-token'];
    const galleryMatch = url.pathname.match(/^\/api\/v1\/galleries\/([^/]+)$/);
    if (req.method === 'GET' && galleryMatch) {
      const id = decodeURIComponent(galleryMatch[1]);
      if (tokenHeader === 'syn-expired') return sendJson(401, { error: 'invalid or expired gallery token' });
      if (tokenHeader === 'syn-valid-demo' && id !== SYNTHETIC_GALLERY_FIXTURE.gallery_id) {
        return sendJson(403, { error: 'gallery token is not authorized for this gallery' });
      }
      const g = galleries.get(id);
      return g ? sendJson(200, g) : sendJson(404, { error: 'gallery not found' });
    }
    const selJsonMatch = url.pathname.match(/^\/api\/v1\/galleries\/([^/]+)\/selections\.json$/);
    if (req.method === 'GET' && selJsonMatch) {
      const id = decodeURIComponent(selJsonMatch[1]);
      const g = galleries.get(id);
      if (!g) return sendJson(404, { error: 'gallery not found' });
      const history = selectionsByGallery.get(id) || [];
      return sendJson(200, {
        schema_version: '1.0',
        gallery_id: g.gallery_id,
        title: g.title,
        package_limit: g.package_limit,
        latest_selection: history[0] || null,
        history
      });
    }
    const selPostMatch = url.pathname.match(/^\/api\/v1\/galleries\/([^/]+)\/selections$/);
    if (req.method === 'POST' && selPostMatch) {
      const id = decodeURIComponent(selPostMatch[1]);
      const g = galleries.get(id);
      if (!g) return sendJson(404, { error: 'gallery not found' });
      const body = JSON.parse(rawBody);
      const uniqueIds = Array.from(new Set(body.selected_ids || []));
      const record = {
        selection_id: '00000000-0000-4000-8000-000000000001',
        gallery_id: id,
        client_ref: body.client_ref,
        selected_ids: uniqueIds,
        selected_count: uniqueIds.length,
        extra_count: Math.max(0, uniqueIds.length - g.package_limit),
        notes: body.notes,
        submitted_at: '2026-12-20T00:01:00Z'
      };
      const existing = selectionsByGallery.get(id) || [];
      selectionsByGallery.set(id, [record, ...existing]);
      return sendJson(201, record);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/ai/assist') {
      return sendJson(403, { error: 'AI assistant is disabled by default' });
    }
    return sendJson(404, { error: 'not found' });
  });
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const { port } = server.address();
const client = createApiClient(`http://127.0.0.1:${port}`);
const tokenClient = createApiClient(`http://127.0.0.1:${port}`, undefined, { galleryToken: 'syn-valid-demo' });
const expiredClient = createApiClient(`http://127.0.0.1:${port}`, undefined, { galleryToken: 'syn-expired' });

try {
  const health = await client.checkHealth();
  assert.strictEqual(health.status, 'ok');
  assert.strictEqual(health.ai_enabled, false);

  await assert.rejects(() => client.getGallery('missing-gallery'), (err) => err.status === 404);

  const created = await client.upsertGallery(SYNTHETIC_GALLERY_FIXTURE);
  assert.strictEqual(created.gallery_id, SYNTHETIC_GALLERY_FIXTURE.gallery_id);

  const loaded = await tokenClient.getGallery(SYNTHETIC_GALLERY_FIXTURE.gallery_id);
  assert.strictEqual(loaded.items.length, 4);

  await assert.rejects(() => tokenClient.getGallery('other-gallery'), (err) => err.status === 403);
  await assert.rejects(() => expiredClient.getGallery(SYNTHETIC_GALLERY_FIXTURE.gallery_id), (err) => err.status === 401);
  assert.ok(seenUrls.every((u) => !u.includes('token=') && !u.includes('syn-valid-demo')), 'Token must never be sent in query string');

  const submitted = await tokenClient.submitSelection(SYNTHETIC_GALLERY_FIXTURE.gallery_id, {
    client_ref: 'syn-client-01',
    selected_ids: ['syn-item-001', 'syn-item-002', 'syn-item-003'],
    notes: CONSERVATIVE_RETOUCH_NOTE
  });
  assert.strictEqual(submitted.selected_count, 3);
  assert.strictEqual(submitted.extra_count, 1);

  const doc = await tokenClient.getSelectionsDocument(SYNTHETIC_GALLERY_FIXTURE.gallery_id);
  assert.strictEqual(doc.schema_version, '1.0');
  assert.strictEqual(doc.history.length, 1);
  assert.strictEqual(doc.latest_selection.selection_id, submitted.selection_id);

  await assert.rejects(() => client.requestAiAssist('synthetic prompt'), (err) => err.status === 403);
} finally {
  await new Promise((resolve) => server.close(resolve));
}

console.log(
  'OK: client gallery static safety checks, state transitions, X-Gallery-Token header handling, selections.json flow, and disabled-by-default AI gate verified.'
);
