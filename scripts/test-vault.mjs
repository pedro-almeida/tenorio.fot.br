/*
[PT-BR]: Testes sintéticos do cofre administrativo de integrações (Frente 4) verificando ausência de vazamento em logs, respostas HTTP, erros de SDK e arquivos rastreados no Git.
[EN-GB]: Synthetic tests for the owner-only admin integrations vault (Front 4) verifying zero secret leaks in logs, HTTP responses, SDK errors, and tracked Git files.
[AI-CTX]:
@llm-context: Verification script at scripts/test-vault.mjs for Front 4 (feat/admin-integrations-vault).
@llm-invariant: Uses only synthetic placeholder tokens; zero real secrets, zero client PII, zero outbound network calls.
@llm-security: Asserts AEAD envelope migration schema, write-only password UI, CONFIGURED/MISSING status masking, secret redaction, CSRF/step-up headers, and gates OFF.
*/

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { execSync } from 'node:child_process';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(new URL(import.meta.url).pathname), '..');

const {
  VAULT_INTEGRATIONS,
  VAULT_SECURITY_POLICY,
  SHADOW_MODE_GATES,
  isOutboundSendAllowed,
  maskVaultStatus,
  redactVaultSecrets,
  buildVaultWritePayload,
  isValidHttpsUrl,
  formatInfinitePayTestLinkError,
  createDashboardApiClient
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));

// 1. All 6 required integrations & security policy invariants
assert.deepStrictEqual(
  VAULT_INTEGRATIONS,
  ['infinitepay', 'whatsapp_meta', 'autentique', 'google_calendar', 'postpone', 'ai'],
  'vault must support exactly the 6 required integrations'
);
assert.strictEqual(VAULT_SECURITY_POLICY.ownerOnly, true);
assert.strictEqual(VAULT_SECURITY_POLICY.tailnetOnly, true);
assert.strictEqual(VAULT_SECURITY_POLICY.kekSource, 'server_env_only');
assert.strictEqual(VAULT_SECURITY_POLICY.uniqueNoncePerWrite, true);
assert.strictEqual(VAULT_SECURITY_POLICY.csrfRequired, true);
assert.strictEqual(VAULT_SECURITY_POLICY.stepUpReauthRequired, true);
assert.strictEqual(VAULT_SECURITY_POLICY.zeroizePlaintextAfterUse, true);
assert.strictEqual(VAULT_SECURITY_POLICY.allSendGatesOff, true);
assert.strictEqual(VAULT_SECURITY_POLICY.humanApprovalRequired, true);
assert.strictEqual(isOutboundSendAllowed(SHADOW_MODE_GATES), false);

// 2. Status masking returns only CONFIGURED / MISSING and at most last 4 chars
const syntheticSecret = 'SYNTH_TEST_TOKEN_9f8e7d6c_4321';
const configured = maskVaultStatus({
  integration: 'infinitepay',
  field_name: 'api_token',
  configured: true,
  last4: '4321',
  key_version: 1,
  secret_value: syntheticSecret
});
assert.strictEqual(configured.status, 'CONFIGURED');
assert.strictEqual(configured.last4, '4321');
assert.ok(!JSON.stringify(configured).includes(syntheticSecret), 'masked status must never leak secret value');

const missing = maskVaultStatus({ integration: 'postpone', field_name: 'api_token', configured: false, last4: '9999' });
assert.strictEqual(missing.status, 'MISSING');
assert.strictEqual(missing.last4, null);

// 3. Redaction across logs, HTTP responses, and SDK errors
const simulatedLog = `vault_event integration=ai secret=${syntheticSecret}`;
const simulatedHttp = JSON.stringify({ error: 'upstream rejected', token: syntheticSecret });
const simulatedSdkErr = `SDKError: unauthorized header Bearer ${syntheticSecret}`;
for (const sample of [simulatedLog, simulatedHttp, simulatedSdkErr]) {
  const redacted = redactVaultSecrets(sample, [syntheticSecret]);
  assert.ok(!redacted.includes(syntheticSecret), 'redactVaultSecrets must strip synthetic secret');
  assert.ok(redacted.includes('[REDACTED]'), 'redactVaultSecrets must insert [REDACTED]');
}

// 4. Write payload validation
assert.throws(() => buildVaultWritePayload('unknown_vendor', 'token', syntheticSecret));
const payload = buildVaultWritePayload('ai', 'api_key', syntheticSecret);
assert.strictEqual(payload.integration, 'ai');
assert.strictEqual(payload.field_name, 'api_key');

