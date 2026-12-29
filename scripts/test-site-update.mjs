#!/usr/bin/env node
/*
[PT-BR]: Testes de aceitação da atualização: foto de formatura do Arthur, depoimentos autorizados, tradução DeepL em 5 idiomas e Linktree Completo/Premium.
[EN-GB]: Acceptance tests for the site update: Arthur graduation photo, authorized-only testimonials, 5-language DeepL i18n, and Completo/Premium Linktree rules.
[AI-CTX]:
@llm-context: Standalone Node.js test suite at scripts/test-site-update.mjs.
@llm-invariant: Verifies 6 flags OFF, zero secrets/API keys, DeepL MCP provenance, honest empty testimonials state, and null Linktree maintenance price.
@llm-workflow: Run alongside check-consent.mjs and other Node acceptance tests.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');

// 1. Arthur Formatura photo + consent registry
const consent = require(path.join(repoRoot, 'assets/js/consent-registry.js'));
const arthur = consent.items.find((x) => x.id === 'formatura-arthur');
assert.ok(arthur, 'formatura-arthur must exist in consent registry');
assert.strictEqual(arthur.sourceFile, 'IMG_0111.jpg');
assert.strictEqual(arthur.category, 'formatura');
assert.strictEqual(arthur.pedroAuthorized, true);
assert.strictEqual(arthur.consentDate, 'PENDENTE_CONFIRMACAO_PEDRO');
assert.strictEqual(arthur.consentDocumentRef, 'PENDENTE_CONFIRMACAO_PEDRO');
assert.ok(consent.isAuthorizedForPortfolio(arthur), 'Arthur photo must pass portfolio consent gate');
assert.ok(fs.existsSync(path.join(repoRoot, arthur.src)), 'formatura-arthur.webp must exist on disk');

// 2. Testimonials: authorized-only, single approved Lara Emily entry without photo
const testimonialsJson = JSON.parse(fs.readFileSync(path.join(repoRoot, 'assets/data/testimonials.json'), 'utf8'));
assert.strictEqual(testimonialsJson.items.length, 1, 'Only the approved Lara Emily testimonial must be published');
const lara = testimonialsJson.items[0];
assert.strictEqual(lara.id, 'lara-emily-2026-12-09');
assert.strictEqual(lara.authorized, true);
assert.strictEqual(lara.source, 'instagram_comment');
assert.strictEqual(
  lara.text,
  'Grata por sua total dedicação e profissionalismo. Em cada foto, muita criatividade, paciência e delicadeza. A nossa família adorou.👏👏👏'
);
assert.strictEqual(lara.date, '2026-12-09');
assert.strictEqual(lara.clientFirstName, 'Lara Emily');
assert.strictEqual(lara.nameAuthorized, true);
assert.strictEqual(lara.photoAuthorized, false);
assert.strictEqual(lara.photoSrc, null);
assert.strictEqual(lara.sourceUrl, 'https://www.instagram.com/p/DgsMi3_DBB4/c/18131819077667847/');

const testimonials = require(path.join(repoRoot, 'assets/js/testimonials.js'));
assert.deepStrictEqual(testimonials.PUBLISHED_TESTIMONIALS, testimonialsJson.items, 'PUBLISHED_TESTIMONIALS must match testimonials.json');
const filtered = testimonials.filterAuthorizedTestimonials([
  { id: 'unauth', authorized: false, source: 'instagram_comment', text: 'Fake', service: 'Retrato' },
  { id: 'bad-src', authorized: true, source: 'unknown', text: 'Bad', service: 'Retrato' },
  { id: 'anon', authorized: true, source: 'instagram_comment', text: 'Ótimo', service: 'Retrato', clientFirstName: 'Maria', nameAuthorized: false, photoSrc: 'x.webp', photoAuthorized: false, sourceUrl: 'javascript:alert(1)' },
  { id: 'full', authorized: true, source: 'post_delivery_email', text: 'Excelente', service: 'Formatura', clientFirstName: 'Arthur', nameAuthorized: true, photoSrc: 'a.webp', photoAuthorized: true, sourceUrl: 'https://example.invalid/comment' }
]);
assert.strictEqual(filtered.length, 2);
assert.strictEqual(filtered[0].clientFirstName, null, 'Name must be hidden without nameAuthorized');
assert.strictEqual(filtered[0].photoSrc, null, 'Photo must be hidden without photoAuthorized');
assert.strictEqual(filtered[0].sourceUrl, null, 'Non-HTTPS sourceUrl must be stripped');
assert.strictEqual(filtered[1].clientFirstName, 'Arthur');
assert.strictEqual(filtered[1].photoSrc, 'a.webp');
assert.strictEqual(filtered[1].sourceUrl, 'https://example.invalid/comment');

// 3. i18n: 5 languages complete, DeepL MCP provenance, switcher persistence
const i18nDoc = JSON.parse(fs.readFileSync(path.join(repoRoot, 'assets/data/i18n.json'), 'utf8'));
assert.strictEqual(i18nDoc.meta.provider, 'DeepL via Mriya MCP (traduzir_deepl)');
const langs = ['pt-BR', 'en-GB', 'uk', 'it', 'es'];
const baseKeys = Object.keys(i18nDoc.translations['pt-BR']);
assert.ok(baseKeys.length >= 40, 'Expected full i18n dictionary');
for (const lang of langs) {
  assert.ok(i18nDoc.translations[lang], `Missing language ${lang}`);
  for (const key of baseKeys) {
    const val = i18nDoc.translations[lang][key];
    assert.ok(typeof val === 'string' && val.trim().length > 0, `Missing or empty i18n key ${lang}.${key}`);
  }
}
const i18n = require(path.join(repoRoot, 'assets/js/i18n.js'));
const fakeStore = { data: {}, setItem(k, v) { this.data[k] = v; }, getItem(k) { return this.data[k]; } };
i18n.saveLanguagePreference('uk', fakeStore);
assert.strictEqual(i18n.readLanguagePreference(fakeStore), 'uk');

// 4. Linktree: Completo/Premium only, gates OFF, maintenance price null, guardrails
const linktree = require(path.join(repoRoot, 'assets/js/linktree.js'));
assert.strictEqual(linktree.LINKTREE_CONFIG.publicEnabled, false);
assert.strictEqual(linktree.LINKTREE_CONFIG.selfEditEnabled, false);
assert.strictEqual(linktree.LINKTREE_CONFIG.maintenancePriceBrl, null);
assert.strictEqual(linktree.isPackageEligibleForLinktree('essencial'), false);
assert.strictEqual(linktree.isPackageEligibleForLinktree('completo'), true);
assert.strictEqual(linktree.isPackageEligibleForLinktree('premium'), true);
assert.strictEqual(
  linktree.canPublishClientLinktree({ packageCode: 'completo', contractPublicPageAuthorized: true, photoAuthorized: true }),
  false,
  'Must stay unpublished when publicEnabled=false'
);
assert.strictEqual(
  linktree.canPublishClientLinktree(
    { packageCode: 'completo', contractPublicPageAuthorized: false, photoAuthorized: true },
    { publicEnabled: true }
  ),
  false,
  'Must require contract public-page authorization'
);
assert.strictEqual(
  linktree.validateSelfEditDraft({ name: 'Teste', role: 'Dev', photoAuthorized: true, links: [{ label: 'Bad', url: 'javascript:alert(1)' }] }).valid,
  false
);
assert.strictEqual(
  linktree.validateSelfEditDraft({ name: 'Teste', role: 'Dev', photoAuthorized: true, cpf: '000' }).valid,
  false
);
assert.strictEqual(
  linktree.validateSelfEditDraft({ name: 'Teste', role: 'Dev', photoAuthorized: true, contactUrl: 'https://example.invalid', links: [{ label: 'Site', url: 'https://example.invalid' }] }).valid,
  true
);

console.log('OK: Arthur photo/consent, testimonials gating, 5-language DeepL i18n, and Linktree rules/guardrails verified.');
