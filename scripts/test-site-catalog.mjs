#!/usr/bin/env node
/*
[PT-BR]: Testes de aceitação do fallback estático de preços, marca no plural e hidratação opcional do catálogo público no site (index.html + assets/js/main.js).
[EN-GB]: Acceptance tests for static price fallback, plural brand text, and optional public catalog hydration on the static site (index.html + assets/js/main.js).
[AI-CTX]:
@llm-context: Standalone Node.js test script at scripts/test-site-catalog.mjs.
@llm-invariant: Proves approved fallback prices and extra photo R$ 10,00 in index.html, plural brand occurrences, silent fallback retention on invalid/failed catalog responses, and exact integer-cent updates on valid responses.
@llm-workflow: Executed locally and in CI alongside check-consent.mjs and test-dashboard.mjs.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);

const repoRoot = path.resolve(__dirname, '..');
const html = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const main = require(path.join(repoRoot, 'assets/js/main.js'));

// 1. Verify plural brand and approved static fallback prices + extra photo in index.html
assert.strictEqual(main.SITE_CONFIG.brand, 'Tenório Fotografias', 'SITE_CONFIG.brand must be plural');
assert.strictEqual(main.SITE_CONFIG.catalogApiUrl, '', 'SITE_CONFIG.catalogApiUrl must default to empty string');

for (const requiredSnippet of [
  '<title>Tenório Fotografias —',
  '<meta property="og:title" content="Tenório Fotografias — Cariri, CE">',
  '<meta property="og:site_name" content="Tenório Fotografias">',
  'aria-label="Tenório Fotografias — Voltar ao início"',
  'alt="Tenório Fotografias"',
  'aria-label="Tenório Fotografias — Voltar ao topo"',
  '&copy; <span id="ano"></span> Tenório Fotografias.',
  'data-catalog-item="pacote-essencial"',
  '<data data-catalog-pix>R$ 299,90</data>',
  'data-catalog-card>R$ 329,90 no cartão</p>',
  'data-catalog-item="pacote-completo"',
  '<data data-catalog-pix>R$ 399,90</data>',
  'data-catalog-card>R$ 439,90 no cartão</p>',
  'data-catalog-item="pacote-premium"',
  '<data data-catalog-pix>R$ 499,90</data>',
  'data-catalog-card>R$ 549,90 no cartão</p>',
  'data-catalog-extra="foto-extra-tratada"',
  '<strong data-catalog-extra-label>Foto extra tratada</strong>: <data data-catalog-extra-price>R$ 10,00</data>'
]) {
  assert.ok(html.includes(requiredSnippet), `Missing expected fallback/brand snippet in index.html: ${requiredSnippet}`);
}

// 2. Verify integer-cent BRL formatting (no floating point)
assert.strictEqual(main.formatCentsBrl(29990), 'R$ 299,90');
assert.strictEqual(main.formatCentsBrl(32990), 'R$ 329,90');
assert.strictEqual(main.formatCentsBrl(39990), 'R$ 399,90');
assert.strictEqual(main.formatCentsBrl(43990), 'R$ 439,90');
assert.strictEqual(main.formatCentsBrl(49990), 'R$ 499,90');
assert.strictEqual(main.formatCentsBrl(54990), 'R$ 549,90');
assert.strictEqual(main.formatCentsBrl(1000), 'R$ 10,00');
assert.strictEqual(main.formatCentsBrl(125000), 'R$ 1.250,00');
assert.strictEqual(main.formatCentsBrl(0), null);
assert.strictEqual(main.formatCentsBrl(-100), null);
assert.strictEqual(main.formatCentsBrl(299.9), null);
assert.strictEqual(main.formatCentsBrl('29990'), null);

// Minimal fake DOM matching index.html hooks (textContent / setAttribute only)
function createMockElement(initialText, initialValue) {
  return {
    textContent: initialText,
    value: initialValue || '',
    attrs: {},
    setAttribute(name, val) {
      this.attrs[name] = String(val);
    }
  };
}

function createMockDocument() {
  const cards = {
    'pacote-essencial': {
      '[data-catalog-name]': createMockElement('Essencial'),
      '[data-catalog-deliverable]': createMockElement('20 fotos tratadas em alta resolução'),
      '[data-catalog-pix]': createMockElement('R$ 299,90'),
      '[data-catalog-card]': createMockElement('R$ 329,90 no cartão'),
      '[data-catalog-cta]': createMockElement('Escolher Essencial')
    },
    'pacote-completo': {
      '[data-catalog-name]': createMockElement('Completo'),
      '[data-catalog-deliverable]': createMockElement('35 fotos tratadas no total'),
      '[data-catalog-pix]': createMockElement('R$ 399,90'),
      '[data-catalog-card]': createMockElement('R$ 439,90 no cartão'),
      '[data-catalog-cta]': createMockElement('Escolher Completo')
    },
    'pacote-premium': {
      '[data-catalog-name]': createMockElement('Premium'),
      '[data-catalog-deliverable]': createMockElement('50 fotos tratadas no total'),
      '[data-catalog-pix]': createMockElement('R$ 499,90'),
      '[data-catalog-card]': createMockElement('R$ 549,90 no cartão'),
      '[data-catalog-cta]': createMockElement('Escolher Premium')
    }
  };

  const options = {
    'pacote-essencial': createMockElement('Essencial — R$ 299,90 Pix / R$ 329,90 cartão', 'Essencial'),
    'pacote-completo': createMockElement('Completo — R$ 399,90 Pix / R$ 439,90 cartão', 'Completo'),
    'pacote-premium': createMockElement('Premium — R$ 499,90 Pix / R$ 549,90 cartão', 'Premium')
  };

  const extra = {
    '[data-catalog-extra-label]': createMockElement('Foto extra tratada'),
    '[data-catalog-extra-price]': createMockElement('R$ 10,00')
  };

  const hero = {
    '[data-catalog-hero-pix]': createMockElement('R$ 299,90 no Pix'),
    '[data-catalog-hero-card]': createMockElement('R$ 329,90 no cartão'),
    '[data-catalog-hero-range]': createMockElement('20 a 50 fotos tratadas')
  };

  return {
    cards,
    options,
    extra,
    hero,
    querySelector(selector) {
      const cardMatch = /^\[data-catalog-item="([^"]+)"\]$/.exec(selector);
      if (cardMatch && cards[cardMatch[1]]) {
        const sub = cards[cardMatch[1]];
        return { querySelector: (s) => sub[s] || null };
      }
      const optMatch = /^\[data-catalog-option="([^"]+)"\]$/.exec(selector);
      if (optMatch) {
        return options[optMatch[1]] || null;
      }
      if (selector === '[data-catalog-extra="foto-extra-tratada"]') {
        return { querySelector: (s) => extra[s] || null };
      }
      return hero[selector] || null;
    }
  };
}

// 3. Empty catalogApiUrl must NOT call fetch and must keep fallback untouched
let fetchCalls = 0;
const disabledResult = await main.loadPublicCatalog(
  { catalogApiUrl: '' },
  createMockDocument(),
  async () => {
    fetchCalls += 1;
    throw new Error('fetch should not be called');
  }
);
assert.strictEqual(disabledResult.updated, false);
assert.strictEqual(disabledResult.reason, 'disabled');
assert.strictEqual(fetchCalls, 0);

// 4. Invalid responses (non-200, network error, bad shape, float cents) keep fallback silently
const invalidCases = [
  async () => ({ status: 503, json: async () => ({ error: 'unavailable' }) }),
  async () => {
    throw new Error('network down');
  },
  async () => ({
    status: 200,
    json: async () => ({
      version: 2,
      packages: [
        { item_id: 'pacote-essencial', name: 'Essencial', treated_photos: 20, pix_price_cents: 299.9, card_price_cents: 32990 }
      ],
      extra_photo: { item_id: 'foto-extra-tratada', name: 'Foto extra tratada', price_cents: 1000 }
    })
  }),
  async () => ({
    status: 200,
    json: async () => ({
      version: 2,
      packages: [
        { item_id: 'pacote-essencial', name: 'Essencial', treated_photos: 20, pix_price_cents: 0, card_price_cents: 32990 },
        { item_id: 'pacote-completo', name: 'Completo', treated_photos: 35, pix_price_cents: 39990, card_price_cents: 43990 },
        { item_id: 'pacote-premium', name: 'Premium', treated_photos: 50, pix_price_cents: 49990, card_price_cents: 54990 }
      ],
      extra_photo: { item_id: 'foto-extra-tratada', name: 'Foto extra tratada', price_cents: 1000 }
    })
  })
];

for (const mockFetch of invalidCases) {
  const doc = createMockDocument();
  const res = await main.loadPublicCatalog(
    { catalogApiUrl: 'https://api.tenorio.fot.br', catalogTimeoutMs: 500 },
    doc,
    mockFetch
  );
  assert.strictEqual(res.updated, false);
  assert.strictEqual(doc.cards['pacote-essencial']['[data-catalog-pix]'].textContent, 'R$ 299,90');
  assert.strictEqual(doc.extra['[data-catalog-extra-price]'].textContent, 'R$ 10,00');
}

// 5. Valid catalog response updates DOM from integer cents via textContent
const liveDoc = createMockDocument();
let capturedEndpoint = '';
let capturedOptions = null;
const validResult = await main.loadPublicCatalog(
  { catalogApiUrl: 'https://api.tenorio.fot.br/', catalogTimeoutMs: 500 },
  liveDoc,
  async (url, opts) => {
    capturedEndpoint = url;
    capturedOptions = opts;
    return {
      status: 200,
      json: async () => ({
        version: 3,
        packages: [
          {
            item_id: 'pacote-essencial',
            name: 'Essencial',
            treated_photos: 22,
            pix_price_cents: 31500,
            card_price_cents: 34500
          },
          {
            item_id: 'pacote-completo',
            name: 'Completo',
            treated_photos: 38,
            pix_price_cents: 41990,
            card_price_cents: 45990
          },
          {
            item_id: 'pacote-premium',
            name: 'Premium',
            treated_photos: 55,
            pix_price_cents: 51990,
            card_price_cents: 56990
          }
        ],
        extra_photo: {
          item_id: 'foto-extra-tratada',
          name: 'Foto extra tratada',
          price_cents: 1200
        }
      })
    };
  }
);

assert.strictEqual(validResult.updated, true);
assert.strictEqual(capturedEndpoint, 'https://api.tenorio.fot.br/api/publico/catalogo');
assert.strictEqual(capturedOptions.method, 'GET');
assert.strictEqual(capturedOptions.credentials, 'omit');

assert.strictEqual(liveDoc.cards['pacote-essencial']['[data-catalog-pix]'].textContent, 'R$ 315,00');
assert.strictEqual(liveDoc.cards['pacote-essencial']['[data-catalog-card]'].textContent, 'R$ 345,00 no cartão');
assert.strictEqual(
  liveDoc.cards['pacote-essencial']['[data-catalog-deliverable]'].textContent,
  '22 fotos tratadas em alta resolução'
);
assert.strictEqual(
  liveDoc.options['pacote-essencial'].textContent,
  'Essencial — R$ 315,00 Pix / R$ 345,00 cartão'
);
assert.strictEqual(liveDoc.extra['[data-catalog-extra-price]'].textContent, 'R$ 12,00');
assert.strictEqual(liveDoc.hero['[data-catalog-hero-pix]'].textContent, 'R$ 315,00 no Pix');
assert.strictEqual(liveDoc.hero['[data-catalog-hero-card]'].textContent, 'R$ 345,00 no cartão');
assert.strictEqual(liveDoc.hero['[data-catalog-hero-range]'].textContent, '22 a 55 fotos tratadas');

console.log(
  'OK: static site catalog fallback prices, extra photo R$ 10,00, plural brand, invalid-response fallback retention, and integer-cent hydration verified.'
);
