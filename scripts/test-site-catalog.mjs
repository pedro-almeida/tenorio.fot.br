#!/usr/bin/env node
/*
[PT-BR]: Testes do site fluido: plural, telefone com 9, reserva de preços, API pública, foto extra, consentimento visível e textos alternativos.
[EN-GB]: Fluid site tests: plural brand, corrected phone, price fallback, public API, extra photo, visible consent and alt texts.
[AI-CTX]:
@llm-context: Standalone Node.js test script at scripts/test-site-catalog.mjs.
@llm-invariant: Approved fallback stays on invalid or failed catalog responses; valid integer-cent payload updates DOM via textContent.
@llm-workflow: Executed locally and in CI with the other Node acceptance tests.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');
const html = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const css = fs.readFileSync(path.join(repoRoot, 'assets/css/style.css'), 'utf8');
const main = require(path.join(repoRoot, 'assets/js/main.js'));

assert.strictEqual(main.SITE_CONFIG.brand, 'Tenório Fotografias');
assert.strictEqual(main.SITE_CONFIG.catalogApiUrl, 'https://www.espectroipe.com.br/projeto');
assert.strictEqual(main.catalogEndpoint(main.SITE_CONFIG.catalogApiUrl), 'https://www.espectroipe.com.br/projeto');
assert.strictEqual(main.catalogEndpoint('https://api.example.test/'), 'https://api.example.test/api/publico/catalogo');
assert.ok(main.SITE_CONFIG.whatsappNumber.startsWith('55889'), 'WhatsApp number must include the mobile 9');
assert.ok(!html.includes('wa.me/c/558881260225'), 'old WhatsApp catalog number without 9 must be gone');
assert.ok(!html.includes('wa.me/558881260225'), 'old WhatsApp number without 9 must be gone');

for (const snippet of [
  '<title>Tenório Fotografias —',
  '<meta property="og:site_name" content="Tenório Fotografias">',
  'assets/img/logo-tenorio-fotografias.svg',
  'assets/img/logo-tenorio-fotografias-branco.svg',
  'id="principios"',
  'O que o olho esquece, a luz guarda.',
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
  '<strong data-catalog-extra-label>Foto extra tratada</strong>: <data data-catalog-extra-price>R$ 10,00</data>',
  'Ensaios fotográficos para cada fase.',
  'Agendar ensaio de família'
]) {
  assert.ok(html.includes(snippet), `Missing snippet: ${snippet}`);
}

const order = ['id="inicio"', 'id="principios"', 'id="servicos"', 'id="portfolio"', 'id="pacotes"', 'id="sobre"', 'id="como-funciona"', 'id="orcamento"'];
for (let i = 1; i < order.length; i += 1) {
  assert.ok(html.indexOf(order[i - 1]) < html.indexOf(order[i]), `Section order wrong at ${order[i]}`);
}
const about = html.slice(html.indexOf('id="sobre"'), html.indexOf('id="como-funciona"'));
assert.ok(!about.includes('assets/img/portfolio/'), 'about section must not use a client photo');
for (const blocked of ['Hortência', 'Dayane', 'Magda']) {
  assert.ok(!html.includes(blocked), `${blocked} must stay out of the homepage`);
}
for (const imgTag of html.match(/<img\b[^>]*>/g) || []) {
  assert.ok(/\balt="[^"]*"/.test(imgTag), `Image without alt attribute: ${imgTag}`);
}
assert.ok(css.includes('overflow-x:clip'), 'CSS must guard horizontal overflow');
assert.ok(css.includes('font-size:16px'), 'form inputs must use at least 16px');
assert.ok(css.includes('@media (max-width:430px)'), 'CSS must include small-phone rules');
assert.ok(css.includes('prefers-reduced-motion'), 'CSS must respect reduced motion');

assert.strictEqual(main.formatCentsBrl(29990), 'R$ 299,90');
assert.strictEqual(main.formatCentsBrl(1000), 'R$ 10,00');
assert.strictEqual(main.formatCentsBrl(299.9), null);
assert.strictEqual(main.formatCentsBrl(0), null);

function el(text, value) {
  return { textContent: text, value: value || '', attrs: {}, setAttribute(name, val) { this.attrs[name] = String(val); } };
}
function mockDocument() {
  const cards = {
    'pacote-essencial': { '[data-catalog-name]': el('Essencial'), '[data-catalog-deliverable]': el('20 fotos tratadas em alta resolução'), '[data-catalog-pix]': el('R$ 299,90'), '[data-catalog-card]': el('R$ 329,90 no cartão'), '[data-catalog-cta]': el('Escolher Essencial') },
    'pacote-completo': { '[data-catalog-name]': el('Completo'), '[data-catalog-deliverable]': el('35 fotos tratadas em alta resolução'), '[data-catalog-pix]': el('R$ 399,90'), '[data-catalog-card]': el('R$ 439,90 no cartão'), '[data-catalog-cta]': el('Escolher Completo') },
    'pacote-premium': { '[data-catalog-name]': el('Premium'), '[data-catalog-deliverable]': el('50 fotos tratadas em alta resolução'), '[data-catalog-pix]': el('R$ 499,90'), '[data-catalog-card]': el('R$ 549,90 no cartão'), '[data-catalog-cta]': el('Escolher Premium') }
  };
  const options = {
    'pacote-essencial': el('Essencial — R$ 299,90 Pix / R$ 329,90 cartão', 'Essencial'),
    'pacote-completo': el('Completo — R$ 399,90 Pix / R$ 439,90 cartão', 'Completo'),
    'pacote-premium': el('Premium — R$ 499,90 Pix / R$ 549,90 cartão', 'Premium')
  };
  const extra = { '[data-catalog-extra-label]': el('Foto extra tratada'), '[data-catalog-extra-price]': el('R$ 10,00') };
  const hero = { '[data-catalog-hero-pix]': el('R$ 299,90 no Pix'), '[data-catalog-hero-card]': el('R$ 329,90 no cartão'), '[data-catalog-hero-range]': el('20 a 50 fotos tratadas') };
  return {
    cards, options, extra, hero,
    querySelector(selector) {
      const cardMatch = /^\[data-catalog-item="([^"]+)"\]$/.exec(selector);
      if (cardMatch && cards[cardMatch[1]]) return { querySelector: (s) => cards[cardMatch[1]][s] || null };
      const optMatch = /^\[data-catalog-option="([^"]+)"\]$/.exec(selector);
      if (optMatch) return options[optMatch[1]] || null;
      if (selector === '[data-catalog-extra="foto-extra-tratada"]') return { querySelector: (s) => extra[s] || null };
      return hero[selector] || null;
    }
  };
}

let fetchCalls = 0;
const disabled = await main.loadPublicCatalog({ catalogApiUrl: '' }, mockDocument(), async () => { fetchCalls += 1; throw new Error('no fetch'); });
assert.strictEqual(disabled.updated, false);
assert.strictEqual(fetchCalls, 0);

const validPackages = [
  { item_id: 'pacote-essencial', name: 'Essencial', treated_photos: 20, pix_price_cents: 29990, card_price_cents: 32990 },
  { item_id: 'pacote-completo', name: 'Completo', treated_photos: 35, pix_price_cents: 39990, card_price_cents: 43990 },
  { item_id: 'pacote-premium', name: 'Premium', treated_photos: 50, pix_price_cents: 49990, card_price_cents: 54990 }
];
const invalidCases = [
  async () => ({ status: 503, json: async () => ({ error: 'unavailable' }) }),
  async () => { throw new Error('network down'); },
  async () => ({ status: 200, json: async () => ({ version: 2, packages: [{ ...validPackages[0], pix_price_cents: 299.9 }, validPackages[1], validPackages[2]], extra_photo: { item_id: 'foto-extra-tratada', name: 'Foto extra tratada', price_cents: 1000 } }) }),
  async () => ({ status: 200, json: async () => ({ version: 2, packages: validPackages.slice(0, 2), extra_photo: { item_id: 'foto-extra-tratada', name: 'Foto extra tratada', price_cents: 1000 } }) })
];
for (const mockFetch of invalidCases) {
  const doc = mockDocument();
  const res = await main.loadPublicCatalog({ catalogApiUrl: 'https://www.espectroipe.com.br/projeto', catalogTimeoutMs: 500 }, doc, mockFetch);
  assert.strictEqual(res.updated, false);
  assert.strictEqual(doc.cards['pacote-essencial']['[data-catalog-pix]'].textContent, 'R$ 299,90');
  assert.strictEqual(doc.extra['[data-catalog-extra-price]'].textContent, 'R$ 10,00');
}

const liveDoc = mockDocument();
let capturedEndpoint = '';
let capturedOptions = null;
const valid = await main.loadPublicCatalog(
  { catalogApiUrl: 'https://www.espectroipe.com.br/projeto', catalogTimeoutMs: 500 },
  liveDoc,
  async (url, opts) => {
    capturedEndpoint = url; capturedOptions = opts;
    return { status: 200, json: async () => ({ version: 3, packages: validPackages, extra_photo: { item_id: 'foto-extra-tratada', name: 'Foto extra tratada', price_cents: 1000 } }) };
  }
);
assert.strictEqual(valid.updated, true);
assert.strictEqual(capturedEndpoint, 'https://www.espectroipe.com.br/projeto');
assert.strictEqual(capturedOptions.method, 'GET');
assert.strictEqual(capturedOptions.credentials, 'omit');
assert.strictEqual(liveDoc.cards['pacote-completo']['[data-catalog-pix]'].textContent, 'R$ 399,90');
assert.strictEqual(liveDoc.extra['[data-catalog-extra-price]'].textContent, 'R$ 10,00');
assert.strictEqual(liveDoc.hero['[data-catalog-hero-range]'].textContent, '20 a 50 fotos tratadas');

// Storefront pricing guard: new internal booking table (449,90 / 599,90) must NOT be published without approval.
const packagesSection = html.slice(html.indexOf('id="pacotes"'), html.indexOf('id="sobre"'));
assert.ok(packagesSection.includes('R$ 399,90'), 'Storefront Completo must remain R$ 399,90 until approved');
assert.ok(packagesSection.includes('R$ 499,90'), 'Storefront Premium must remain R$ 499,90 until approved');
assert.ok(!packagesSection.includes('R$ 449,90'), 'New Completo price must NOT be published on storefront without approval');
assert.ok(!packagesSection.includes('R$ 599,90'), 'New Premium price must NOT be published on storefront without approval');

// Feature flag guard: all 6 real gates must default to false in .env.example.
const envExample = fs.readFileSync(path.join(repoRoot, '.env.example'), 'utf8');
for (const flag of [
  'BOOKING_PUBLIC_ENABLED=false',
  'AUTENTIQUE_ENABLED=false',
  'INFINITEPAY_ENABLED=false',
  'GOOGLE_CALENDAR_ENABLED=false',
  'EXPIRATION_SWEEP_ENABLED=false',
  'DELIVERY_EMAIL_ENABLED=false'
]) {
  assert.ok(envExample.includes(flag), `.env.example must keep ${flag}`);
}

// Service cards bug guard (Retrato profissional, Formatura, Gestante e família):
const servicesSection = html.slice(html.indexOf('id="servicos"'), html.indexOf('id="portfolio"'));
for (const cardId of ['retrato', 'formatura', 'gestante']) {
  assert.ok(servicesSection.includes(`data-service-card="${cardId}"`), `Missing service card: ${cardId}`);
}
for (const expectedImg of ['assets/img/portfolio/a07.webp', 'assets/img/portfolio/a11.webp']) {
  assert.ok(servicesSection.includes(expectedImg), `Service card image reference missing: ${expectedImg}`);
  assert.ok(fs.existsSync(path.join(repoRoot, expectedImg)), `Service card image missing on disk: ${expectedImg}`);
}
assert.ok(!servicesSection.includes('service-thumb-placeholder'), 'Black Formatura placeholder box must be replaced');
assert.ok(servicesSection.includes('service-thumb-fallback'), 'Formatura card must use clean light-editorial fallback');
assert.ok(servicesSection.includes('data-service-fallback="formatura"'), 'Formatura fallback marker missing');
assert.ok(servicesSection.includes('role="img"'), 'Formatura fallback must expose role="img"');
assert.ok(!css.includes('.service-thumb-placeholder'), 'Legacy black placeholder CSS rule must be removed');
assert.ok(css.includes('.service-thumb-fallback'), 'CSS must style .service-thumb-fallback');

console.log('OK: fluid site plural, corrected phone, section order, alt texts, fallback retention, storefront guard, 6 flags OFF, and Formatura card fallback verified.');

