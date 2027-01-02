/**
 * [PT-BR]: Guarda automatizada do template Nginx de borda pública mínima (issue #132): impede segredos versionados, IPs/hosts vivos inventados, gates ligados e regressão de rollback/nginx -t no runbook.
 * [EN-GB]: Automated guard for the minimal public-edge Nginx template (issue #132): prevents versioned secrets, invented live IPs/hosts, enabled gates, and rollback/nginx -t regressions in the runbook.
 * [AI-CTX]:
 * @llm-context: Standalone Node.js test script at scripts/test-nginx-public-edge.mjs run in CI.
 * @llm-invariant: Zero network calls, zero secrets; fails if any secret pattern, wildcard listen, alias directive, active autentique-test proxy, or enabled safety gate appears.
 * @llm-security: Enforces trilingual Mozok headers, default-deny 404 on api-admin, explicit 404 denies for admin/infra/vault, and secret-free log grep verification guidance.
 */

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

const templatePath = path.join(repoRoot, 'infra/nginx/public-edge-minimal.conf.template');
const runbookPath = path.join(repoRoot, 'docs/runbooks/nginx-public-edge-persist.md');
const envExamplePath = path.join(repoRoot, '.env.example');

for (const filePath of [templatePath, runbookPath, envExamplePath]) {
  assert.ok(fs.existsSync(filePath), `Expected file to exist: ${path.relative(repoRoot, filePath)}`);
}

const template = fs.readFileSync(templatePath, 'utf8');
const runbook = fs.readFileSync(runbookPath, 'utf8');
const envExample = fs.readFileSync(envExamplePath, 'utf8');

// 1. Trilingual Mozok headers on new files
const mozokMarkers = ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:', '@llm-security:'];
for (const [label, content] of [
  ['nginx public-edge template', template],
  ['nginx public-edge runbook', runbook],
]) {
  for (const marker of mozokMarkers) {
    assert.ok(content.includes(marker), `Missing Mozok marker "${marker}" in ${label}`);
  }
}

// 2. Zero secrets, zero Tailscale hostnames, and zero invented live IPv4 literals in active directives
const secretRe =
  /(ghp_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9]{20,}|tskey-[A-Za-z0-9-]{10,}|ORIGIN_SECRET\s*=\s*['"][^'"]+['"]|AUTENTIQUE_WEBHOOK_TEST_SECRET\s*=\s*[0-9a-f]{32,})/i;
for (const [label, content] of [
  ['nginx public-edge template', template],
  ['nginx public-edge runbook', runbook],
]) {
  assert.ok(!secretRe.test(content), `${label} must not contain any secret`);
  assert.ok(!/ts\.net/i.test(content), `${label} must not expose any Tailscale hostname (.ts.net)`);
}

// 3. Template structural & security invariants (uncommented lines only)
const uncommented = template.replace(/#.*$/gm, '');
assert.ok(!/\balias\s+/m.test(uncommented), 'Template must not contain alias directives');
assert.ok(
  !/^\s*listen\s+(0\.0\.0\.0|\*|\[::\]|80|443)\b/m.test(uncommented),
  'Template must not use wildcard listen 80/443 or 0.0.0.0/[::]'
);
assert.ok(
  !/^\s*listen\s+\d{1,3}(?:\.\d{1,3}){3}/m.test(uncommented),
  'Template must use <PUBLIC_IPV4> placeholder instead of a hardcoded IPv4 address'
);
assert.ok(
  !/^\s*proxy_pass\s+/m.test(uncommented),
  'Template must keep proxy_pass commented/disabled until live config validation completes'
);

for (const placeholder of [
  '<PUBLIC_IPV4>',
  '<PUBLIC_IPV6>',
  '<PUBLIC_SITE_HOST>',
  '<API_ADMIN_HOST>',
  '<TLS_CERT_PATH>',
  '<TLS_KEY_PATH>',
  '<SITE_WEB_ROOT>',
]) {
  assert.ok(uncommented.includes(placeholder), `Template must keep explicit placeholder ${placeholder}`);
}

for (const deniedRoute of [
  'location = /admin',
  'location ^~ /admin/',
  'location = /painel',
  'location = /painel.html',
  'location ^~ /infra/',
  'location ^~ /api/v1/admin/',
  'location ^~ /api/v1/admin/vault/',
  'location = /api/v1/mailflow',
  'location ^~ /api/v1/mailflow/',
]) {
  assert.ok(uncommented.includes(deniedRoute), `Template must explicitly deny ${deniedRoute}`);
}

assert.ok(
  /location\s+\/\s*\{\s*return\s+404;\s*\}/m.test(uncommented),
  'api-admin edge block must fail closed with location / { return 404; }'
);
assert.ok(uncommented.includes('no-store'), 'Template must set Cache-Control no-store on api-admin');
assert.ok(uncommented.includes('noindex'), 'Template must set X-Robots-Tag noindex on api-admin');

// 4. All related gates in .env.example MUST remain false
const mustBeFalseGates = [
  'AUTENTIQUE_WEBHOOK_TEST_ENABLED',
  'AUTENTIQUE_ENABLED',
  'BOOKING_PUBLIC_ENABLED',
  'INFINITEPAY_ENABLED',
  'INFINITEPAY_TEST_LINK_ENABLED',
  'WHATSAPP_LIVE_SEND_ENABLED',
  'DELIVERY_EMAIL_ENABLED',
  'POSTPONE_AUTO_PUBLISH',
  'EXPIRATION_SWEEP_ENABLED',
];
for (const gate of mustBeFalseGates) {
  const re = new RegExp(`^${gate}=false$`, 'm');
  assert.ok(re.test(envExample), `.env.example must keep ${gate}=false`);
}

// 5. Runbook acceptance checks
for (const requiredPhrase of [
  'PENDING LIVE CONFIG VALIDATION',
  'SHA256SUMS',
  'Rollback',
  'nginx -t',
  'systemctl reload nginx',
  'site=200',
  '404',
  'sensitive_log_hits=0',
  'grep -cE',
  '#132',
]) {
  assert.ok(runbook.includes(requiredPhrase), `Runbook must include required section/check: ${requiredPhrase}`);
}

console.log(
  `OK: test-nginx-public-edge passed (Mozok headers, zero secrets, ${mustBeFalseGates.length} gates false, placeholders preserved, rollback/nginx -t/200/404/grep-0 verified).`
);
