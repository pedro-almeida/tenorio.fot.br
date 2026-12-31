/*
[PT-BR]: Teste automatizado leve do admin móvel/cofre/Calendar/Postpone (#137) validando a ausência do checklist público removido, a coerência entre registry e UI e as guardas de viewport estreito.
[EN-GB]: Lightweight automated test for the mobile admin/vault/Calendar/Postpone (#137) checking that the removed public checklist stays absent, registry/UI coherence, and narrow-viewport guards.
[AI-CTX]:
@llm-context: Verification script at scripts/test-admin-mobile-checklist.mjs supporting issue #137.
@llm-invariant: Read-only static assertions; zero network calls, zero real secrets, zero fake mobile validation, and no public checklist document.
@llm-workflow: Verifies public checklist absence, vault 6-integration/12-field parity, and narrow-viewport CSS guards.
*/

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');

// 1. The operational checklist must not be published in the public repository.
const checklistPath = path.join(repoRoot, 'docs/admin-mobile-vault-calendar-postpone-checklist.md');
assert.ok(!fs.existsSync(checklistPath), 'public checklist docs/admin-mobile-vault-calendar-postpone-checklist.md must not exist');

// 2. Vault registry parity: backend/src/vault/models.rs vs dashboard.js
const vaultModelsRs = fs.readFileSync(path.join(repoRoot, 'backend/src/vault/models.rs'), 'utf8');
const { VAULT_INTEGRATIONS } = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
assert.strictEqual(VAULT_INTEGRATIONS.length, 6, 'dashboard must declare 6 vault integrations');
for (const integration of VAULT_INTEGRATIONS) {
  assert.ok(vaultModelsRs.includes(`"${integration}"`), `vault/models.rs missing integration: ${integration}`);
}

const dashboardJs = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'), 'utf8');
const fieldsMatch = dashboardJs.match(/const VAULT_FIXED_FIELDS = \[([\s\S]*?)\];/);
assert.ok(fieldsMatch, 'VAULT_FIXED_FIELDS array must exist in dashboard.js');
const fieldEntries = [...fieldsMatch[1].matchAll(/group:\s*'(agora|depois)',\s*integration:\s*'([^']+)',.*?fieldName:\s*'([^']+)'/g)];
assert.strictEqual(fieldEntries.length, 12, 'VAULT_FIXED_FIELDS must contain exactly 12 fixed fields');
const agoraCount = fieldEntries.filter((m) => m[1] === 'agora').length;
const depoisCount = fieldEntries.filter((m) => m[1] === 'depois').length;
assert.strictEqual(agoraCount, 4, 'AGORA group must have 4 fields');
assert.strictEqual(depoisCount, 8, 'DEPOIS group must have 8 fields');

for (const [, , integration, fieldName] of fieldEntries) {
  assert.ok(vaultModelsRs.includes(`"${integration}"`), `vault/models.rs missing integration ${integration}`);
  assert.ok(dashboardJs.includes(`'${fieldName}'`), `dashboard.js missing fieldName ${fieldName}`);
}

// 3. Narrow-viewport CSS guard + stale comment check
const dashboardCss = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.css'), 'utf8');
assert.ok(!dashboardCss.includes('DEPOIS (7 fields)'), 'stale DEPOIS (7 fields) comment must not remain');
assert.ok(dashboardCss.includes('DEPOIS (8 fields)'), 'CSS must document DEPOIS (8 fields)');
const minMaxGuards = dashboardCss.match(/minmax\(min\(100%, 280px\), 1fr\)/g) || [];
assert.ok(minMaxGuards.length >= 2, 'dashboard.css must guard .panel-card-grid and .vault-grid-depois with min(100%, 280px)');

console.log('OK: test-admin-mobile-checklist passed (public checklist absent, 6 integrations / 12 fields parity, narrow-viewport CSS guards verified).');
