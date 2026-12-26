/*
[PT-BR]: Testes automatizados da tela de prévia financeira do Hedla (centavos inteiros, segurança estática, paleta quente e cliente HTTP sintético).
[EN-GB]: Automated tests for the Hedla finance preview screen (integer cents, static safety, warm palette, and synthetic HTTP client).
[AI-CTX]:
@llm-context: Node built-in test script at scripts/test-hedla.mjs.
@llm-invariant: Zero external dependencies, zero literal PII or real financial data, enforces integer-cent arithmetic and gates OFF.
@llm-workflow: Verifies hedla.html, assets/css/hedla.css, assets/js/hedla.js, and .env.example gate defaults.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import path from 'node:path';
import test from 'node:test';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const rootDir = path.resolve(__dirname, '..');
const require = createRequire(import.meta.url);
const hedla = require(path.join(rootDir, 'assets/js/hedla.js'));

const html = fs.readFileSync(path.join(rootDir, 'hedla.html'), 'utf8');
const css = fs.readFileSync(path.join(rootDir, 'assets/css/hedla.css'), 'utf8');
const js = fs.readFileSync(path.join(rootDir, 'assets/js/hedla.js'), 'utf8');
const envExample = fs.readFileSync(path.join(rootDir, '.env.example'), 'utf8');

test('hedla files carry trilingual Mozok headers', () => {
  for (const [name, content] of [
    ['hedla.html', html],
    ['assets/css/hedla.css', css],
    ['assets/js/hedla.js', js],
  ]) {
    assert.match(content, /\[PT-BR\]:/, `${name} missing [PT-BR]`);
    assert.match(content, /\[EN-GB\]:/, `${name} missing [EN-GB]`);
    assert.match(content, /\[AI-CTX\]:/, `${name} missing [AI-CTX]`);
    assert.match(content, /@llm-context:/, `${name} missing @llm-context`);
    assert.match(content, /@llm-invariant:/, `${name} missing @llm-invariant`);
  }
});

test('hedla.html uses plural brand, tagline, test-only label, and fresh asset stamp', () => {
  assert.match(html, /Tenório Fotografias/);
  assert.match(html, /O que o olho esquece, a luz guarda\./);
  assert.match(html, /noindex, nofollow/);
  assert.match(html, /dados fictícios/i);
  assert.match(html, /assets\/img\/favicon\.svg\?v=20261226-4/);
  assert.match(html, /assets\/css\/hedla\.css\?v=20261226-4/);
  assert.match(html, /assets\/js\/hedla\.js\?v=20261226-4/);
  assert.ok(!/https?:\/\/(fonts|cdn|unpkg|jsdelivr)/i.test(html), 'must not load external CDNs');
});

test('hedla.css uses warm editorial palette tokens and golden ratio layout', () => {
  for (const hex of ['#F7F4EF', '#EDE7DD', '#2C1F14', '#594A3E', '#8B5E3C', '#6B462B', '#D6CCC0']) {
    assert.ok(css.toUpperCase().includes(hex), `missing palette token ${hex}`);
  }
  assert.match(css, /61\.8fr/);
  assert.match(css, /38\.2fr/);
  assert.match(css, /prefers-reduced-motion/);
  assert.match(css, /overflow-x:\s*clip/);
});

test('hedla.js avoids unsafe DOM, floats, navigation hacks, and hardcoded PII', () => {
  assert.ok(!/innerHTML/.test(js), 'must not use innerHTML');
  assert.ok(!/outerHTML/.test(js), 'must not use outerHTML');
  assert.ok(!/document\.write/.test(js), 'must not use document.write');
  assert.ok(!/window\.location\.href/.test(js), 'must not use window.location.href');
  assert.ok(!/parseFloat/.test(js), 'must not use parseFloat for money');
  assert.ok(!/\b\d{2}\.\d{3}\.\d{3}\/\d{4}-\d{2}\b/.test(html + css + js), 'no CNPJ pattern');
  assert.ok(!/wa\.me\/\d+/.test(html + css + js), 'no wa.me phone link');
});

test('all 7 provider gates remain strictly false in .env.example', () => {
  for (const gate of [
    'BOOKING_PUBLIC_ENABLED',
    'AUTENTIQUE_ENABLED',
    'INFINITEPAY_ENABLED',
    'GOOGLE_CALENDAR_ENABLED',
    'EXPIRATION_SWEEP_ENABLED',
    'DELIVERY_EMAIL_ENABLED',
    'CORPORATE_LINKTREE_ENABLED',
  ]) {
    const match = envExample.match(new RegExp(`^${gate}=(.*)$`, 'm'));
    assert.ok(match, `${gate} missing from .env.example`);
    assert.equal(match[1].trim(), 'false', `${gate} must be false`);
  }
});

test('parseBrlToCents and formatCentsBrl round-trip strictly in integer cents', () => {
  assert.equal(hedla.parseBrlToCents('125,50'), 12550);
  assert.equal(hedla.parseBrlToCents('R$ 1.234,56'), 123456);
  assert.equal(hedla.parseBrlToCents('100'), 10000);
  assert.equal(hedla.parseBrlToCents('0,99'), 99);
  assert.equal(hedla.parseBrlToCents('1.000'), 100000);
  assert.equal(hedla.parseBrlToCents('45.5'), 4550);

  assert.equal(hedla.formatCentsBrl(0), 'R$ 0,00');
  assert.equal(hedla.formatCentsBrl(12550), 'R$ 125,50');
  assert.equal(hedla.formatCentsBrl(123456), 'R$ 1.234,56');
  assert.equal(hedla.formatCentsBrl(-25000), '-R$ 250,00');

  assert.equal(hedla.formatCentsBrl(hedla.parseBrlToCents('1.234,56')), 'R$ 1.234,56');
});

test('parseBrlToCents rejects zero, negative, invalid, and overflow amounts', () => {
  assert.equal(hedla.parseBrlToCents(''), null);
  assert.equal(hedla.parseBrlToCents('0'), null);
  assert.equal(hedla.parseBrlToCents('0,00'), null);
  assert.equal(hedla.parseBrlToCents('-10,00'), null);
  assert.equal(hedla.parseBrlToCents('abc'), null);
  assert.equal(hedla.parseBrlToCents('10,999'), null);
  assert.equal(hedla.parseBrlToCents('999999999999,99'), null);
});

test('createHedlaPreviewClient calls /api/hedla/* with friendly pt-BR errors', async () => {
  const calls = [];
  const client = hedla.createHedlaPreviewClient({
    fetch: async (url, init) => {
      calls.push({ url, init });
      if (url.endsWith('/api/hedla/overview')) {
        return {
          ok: true,
          status: 200,
          json: async () => ({ test_only: true, gates_off: true, month: '2026-12' }),
        };
      }
      if (url.endsWith('/api/hedla/transactions') && init.method === 'POST') {
        const parsed = JSON.parse(init.body);
        assert.equal(parsed.amount_cents, 10000);
        return {
          ok: true,
          status: 201,
          json: async () => ({ test_only: true, transaction: parsed }),
        };
      }
      return { ok: false, status: 400, json: async () => ({}) };
    },
  });

  const overview = await client.getOverview();
  assert.equal(overview.test_only, true);
  assert.equal(overview.gates_off, true);

  const created = await client.createTransaction({
    account_id: 'acc-1',
    category_id: 'cat-1',
    amount_cents: 10000,
    occurred_on: '2026-12-26',
    description: 'Teste',
  });
  assert.equal(created.test_only, true);
  assert.equal(calls.length, 2);

  assert.ok(!/HTTP \d{3}/.test(hedla.friendlyErrorMessage(400)));
  assert.ok(!/HTTP \d{3}/.test(hedla.friendlyErrorMessage(500)));
});