const pendingVaultFields = [
  ['google_calendar', 'client_id'],
  ['google_calendar', 'client_secret'],
  ['google_calendar', 'refresh_token'],
  ['postpone', 'api_token']
];
for (const [integration, fieldName] of pendingVaultFields) {
  const pendingPayload = buildVaultWritePayload(integration, fieldName, syntheticSecret);
  assert.strictEqual(pendingPayload.integration, integration);
  assert.strictEqual(pendingPayload.field_name, fieldName);
  assert.strictEqual(pendingPayload.secret_value, syntheticSecret);

  for (const invalidSecret of ['', '   ', null, undefined]) {
    assert.throws(
      () => buildVaultWritePayload(integration, fieldName, invalidSecret),
      (err) => {
        assert.ok(err instanceof Error);
        assert.ok(!err.message.includes(syntheticSecret), 'error must not leak secrets');
        return true;
      },
      `expected empty/invalid secret rejection for ${integration}:${fieldName}`
    );
  }
}

for (const invalidField of ['', '   ', 'bad field!', 'UPPERCASE', 'field-with-dash', 'a'.repeat(65)]) {
  assert.throws(
    () => buildVaultWritePayload('google_calendar', invalidField, syntheticSecret),
    (err) => {
      assert.ok(err instanceof Error);
      assert.ok(!err.message.includes(syntheticSecret), 'error must not leak secrets');
      return true;
    },
    `expected invalid fieldName rejection for ${JSON.stringify(invalidField)}`
  );
}

// 5. Mocked API client verification (CSRF + step-up headers, read-only test mode, zero outbound sends)
const calls = [];
const originalFetch = global.fetch;
global.fetch = async (url, init = {}) => {
  calls.push({ url: String(url), method: String(init.method || 'GET').toUpperCase(), headers: init.headers || {}, body: init.body });
  return { ok: true, status: 200, headers: { get: () => 'application/json' }, text: async () => '{"entries":[]}' };
};
try {
  const client = createDashboardApiClient('http://127.0.0.1:8080');
  await client.listVaultStatus();
  await client.upsertVaultSecret(payload, 'csrf-syn-1');
  await client.deleteVaultSecret('ai', 'api_key', 'csrf-syn-1');
  await client.testVaultConnectionReadOnly('ai');
  await client.listVaultAudit();
  await client.createInfinitePayTestLink('csrf-syn-1');
} finally {
  global.fetch = originalFetch;
}
assert.strictEqual(calls.length, 6);
assert.strictEqual(calls[0].method, 'GET');
assert.strictEqual(calls[1].method, 'PUT');
assert.strictEqual(calls[1].headers['X-CSRF-Token'], 'csrf-syn-1');
assert.strictEqual(calls[1].headers['X-Step-Up-Token'], undefined);
assert.strictEqual(calls[2].method, 'DELETE');
assert.strictEqual(calls[2].headers['X-CSRF-Token'], 'csrf-syn-1');
assert.strictEqual(calls[2].headers['X-Step-Up-Token'], undefined);
assert.strictEqual(calls[3].method, 'POST');
assert.ok(String(calls[3].body).includes('"mode":"read_only"'), 'connection test must declare read_only mode');
assert.strictEqual(calls[4].method, 'GET');
assert.strictEqual(calls[5].method, 'POST');
assert.ok(calls[5].url.endsWith('/api/v1/admin/vault/infinitepay/test-link'), 'test-link must call infinitepay test-link endpoint');
assert.strictEqual(calls[5].headers['X-CSRF-Token'], 'csrf-syn-1');
assert.strictEqual(calls[5].body, undefined, 'test-link POST must send no body');

// 6. UI V4 fixed-field vault (no free-text Campo, no step-up) and Svitlo modal in infra/tailnet/admin/index.html
const painelHtml = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/index.html'), 'utf8');
assert.ok(painelHtml.includes('id="secao-vault"'));
assert.ok(painelHtml.includes('id="vault-group-agora"'));
assert.ok(painelHtml.includes('id="vault-group-depois"'));
assert.ok(painelHtml.includes('id="vault-modal"'));
assert.ok(!painelHtml.includes('id="vault-field-name"'), 'free-text Campo input must not exist in V4 vault');
assert.ok(!painelHtml.includes('id="vault-stepup-token"'), 'step-up input must not exist in V4 vault');
assert.ok(painelHtml.includes('Testar presença (não valida no provedor)'));

