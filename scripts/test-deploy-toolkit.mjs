/**
 * [PT-BR]: Testes automatizados do kit de deploy (sintaxe bash/node, paridade de allowlist entre deploy-admin.sh e admin-proxy-worker.js).
 * [EN-GB]: Automated tests for the deploy toolkit (bash/node syntax, allowlist parity between deploy-admin.sh and admin-proxy-worker.js).
 * [AI-CTX]:
 * @llm-context: Test suite at scripts/test-deploy-toolkit.mjs validating scripts/deploy-admin.sh and cloudflare/admin-proxy-worker.js.
 * @llm-invariant: Zero secrets, zero network calls; fails if Worker and Nginx allowlists diverge or non-allowlisted paths return non-404.
 * @llm-security: Verifies no-store/noindex headers and safety gate enforcement in --dry-run mode.
 */

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

import worker, { ALLOWED_API_PREFIXES, isAllowedPath } from '../cloudflare/admin-proxy-worker.js';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const deployScript = path.join(repoRoot, 'scripts', 'deploy-admin.sh');
const workerScript = path.join(repoRoot, 'cloudflare', 'admin-proxy-worker.js');

// 1. Parse ALLOWED_API_PREFIXES from scripts/deploy-admin.sh
const shContent = fs.readFileSync(deployScript, 'utf8');
const match = shContent.match(/ALLOWED_API_PREFIXES=\(([\s\S]*?)\)/);
assert.ok(match, 'ALLOWED_API_PREFIXES block must exist in scripts/deploy-admin.sh');
const shPrefixes = [...match[1].matchAll(/"([^"]+)"/g)].map((m) => m[1]);

assert.deepEqual(
  shPrefixes,
  ALLOWED_API_PREFIXES,
  'Nginx ALLOWED_API_PREFIXES and Worker ALLOWED_API_PREFIXES must match exactly'
);

// 2. Verify allowlist accepts expected dashboard routes and rejects unknown paths
const shouldAllow = [
  '/api/v1/auth/login',
  '/api/v1/auth/me',
  '/api/v1/auth/logout',
  '/api/v1/users',
  '/api/v1/users/123/deactivate',
  '/api/v1/admin/vault/status',
  '/api/v1/admin/vault/entries',
  '/api/v1/admin/vault/entries/infinitepay/api_key',
  '/api/v1/whatsapp/conversations',
  '/api/v1/whatsapp/conversations/abc',
  '/api/v1/finance/accounts',
  '/api/v1/finance/transactions',
  '/api/v1/booking/reservations',
  '/api/v1/catalogo/auditoria',
  '/api/v1/galleries/g1/media',
  '/api/v1/jobs',
  '/api/v1/jobs/j1/transition',
  '/api/v1/study/queue',
];

for (const p of shouldAllow) {
  assert.equal(isAllowedPath(p), true, `Expected path to be allowed: ${p}`);
}

const shouldBlock = [
  '/api/v1/unknown',
  '/api/v1/whatsapp/webhook',
  '/api/v1/internal/debug',
  '/api/publico/catalogo',
  '/admin/',
  '/',
];

for (const p of shouldBlock) {
  assert.equal(isAllowedPath(p), false, `Expected path to be blocked: ${p}`);
}

// 3. Verify Worker returns 404 with no-store/noindex for disallowed path
const blockedRes = await worker.fetch(
  new Request('https://tenorio.fot.br/api/v1/unknown', { method: 'GET' }),
  { ORIGIN_HOST: 'origin.example.test', ORIGIN_SECRET: 'dummy-test-only' }
);
assert.equal(blockedRes.status, 404);
assert.equal(blockedRes.headers.get('Cache-Control'), 'no-store');
assert.match(blockedRes.headers.get('X-Robots-Tag') || '', /noindex/);

// 4. Verify scripts/deploy-admin.sh passes bash -n and --dry-run
execFileSync('bash', ['-n', deployScript], { stdio: 'inherit' });
const dryRunOut = execFileSync('bash', [deployScript, '--dry-run'], { encoding: 'utf8' });
assert.match(dryRunOut, /ROLLBACK COMMANDS/);
assert.match(dryRunOut, /pg_restore --list/);
assert.match(dryRunOut, /sha256sum/);

// 5. Verify Worker passes node --check
execFileSync('node', ['--check', workerScript], { stdio: 'inherit' });

console.log(
  `OK: test-deploy-toolkit passed (${ALLOWED_API_PREFIXES.length} allowlisted prefixes, ${shouldAllow.length} allowed checks, ${shouldBlock.length} blocked checks).`
);
