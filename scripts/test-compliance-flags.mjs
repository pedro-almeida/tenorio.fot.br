#!/usr/bin/env node
/*
[PT-BR]: Testes automatizados das feature flags de compliance (sempre OFF em produção) e isolamento do rascunho NÃO PUBLICAR.
[EN-GB]: Automated tests for default-OFF compliance feature flags, local-only override, and isolation of the NÃO PUBLICAR draft.
[AI-CTX]:
@llm-context: Standalone Node.js test script at scripts/test-compliance-flags.mjs run in CI.
@llm-invariant: Verifies ageGuardianSkeletonEnabled and publicIdentificationSkeletonEnabled stay false in production, publicIdentificationParams stay empty, and docs/rascunho-interno/arrependimento-nao-publicar.md is never linked publicly.
@llm-governance: Enforces issue #124 default-OFF skeleton and zero-real-data invariants.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const require = createRequire(import.meta.url);

const mainJs = require(path.join(repoRoot, 'assets/js/main.js'));

// 1. Default-OFF flags and empty public identification params in SITE_CONFIG
assert.strictEqual(
  mainJs.SITE_CONFIG.ageGuardianSkeletonEnabled,
  false,
  'SITE_CONFIG.ageGuardianSkeletonEnabled must default to false'
);
assert.strictEqual(
  mainJs.SITE_CONFIG.publicIdentificationSkeletonEnabled,
  false,
  'SITE_CONFIG.publicIdentificationSkeletonEnabled must default to false'
);
assert.deepStrictEqual(
  mainJs.SITE_CONFIG.publicIdentificationParams,
  { legalName: '', taxId: '', address: '', email: '' },
  'SITE_CONFIG.publicIdentificationParams must remain empty strings'
);

// 2. Local-only override works ONLY on localhost / 127.0.0.1 and is ignored on production hosts
assert.deepStrictEqual(
  mainJs.resolveComplianceFlags(mainJs.SITE_CONFIG, { hostname: 'tenorio.fot.br', search: '' }),
  { ageGuardianSkeletonEnabled: false, publicIdentificationSkeletonEnabled: false },
  'Production host with no query must keep both flags OFF'
);
assert.deepStrictEqual(
  mainJs.resolveComplianceFlags(mainJs.SITE_CONFIG, { hostname: 'tenorio.fot.br', search: '?local_flag_age_guardian=1' }),
  { ageGuardianSkeletonEnabled: false, publicIdentificationSkeletonEnabled: false },
  'Production host must IGNORE local_flag_age_guardian query override'
);
assert.deepStrictEqual(
  mainJs.resolveComplianceFlags(mainJs.SITE_CONFIG, { hostname: 'localhost', search: '?local_flag_age_guardian=1' }),
  { ageGuardianSkeletonEnabled: true, publicIdentificationSkeletonEnabled: false },
  'localhost with ?local_flag_age_guardian=1 must enable ONLY age/guardian skeleton'
);
assert.deepStrictEqual(
  mainJs.resolveComplianceFlags(mainJs.SITE_CONFIG, { hostname: '127.0.0.1', search: '?local_flag_age_guardian=1' }),
  { ageGuardianSkeletonEnabled: true, publicIdentificationSkeletonEnabled: false },
  '127.0.0.1 with ?local_flag_age_guardian=1 must enable ONLY age/guardian skeleton'
);

// 3. Verify index.html skeletons are hidden by default and contain zero inputs/forms
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const ageMatch = indexHtml.match(/<div\s+id="skeleton-age-guardian"[^>]*>([\s\S]*?)<\/div>/);
assert.ok(ageMatch, '#skeleton-age-guardian must exist in index.html');
assert.match(ageMatch[0], /\bhidden\b/, '#skeleton-age-guardian must have hidden attribute');
assert.doesNotMatch(ageMatch[1], /<(?:input|select|textarea|form)\b/i, '#skeleton-age-guardian must not collect data');

const pubIdMatch = indexHtml.match(/<div\s+id="skeleton-public-id"[^>]*>([\s\S]*?)<\/div>/);
assert.ok(pubIdMatch, '#skeleton-public-id must exist in index.html');
assert.match(pubIdMatch[0], /\bhidden\b/, '#skeleton-public-id must have hidden attribute');
assert.doesNotMatch(pubIdMatch[1], /<(?:input|select|textarea|form)\b/i, '#skeleton-public-id must not collect data');
assert.doesNotMatch(pubIdMatch[1], /\d{2}\.\d{3}\.\d{3}\/\d{4}-\d{2}/, '#skeleton-public-id must not contain a CNPJ');
assert.doesNotMatch(pubIdMatch[1], /\d{3}\.\d{3}\.\d{3}-\d{2}/, '#skeleton-public-id must not contain a CPF');
assert.doesNotMatch(indexHtml, /PLACEHOLDER INTERNO/i, 'index.html must not expose PLACEHOLDER INTERNO');
assert.doesNotMatch(indexHtml, /\bPENDENTE\b/i, 'index.html must not expose PENDENTE');

// 4. Verify mock DOM hydration toggles hidden properly
function createMockDoc() {
  const ageEl = { hidden: true };
  const pEl = { textContent: '' };
  const idEl = { hidden: true, querySelector: () => pEl };
  return {
    ageEl,
    idEl,
    pEl,
    getElementById: (id) => (id === 'skeleton-age-guardian' ? ageEl : id === 'skeleton-public-id' ? idEl : null)
  };
}

const prodDoc = createMockDoc();
mainJs.hydrateComplianceSkeletons(mainJs.SITE_CONFIG, prodDoc, { hostname: 'tenorio.fot.br', search: '?local_flag_age_guardian=1' });
assert.strictEqual(prodDoc.ageEl.hidden, true, 'age skeleton must stay hidden in prod');
assert.strictEqual(prodDoc.idEl.hidden, true, 'public ID skeleton must stay hidden in prod');

const localDoc = createMockDoc();
mainJs.hydrateComplianceSkeletons(mainJs.SITE_CONFIG, localDoc, { hostname: 'localhost', search: '?local_flag_age_guardian=1' });
assert.strictEqual(localDoc.ageEl.hidden, false, 'age skeleton must show locally with query flag');
assert.strictEqual(localDoc.idEl.hidden, true, 'public ID skeleton must stay hidden locally');

// 5. Verify internal docs (NÃO PUBLICAR draft and checklist) are REMOVED from the legacy Pages root
// and NOT referenced by any public artifact.
const removedInternalPaths = [
  'docs/rascunho-interno/arrependimento-nao-publicar.md',
  'docs/rascunho-interno',
  'docs/checklist-lancamento.md'
];
for (const rel of removedInternalPaths) {
  const full = path.join(repoRoot, rel);
  assert.ok(!fs.existsSync(full), `Internal doc must NOT exist in legacy Pages root: ${rel}`);
}

const publicArtifacts = [
  'index.html',
  '404.html',
  'galeria.html',
  'linktree.html',
  'privacidade.html',
  'termos.html',
  'svitanok.html',
  'svitlo.html',
  'piloto-inbound.html',
  'sitemap.xml',
  'robots.txt'
];
for (const rel of publicArtifacts) {
  const full = path.join(repoRoot, rel);
  if (!fs.existsSync(full)) continue;
  const content = fs.readFileSync(full, 'utf8');
  assert.ok(
    !content.includes('arrependimento-nao-publicar') &&
      !content.includes('rascunho-interno') &&
      !content.includes('checklist-lancamento'),
    `Public file ${rel} must NOT reference removed internal docs`
  );
}

console.log('OK: compliance flags, hidden skeletons, local-only override, and internal docs removal verified.');