// 7. SQL migration schema checks (AEAD envelope encryption + secret-free audit table + rollback)
const migrationSql = fs.readFileSync(path.join(repoRoot, 'backend/migrations/0020_integrations_vault.sql'), 'utf8');
for (const col of ['wrapped_dek', 'dek_nonce', 'ciphertext', 'value_nonce', 'aad', 'key_version']) {
  assert.ok(migrationSql.includes(col), `migration must include ${col}`);
}
assert.ok(migrationSql.includes('[PT-BR]:') && migrationSql.includes('[EN-GB]:') && migrationSql.includes('[AI-CTX]:'));

const rollbackSql = fs.readFileSync(path.join(repoRoot, 'backend/sql/rollback/0020_integrations_vault.down.sql'), 'utf8');
assert.ok(rollbackSql.includes('DROP TABLE IF EXISTS integrations_vault_audit'));
assert.ok(rollbackSql.includes('DROP TABLE IF EXISTS integrations_vault_entries'));

const vaultRoutesRs = fs.readFileSync(path.join(repoRoot, 'backend/src/vault/routes.rs'), 'utf8');
assert.ok(vaultRoutesRs.includes('/api/v1/admin/vault/status'));
assert.ok(vaultRoutesRs.includes('/api/v1/admin/vault/entries'));
assert.ok(vaultRoutesRs.includes('/api/v1/admin/vault/test-read-only'));
assert.ok(vaultRoutesRs.includes('/api/v1/admin/vault/audit'));
assert.ok(vaultRoutesRs.includes('verify_csrf_token'));
assert.ok(!vaultRoutesRs.includes('require_csrf_and_step_up'));
assert.ok(vaultRoutesRs.includes('seal_envelope'));

const vaultSecurityRs = fs.readFileSync(path.join(repoRoot, 'backend/src/vault/security.rs'), 'utf8');
assert.ok(vaultSecurityRs.includes('AES_256_GCM'));
assert.ok(vaultSecurityRs.includes('seal_envelope'));
assert.ok(vaultSecurityRs.includes('open_envelope'));
assert.ok(vaultSecurityRs.includes('zeroize'));

const cargoToml = fs.readFileSync(path.join(repoRoot, 'backend/Cargo.toml'), 'utf8');
assert.ok(cargoToml.includes('ring = "0.17.14"'));
assert.ok(cargoToml.includes('zeroize = "1.9.2"'));

const vaultStoreRs = fs.readFileSync(path.join(repoRoot, 'backend/src/vault/store.rs'), 'utf8');
assert.ok(vaultStoreRs.includes('INSERT INTO integrations_vault_entries'));
assert.ok(vaultStoreRs.includes('ON CONFLICT (integration, field_name) DO UPDATE'));
assert.ok(vaultStoreRs.includes('DELETE FROM integrations_vault_entries'));
assert.ok(vaultStoreRs.includes('INSERT INTO integrations_vault_audit'));
assert.ok(vaultStoreRs.includes('FROM integrations_vault_audit'));
const listStatusBody = vaultStoreRs.slice(
  vaultStoreRs.indexOf('async fn list_status'),
  vaultStoreRs.indexOf('async fn get_envelope')
);
assert.ok(!/SELECT\s+[^;]*(ciphertext|wrapped_dek|dek_nonce|value_nonce)/i.test(listStatusBody), 'list_status must never select ciphertext/DEK columns');
assert.ok(vaultRoutesRs.includes('require_store(store)?'));
assert.ok(vaultRoutesRs.includes('store.list_status()'));
assert.ok(vaultRoutesRs.includes('.upsert_entry('));
assert.ok(vaultRoutesRs.includes('.delete_entry('));
assert.ok(vaultRoutesRs.includes('store.list_audit(100)'));

const routesRs = fs.readFileSync(path.join(repoRoot, 'backend/src/routes.rs'), 'utf8');
assert.ok(routesRs.includes('pub fn build_router_with_vault'));
assert.ok(routesRs.includes('vault_routes_with_store(store)'));
assert.ok(routesRs.includes('.merge(vault_router)'));
assert.ok(routesRs.includes('require_auth_and_rbac'));

