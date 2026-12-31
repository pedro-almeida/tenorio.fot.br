/*
[PT-BR]: Teste automatizado leve do checklist móvel/cofre/Calendar/Postpone (#137) validando seções obrigatórias, ausência de segredos e coerência entre registry e UI.
[EN-GB]: Lightweight automated test for the mobile/vault/Calendar/Postpone checklist (#137) checking required sections, zero secret patterns, and registry/UI coherence.
[AI-CTX]:
@llm-context: Verification script at scripts/test-admin-mobile-checklist.mjs supporting issue #137.
@llm-invariant: Read-only static assertions; zero network calls, zero real secrets, zero fake mobile validation.
@llm-workflow: Verifies checklist structure, Mozok header, vault 6-integration/12-field parity, and narrow-viewport CSS guards.
*/

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');

const checklistPath = path.join(repoRoot, 'docs/admin-mobile-vault-calendar-postpone-checklist.md');
const checklist = fs.readFileSync(checklistPath, 'utf8');

// 1. Trilingual Mozok header
for (const tag of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:', '@llm-workflow:']) {
  assert.ok(checklist.includes(tag), `checklist must include Mozok tag: ${tag}`);
}

// 2. All 8 required sections + status + placeholders + child issues
const requiredMarkers = [
  'PENDENTE PEDRO',
  '## 1. Pré-condições e regras de segurança/redação',
  '## 2. Sessão do admin no celular',
  '## 3. Telas do admin no celular',
  '## 4. Coerência do cofre (sem revelar valores)',
  '## 5. Preenchimento Calendar e Postpone (SOMENTE por Pedro)',
  '## 6. Critérios passa/falha e tabela de evidência redigida',
  '## 7. Como abrir issue filha para cada defeito encontrado',
  '## 8. Decisão final do Pedro e o que falta para fechar a `#137`',
  'Refs #137',
  '<PREENCHER_SO_NO_COFRE_POR_PEDRO>',
  '#145',
  '#146'
];
for (const marker of requiredMarkers) {
  assert.ok(checklist.includes(marker), `checklist missing required marker: ${marker}`);
}

// 3. Zero secret patterns or Tailscale CGNAT IPs
const forbiddenPatterns = [
  /sk-[A-Za-z0-9]{16,}/,
  /inchk_[A-Za-z0-9_-]{8,}/,
  /AIza[0-9A-Za-z_-]{20,}/,
  /ghp_[A-Za-z0-9]{20,}/,
  /AKIA[0-9A-Z]{16}/,
  /EAA[A-Za-z0-9]{20,}/,
  /\b100\.(?:6[4-9]|[7-9]\d|1[01]\d|12[0-7])\.\d{1,3}\.\d{1,3}\b/
];
for (const rx of forbiddenPatterns) {
  assert.ok(!rx.test(checklist), `checklist matched forbidden secret/IP pattern: ${rx}`);
}

// 4. Vault registry parity: backend/src/vault/models.rs vs dashboard.js vs checklist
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
  assert.ok(checklist.includes(`\`${integration}\``), `checklist missing integration ${integration}`);
  assert.ok(checklist.includes(`\`${fieldName}\``), `checklist missing fieldName ${fieldName}`);
}

// 5. Narrow-viewport CSS guard + stale comment check
const dashboardCss = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.css'), 'utf8');
assert.ok(!dashboardCss.includes('DEPOIS (7 fields)'), 'stale DEPOIS (7 fields) comment must not remain');
assert.ok(dashboardCss.includes('DEPOIS (8 fields)'), 'CSS must document DEPOIS (8 fields)');
const minMaxGuards = dashboardCss.match(/minmax\(min\(100%, 280px\), 1fr\)/g) || [];
assert.ok(minMaxGuards.length >= 2, 'dashboard.css must guard .panel-card-grid and .vault-grid-depois with min(100%, 280px)');

console.log('OK: test-admin-mobile-checklist passed (8 sections, zero secrets, 6 integrations / 12 fields parity, narrow-viewport CSS guards verified).');
