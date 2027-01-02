#!/usr/bin/env node
/*
[PT-BR]: Testes de aceitação da Issue #182: seção de elogios do Instagram com curadoria manual, consentimento/fonte obrigatórios, Kaylane/José sem rótulo familiar e flag desligada por padrão.
[EN-GB]: Acceptance tests for Issue #182: Instagram elogios section with manual curation, mandatory consent/source, Kaylane/José without family labels, and default-OFF feature flag.
[AI-CTX]:
@llm-context: Standalone Node.js test suite at scripts/test-instagram-elogios.mjs.
@llm-invariant: Verifies instagramTestimonialsEnabled=false, #depoimentos hidden by default, zero fabricated data, zero family labels, and strict curation gating.
@llm-consent: Blocks any elogio missing status=approved, consentRecorded=true, valid https sourceUrl, or safe profilePhotoSrc.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');

// 1. Feature flag OFF by default in assets/js/main.js
const mainJs = fs.readFileSync(path.join(repoRoot, 'assets/js/main.js'), 'utf8');
assert.match(
  mainJs,
  /instagramTestimonialsEnabled:\s*false/,
  'instagramTestimonialsEnabled must default to false in SITE_CONFIG'
);

// 2. #depoimentos section hidden by default in index.html
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
assert.match(
  indexHtml,
  /<section[^>]*id="depoimentos"[^>]*\bhidden\b[^>]*>/,
  '#depoimentos section must be hidden by default in index.html'
);

// 3. Curation queue contains Kaylane and José without fabricated data or family labels
const queuePath = path.join(repoRoot, 'assets/data/instagram-elogios-curation.json');
const queue = JSON.parse(fs.readFileSync(queuePath, 'utf8'));
assert.strictEqual(queue.featureFlag, 'instagramTestimonialsEnabled');
assert.strictEqual(queue.featureFlagDefault, false);
assert.strictEqual(queue.items.length, 2, 'Expected exactly 2 Pedro-authorized pending items (Kaylane and José)');

const kaylane = queue.items.find((item) => item.id === 'kaylane-instagram');
const jose = queue.items.find((item) => item.id === 'jose-instagram');
assert.ok(kaylane, 'Kaylane entry must exist');
assert.ok(jose, 'José entry must exist');

assert.strictEqual(kaylane.displayName, 'Kaylane');
assert.strictEqual(kaylane.text, 'Trabalho impecável');
assert.strictEqual(kaylane.status, 'pending');
assert.strictEqual(kaylane.consentRecorded, false);
assert.strictEqual(kaylane.sourceUrl, null);
assert.strictEqual(kaylane.profilePhotoSrc, null);

assert.strictEqual(jose.displayName, 'José');
assert.strictEqual(jose.text, 'Profissional é outro nível');
assert.strictEqual(jose.status, 'pending');
assert.strictEqual(jose.consentRecorded, false);
assert.strictEqual(jose.sourceUrl, null);
assert.strictEqual(jose.profilePhotoSrc, null);

const familyPattern = /\b(fam[ií]lia|parente|irm[aã]o|pai|m[aã]e|tio|tia|primo|prima|sobrinho|sobrinha|av[oô]|av[óo])\b/i;
for (const entry of queue.items) {
  assert.ok(!familyPattern.test(entry.displayName), `displayName must not contain family label: ${entry.displayName}`);
  assert.ok(!familyPattern.test(entry.pendingReason || ''), `pendingReason must not contain family label: ${entry.pendingReason}`);
}

// 4. Strict curation gate tests (in-memory only)
const testimonials = require(path.join(repoRoot, 'assets/js/testimonials.js'));
assert.strictEqual(
  testimonials.filterCuratedInstagramElogios(queue.items).length,
  0,
  'Pending queue items without source/consent/photo must never render publicly'
);

const syntheticCases = [
  { id: 'pending', status: 'pending', consentRecorded: true, source: 'instagram_comment', displayName: 'A', text: 'Bom', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: 'https://example.invalid/a.jpg' },
  { id: 'rejected', status: 'rejected', consentRecorded: true, source: 'instagram_comment', displayName: 'B', text: 'Bom', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: 'https://example.invalid/b.jpg' },
  { id: 'no-consent', status: 'approved', consentRecorded: false, source: 'instagram_comment', displayName: 'C', text: 'Bom', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: 'https://example.invalid/c.jpg' },
  { id: 'no-source', status: 'approved', consentRecorded: true, source: 'instagram_comment', displayName: 'D', text: 'Bom', sourceUrl: null, profilePhotoSrc: 'https://example.invalid/d.jpg' },
  { id: 'bad-source', status: 'approved', consentRecorded: true, source: 'instagram_comment', displayName: 'E', text: 'Bom', sourceUrl: 'javascript:alert(1)', profilePhotoSrc: 'https://example.invalid/e.jpg' },
  { id: 'no-photo', status: 'approved', consentRecorded: true, source: 'instagram_comment', displayName: 'F', text: 'Bom', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: null },
  { id: 'bad-photo', status: 'approved', consentRecorded: true, source: 'instagram_comment', displayName: 'G', text: 'Bom', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: '../secret.jpg' },
  { id: 'valid', status: 'approved', consentRecorded: true, source: 'instagram_comment', displayName: 'Kaylane', text: 'Trabalho impecável', sourceUrl: 'https://www.instagram.com/p/test/', profilePhotoSrc: 'https://example.invalid/k.jpg', consentDate: '2027-01-02' }
];
const filtered = testimonials.filterCuratedInstagramElogios(syntheticCases);
assert.strictEqual(filtered.length, 1, 'Only the fully curated and consented entry may pass');
assert.strictEqual(filtered[0].id, 'valid');
assert.strictEqual(filtered[0].displayName, 'Kaylane');
assert.strictEqual(filtered[0].sourceUrl, 'https://www.instagram.com/p/test/');

// 5. Admin curation screen and controller
const adminHtml = fs.readFileSync(path.join(repoRoot, 'curadoria-elogios.html'), 'utf8');
assert.match(adminHtml, /noindex,\s*nofollow/i, 'Admin curation page must be noindex, nofollow');
assert.match(adminHtml, /curadoria-elogios\.js/, 'Admin curation page must load curadoria-elogios.js');
assert.match(adminHtml, /id="curadoria-list"/, 'Admin curation page must contain #curadoria-list');
assert.ok(!familyPattern.test(adminHtml), 'Admin curation page must not contain family labels');

const curadoria = require(path.join(repoRoot, 'assets/js/curadoria-elogios.js'));
const blockedApprove = curadoria.applyDecision(kaylane, 'approved', {});
assert.strictEqual(blockedApprove.ok, false, 'Approving Kaylane without source/photo/consent must fail');
assert.strictEqual(blockedApprove.item.status, 'pending', 'Failed approval must remain pending');
assert.ok(blockedApprove.missing.length >= 3, 'Missing fields must be reported');

const rejectedJose = curadoria.applyDecision(jose, 'rejected', {});
assert.strictEqual(rejectedJose.ok, true);
assert.strictEqual(rejectedJose.item.status, 'rejected');

const approvedSynthetic = curadoria.applyDecision(kaylane, 'approved', {
  sourceUrl: 'https://www.instagram.com/p/test/',
  profilePhotoSrc: 'https://example.invalid/k.jpg',
  consentRecorded: true,
  consentDate: '2027-01-02'
});
assert.strictEqual(approvedSynthetic.ok, true);
assert.strictEqual(approvedSynthetic.item.status, 'approved');

console.log('OK: Issue #182 Instagram elogios flag OFF, hidden section, Kaylane/José queue without family labels, admin curation screen, and strict gating verified.');