const mainRs = fs.readFileSync(path.join(repoRoot, 'backend/src/main.rs'), 'utf8');
assert.ok(/PgVaultStore::new\(\s*pool\.clone\(\)/.test(mainRs));
assert.ok(mainRs.includes('build_router_with_vault'));

// 8. Documentation & separated backup/recovery check
const vaultDoc = fs.readFileSync(path.join(repoRoot, 'docs/admin-integrations-vault.md'), 'utf8');
assert.ok(vaultDoc.includes('Separated Database & Master-Key Backup'));
assert.ok(vaultDoc.includes('[PT-BR]:') && vaultDoc.includes('[EN-GB]:') && vaultDoc.includes('[AI-CTX]:'));

// 9. Tracked git files quick secret scan (zero real provider key prefixes)
const trackedFiles = execSync('git ls-files', { cwd: repoRoot, encoding: 'utf8' })
  .split('\n')
  .filter((f) => f && !f.endsWith('.png') && !f.endsWith('.webp') && !f.endsWith('.woff2') && f !== 'scripts/test-vault.mjs');
const secretRe = /\b(sk-[a-zA-Z0-9]{20,}|EAAG[a-zA-Z0-9]{20,}|AIza[0-9A-Za-z_-]{30,})\b/;
for (const rel of trackedFiles) {
  const full = path.join(repoRoot, rel);
  if (!fs.existsSync(full) || fs.statSync(full).isDirectory()) continue;
  const content = fs.readFileSync(full, 'utf8');
  assert.ok(!secretRe.test(content), `potential secret prefix detected in tracked file: ${rel}`);
}

// 10. Regression checks: 12-field honesty, error states, minimized configured cards, contrast, WhatsApp thread, and no Tailscale redirect in admin/index.html
assert.ok(!painelHtml.includes('11 campos'), 'painel.html must not hardcode 11 campos');
assert.ok(painelHtml.includes('12 campos fixos'), 'painel.html must reflect 12 fixed fields');
assert.ok(painelHtml.includes('id="whatsapp-history-panel"'), 'WhatsApp history panel must exist');
assert.ok(painelHtml.includes('id="whatsapp-draft-form"'), 'WhatsApp local draft form must exist');
assert.ok(/id="whatsapp-send-toggle"[^>]*disabled/.test(painelHtml), 'WhatsApp send toggle must default OFF and disabled (fail-closed)');
assert.ok(/id="btn-send-whatsapp-disabled"[^>]*disabled/.test(painelHtml), 'WhatsApp real send button must remain disabled');

const dashboardJs = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'), 'utf8');
assert.ok(dashboardJs.includes('SEM SESSÃO ('), 'refreshVaultStatuses must surface explicit 401/403 SEM SESSÃO state');
assert.ok(dashboardJs.includes('FALHA AO CONSULTAR'), 'refreshVaultStatuses must surface explicit FALHA AO CONSULTAR state');
assert.ok(dashboardJs.includes('if (ctrl.state === \'CONFIGURED\')'), '401/error must not reset already CONFIGURED vault fields');
assert.ok(
  dashboardJs.includes('ctrl.saveBtn.disabled = !sessionState.authenticated || !hasValue'),
  'vault saveBtn must be disabled without session or when input is empty'
);
assert.ok(
  dashboardJs.includes('ctrl.removeBtn.disabled = !sessionState.authenticated || !isConfigured'),
  'vault removeBtn must be disabled without session or when field is not configured'
);
assert.ok(
  dashboardJs.includes('testLinkBtn.disabled = true') && !dashboardJs.includes('registerSensitiveButton(testLinkBtn)'),
  'vault testLinkBtn must stay locked while gates are off'
);
assert.ok(dashboardJs.includes('refreshVaultHook = refreshVaultStatuses'), 'vault refresh must be tied to unified session refresh');
{
  const { reconcileVaultErrorState } = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
  const sample = {};
  for (let i = 1; i <= 8; i += 1) sample[`k${i}`] = 'CONFIGURED';
  for (let i = 9; i <= 12; i += 1) sample[`k${i}`] = 'MISSING';
  const reconciled = reconcileVaultErrorState(sample, { status: 401 });
  assert.strictEqual(reconciled.configuredCount, 8, '401 must preserve all 8 CONFIGURED vault fields');
  assert.strictEqual(reconciled.errorState, 'UNAUTHENTICATED');
  for (let i = 1; i <= 8; i += 1) assert.strictEqual(reconciled.entries[`k${i}`], 'CONFIGURED');
  for (let i = 9; i <= 12; i += 1) assert.strictEqual(reconciled.entries[`k${i}`], 'UNAUTHENTICATED');
}
assert.ok(dashboardJs.includes('is-collapsed'), 'configured vault cards must collapse to badge-only state');
assert.ok(
  dashboardJs.includes("ctrl.editBtn.textContent = isConfigured ? 'Editar' : 'Configurar'"),
  'vault cards must toggle Editar/Configurar label and stay closed by default'
);
assert.ok(
  dashboardJs.includes('editorWrap.hidden = true') && dashboardJs.includes('ctrl.editorWrap.hidden = !ctrl.editing'),
  'vault editors must remain closed by default for all states'
);
assert.ok(
  dashboardJs.includes('syncSaveButtonState') && dashboardJs.includes("input.addEventListener('input'"),
  'vault save button must stay disabled until a value is entered'
);
assert.ok(
  dashboardJs.includes('ctrl.removeBtn.hidden = !isConfigured') && dashboardJs.includes('removeBtn.hidden = true'),
  'vault remove button must only be shown for configured fields'
);
assert.ok(
  dashboardJs.includes("testLinkBtn.textContent = 'Gerar link de teste R$ 1,00 (requer portões ligados)'") &&
    dashboardJs.includes("testLinkBtn.setAttribute('aria-disabled', 'true')") &&
    !dashboardJs.includes('registerSensitiveButton(testLinkBtn)'),
  'InfinitePay test-link button must remain locked while gates are off'
);
assert.ok(dashboardJs.includes('urlCode.title = currentTestLinkUrl'), 'test-link displayed URL must keep full URL in title tooltip');
assert.ok(dashboardJs.includes('Testar presença no cofre?'), 'Testar presença must require modal confirmation');
assert.ok(dashboardJs.includes('updateVaultCounts'), 'vault counts must be dynamically derived from VAULT_FIXED_FIELDS');
const vaultFixedMatch = dashboardJs.match(/const VAULT_FIXED_FIELDS = \[([\s\S]*?)\];/);
assert.ok(vaultFixedMatch, 'VAULT_FIXED_FIELDS array must be defined in dashboard.js');
const vaultFixedBlock = vaultFixedMatch[1];
const entryMatches = [...vaultFixedBlock.matchAll(/integration:\s*'([^']+)'[^}]*fieldName:\s*'([^']+)'/g)];
const entryCounts = new Map();
for (const [, integration, fieldName] of entryMatches) {
  const key = `${integration}:${fieldName}`;
  entryCounts.set(key, (entryCounts.get(key) || 0) + 1);
}
for (const [integration, fieldName] of pendingVaultFields) {
  const key = `${integration}:${fieldName}`;
  assert.strictEqual(entryCounts.get(key), 1, `expected ${key} to appear exactly once in VAULT_FIXED_FIELDS`);
}
assert.ok(dashboardJs.includes('loadConversationHistory'), 'WhatsApp UI must support chronological conversation history view');

const dashboardCss = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.css'), 'utf8');
assert.ok(dashboardCss.includes('#btn-logout'), 'dashboard.css must explicitly style #btn-logout for WCAG AA contrast');
assert.ok(dashboardCss.includes('#btn-vault-test-readonly'), 'dashboard.css must explicitly style #btn-vault-test-readonly for WCAG AA contrast');
assert.ok(dashboardCss.includes('.btn-vault-remove'), 'dashboard.css must explicitly style .btn-vault-remove for WCAG AA contrast');
assert.ok(dashboardCss.includes('.vault-status-badge.is-error'), 'dashboard.css must style vault error badges');
assert.ok(dashboardCss.includes('.vault-status-badge.is-unauthenticated'), 'dashboard.css must style vault unauthenticated badges');
assert.ok(
  dashboardCss.includes('.vault-test-link-result') &&
    dashboardCss.includes('.vault-test-link-url') &&
    dashboardCss.includes('word-break: break-all') &&
    dashboardCss.includes('-webkit-line-clamp: 2'),
  'dashboard.css must wrap and truncate long generated test-link URLs inside their own card'
);
assert.ok(
  /\.vault-field-card\s*\{[^}]*min-width:\s*0;[^}]*overflow:\s*hidden;/s.test(dashboardCss),
  '.vault-field-card must constrain min-width: 0 and overflow: hidden'
);

