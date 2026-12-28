#!/usr/bin/env node
/*
[PT-BR]: Testes automatizados de validação para as páginas locais de rascunho de ofertas (HTML/Markdown) e tabela de preços de teste em JSON sob docs/ofertas-rascunho/.
[EN-GB]: Automated verification tests for unpublished local draft offer pages (HTML/Markdown) and test pricing JSON under docs/ofertas-rascunho/.
[AI-CTX]:
@llm-context: Standalone Node.js verifier at scripts/test-draft-offers.mjs checking docs/ofertas-rascunho/ assets without external npm dependencies.
@llm-invariant: Enforces RASCUNHO marking, noindex/nofollow, zero links from production pages, exact 5 offers x 3 integer-cent tiers, Mriya2 invariants, Mozok headers, WCAG 2.1 AA landmarks, and zero secrets/PII/payments.
@llm-workflow: Run alongside scripts/check-consent.mjs and UI tests on feat/ofertas_precos_rascunho.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const draftDir = path.join(repoRoot, 'docs/ofertas-rascunho');

const expectedHtmlFiles = [
  'tenorio-fotografia.html',
  'zorya-galeria.html',
  'svitanok-operacoes.html',
  'svitlo-estudos.html',
  'pacote-local-combinado.html'
];

const allDraftTextFiles = [
  'docs/ofertas-rascunho/README.md',
  'docs/ofertas-rascunho/ofertas-rascunho.md',
  'docs/ofertas-rascunho/tabela-precos-teste.json',
  'docs/ofertas-rascunho/rascunho.css',
  ...expectedHtmlFiles.map((f) => `docs/ofertas-rascunho/${f}`),
  'scripts/test-draft-offers.mjs'
];

const domainTagRegex = /@llm-(?:consent|ethics|security|design|governance|mcp|workflow|ui):/;
const stripHtmlComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/<!--[\s\S]*?-->/g, '');
  } while (next !== prev);
  return next;
};

// 1. Trilingual Mozok headers on every draft file
for (const relPath of allDraftTextFiles) {
  const absPath = path.join(repoRoot, relPath);
  assert.ok(fs.existsSync(absPath), `Missing expected draft file: ${relPath}`);
  const content = fs.readFileSync(absPath, 'utf8');
  for (const marker of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(marker), `Missing Mozok header marker "${marker}" in ${relPath}`);
  }
  assert.ok(domainTagRegex.test(content), `Missing domain @llm-* tag in ${relPath}`);
}

// 2. Test pricing JSON structure, integer-cent math, 5 offers x 3 tiers, pilot rules, validity conditions
const pricingPath = path.join(draftDir, 'tabela-precos-teste.json');
const pricing = JSON.parse(fs.readFileSync(pricingPath, 'utf8'));

assert.strictEqual(pricing.status, 'RASCUNHO', 'tabela-precos-teste.json status must be RASCUNHO');
assert.strictEqual(pricing.published, false, 'tabela-precos-teste.json must have published=false');
assert.strictEqual(pricing.noindex, true, 'tabela-precos-teste.json must have noindex=true');
assert.strictEqual(pricing.currency, 'BRL', 'currency must be BRL');
assert.strictEqual(pricing.price_basis, 'integer_cents', 'price_basis must be integer_cents');

assert.deepStrictEqual(pricing.mriya2_invariants, {
  isolated_systems_only: true,
  sso_allowed: false,
  shared_session_allowed: false,
  password_hash: 'Argon2id',
  backend_stack: 'Rust + PostgreSQL',
  docker_allowed: false,
  external_gates_default_off: true
});

assert.ok(pricing.pilot_discount_rules && pricing.pilot_discount_rules.status === 'RASCUNHO');
assert.strictEqual(pricing.pilot_discount_rules.stackable_with_pix_discount, false);
assert.ok(pricing.validity_conditions && pricing.validity_conditions.draft_only_until_approved === true);

const expectedOfferIds = [
  'tenorio_fotografia',
  'zorya_galeria',
  'svitanok_operacoes',
  'svitlo_estudos',
  'pacote_local_combinado'
];
assert.deepStrictEqual(
  pricing.offers.map((o) => o.id),
  expectedOfferIds,
  'tabela-precos-teste.json must define exact 5 offers'
);

for (const offer of pricing.offers) {
  assert.strictEqual(offer.status, 'RASCUNHO', `Offer ${offer.id} must be RASCUNHO`);
  assert.strictEqual(offer.tiers.length, 3, `Offer ${offer.id} must have exactly 3 tiers`);
  assert.ok(fs.existsSync(path.join(repoRoot, offer.draft_html)), `Missing draft HTML for ${offer.id}: ${offer.draft_html}`);
  for (const tier of offer.tiers) {
    assert.ok(Number.isInteger(tier.card_cents) && tier.card_cents > 0, `Invalid card_cents in ${offer.id}/${tier.tier_id}`);
    assert.ok(Number.isInteger(tier.pix_cents) && tier.pix_cents > 0, `Invalid pix_cents in ${offer.id}/${tier.tier_id}`);
    assert.strictEqual(
      tier.pix_cents,
      Math.round(tier.card_cents * 0.9),
      `Pix cents must be exact 10% off card cents in ${offer.id}/${tier.tier_id}`
    );
    if (tier.pilot_eligible) {
      assert.strictEqual(
        tier.pilot_example_25_off_card_cents,
        Math.round(tier.card_cents * 0.75),
        `Pilot 25% off example mismatch in ${offer.id}/${tier.tier_id}`
      );
    }
  }
}

// 3. Verify each draft HTML page: noindex, RASCUNHO, WCAG 2.1 AA landmarks, zero external URLs/payments/PII/client photos
const forbiddenPatterns = [
  /https?:\/\//i,
  /mailto:/i,
  /wa\.me/i,
  /innerHTML/i,
  /window\.location\.href/i,
  /<script\b/i,
  /<form\b/i,
  /infinitepay\.io/i,
  /autentique\.com/i,
  /assets\/img\/portfolio\//i,
  /dayane holanda/i,
  /rafaela/i,
  /@(?:gmail|hotmail|outlook|yahoo)\./i
];

for (const htmlFile of expectedHtmlFiles) {
  const content = fs.readFileSync(path.join(draftDir, htmlFile), 'utf8');
  const code = stripHtmlComments(content);

  assert.ok(content.includes('<meta name="robots" content="noindex, nofollow">'), `${htmlFile} must include noindex, nofollow`);
  assert.ok(code.includes('RASCUNHO — NÃO PUBLICADO'), `${htmlFile} must display prominent RASCUNHO banner`);
  assert.ok(/<header\b/i.test(code), `${htmlFile} missing <header>`);
  assert.ok(/<main\b[^>]*\bid="conteudo"/i.test(code), `${htmlFile} missing <main id="conteudo">`);
  assert.ok(/<footer\b/i.test(code), `${htmlFile} missing <footer>`);
  assert.ok(/<h1\b/i.test(code), `${htmlFile} missing <h1>`);
  assert.ok(/href="#conteudo"/i.test(code), `${htmlFile} missing skip-link to #conteudo`);
  assert.ok(code.includes('favicon.svg?v='), `${htmlFile} missing versioned favicon.svg`);

  const ids = [...code.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
  const dupIds = ids.filter((id, idx) => ids.indexOf(id) !== idx);
  assert.deepStrictEqual(dupIds, [], `${htmlFile} has duplicate IDs: ${dupIds.join(', ')}`);

  const posTab = [...code.matchAll(/\btabindex="([1-9]\d*)"/gi)].map((m) => m[0]);
  assert.deepStrictEqual(posTab, [], `${htmlFile} must not use positive tabindex`);

  for (const pattern of forbiddenPatterns) {
    assert.ok(!pattern.test(code), `Forbidden pattern ${pattern} found in ${htmlFile}`);
  }
}

// 4. Verify ZERO links from production root pages or sitemap.xml to docs/ofertas-rascunho
const productionFiles = [
  ...fs.readdirSync(repoRoot).filter((name) => name.endsWith('.html')),
  'sitemap.xml',
  'robots.txt'
];
for (const prodFile of productionFiles) {
  const content = fs.readFileSync(path.join(repoRoot, prodFile), 'utf8');
  assert.ok(
    !content.includes('ofertas-rascunho') && !content.includes('tabela-precos-teste'),
    `Production file ${prodFile} must NOT link to or reference docs/ofertas-rascunho/`
  );
}

console.log(
  `OK: ${expectedHtmlFiles.length} draft offer HTML pages (noindex, RASCUNHO, WCAG 2.1 AA), 2 Markdown docs, 1 scoped CSS, and tabela-precos-teste.json (5 offers x 3 integer-cent tiers, pilot rules, validity conditions) verified with 0 production links and 0 forbidden patterns.`
);