for (const forbiddenPublicPath of [
  'painel.html',
  'admin/index.html',
  'assets/js/dashboard.js',
  'assets/css/dashboard.css'
]) {
  assert.equal(
    fs.existsSync(path.join(repoRoot, forbiddenPublicPath)),
    false,
    `${forbiddenPublicPath} must not exist in public GitHub Pages tree (tailnet-only admin)`
  );
}
assert.ok(painelHtml.includes('/admin/dashboard.css?v='), 'tailnet admin shell must load /admin/dashboard.css');
assert.ok(painelHtml.includes('/admin/dashboard.js?v='), 'tailnet admin shell must load /admin/dashboard.js');

// 11. InfinitePay R$ 1,00 test-link helpers & static checks
assert.strictEqual(isValidHttpsUrl('https://checkout.infinitepay.io/syn-test-1'), true);
assert.strictEqual(isValidHttpsUrl('http://checkout.infinitepay.io/syn-test-1'), false);
assert.strictEqual(isValidHttpsUrl('javascript:alert(1)'), false);
assert.strictEqual(isValidHttpsUrl(''), false);

const err429 = formatInfinitePayTestLinkError({ status: 429 });
assert.ok(err429.includes('429') && err429.includes('Aguarde'), '429 error must explain cooldown in pt-BR');
const err403 = formatInfinitePayTestLinkError({ status: 403 });
assert.ok(err403.includes('403') && err403.includes('desativado'), '403 error must explain gate-off/owner requirement in pt-BR');

assert.ok(dashboardJs.includes('createInfinitePayTestLink'), 'dashboard.js must expose createInfinitePayTestLink');
assert.ok(dashboardJs.includes('Gerar link de teste R$ 1,00'), 'dashboard.js must render test-link button label');
assert.ok(
  dashboardJs.includes("def.integration === 'infinitepay' && def.fieldName === 'api_key'"),
  'test-link button must be scoped strictly to infinitepay api_key card'
);
assert.ok(dashboardJs.includes('noopener noreferrer'), 'test-link anchor must include rel="noopener noreferrer"');
assert.ok(
  dashboardJs.includes('link real de R$ 1,00') && dashboardJs.includes('Nenhum envio automático'),
  'confirmation modal must warn about real R$ 1,00 link and no automatic client send'
);
assert.ok(!/\.innerHTML\b/.test(dashboardJs), 'dashboard.js must not use innerHTML');

// 12. Issue #121 vault UI polish: single open editor, hidden copy/open links, neutral loading, Autentique checklist
assert.ok(
  dashboardJs.includes('cardControlMap.forEach((other) =>') &&
    dashboardJs.includes('if (other !== ctrl && other.editing)'),
  'Bug 1: vault editBtn click must close any other open editor so max 1 is open'
);
assert.ok(
  dashboardJs.includes('copyBtn.hidden = true;') &&
    dashboardJs.includes('copyBtn.disabled = true;') &&
    dashboardJs.includes('openLink.hidden = true;'),
  'Bug 4: copy/open link controls must start hidden until a valid HTTPS URL is returned'
);
assert.ok(
  !painelHtml.includes('(0/12 configurados)') &&
    painelHtml.includes('(carregando status…)'),
  'Bug 5: index.html must show neutral loading text instead of 0/12 before vault API response'
);
assert.ok(
  dashboardJs.includes('let vaultLoaded = false;') &&
    dashboardJs.includes("state: 'LOADING'") &&
    dashboardJs.includes("badge.textContent = 'CARREGANDO'") &&
    dashboardJs.includes('vaultLoaded = true;'),
  'Bug 5: vault must start in LOADING state and only render X/12 after API response'
);
for (const expectedText of [
  'Nome',
  'URL (POST /api/booking/webhooks/autentique)',
  'JSON',
  'Documento',
  'document.finished',
  'sem campo "inativo"',
  'Autenticação Pro desativada',
  'sem segredo',
  'TODO de header HMAC',
  'AUTENTIQUE_ENABLED=false'
]) {
  assert.ok(
    dashboardJs.includes(expectedText),
    `Autentique documentary checklist must include: ${expectedText}`
  );
}

console.log(
  'OK: Front 4 admin integrations vault policy, 6 integrations, AEAD envelope migration schema, write-only password UI, status masking, secret redaction (logs/HTTP/SDK), CSRF/step-up headers, separated backup doc, tracked git secret scan, 12-field honesty, minimized cards, contrast, WhatsApp thread, InfinitePay R$ 1,00 test-link UI, URL overflow containment, and tailnet-only admin relocation verified.'
);
