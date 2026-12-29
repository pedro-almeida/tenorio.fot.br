/**
 * [PT-BR]: Testes automatizados para garantir admin exclusivo da tailnet (sem admin/index.html público, sem hostnames Tailscale, sem segredos, templates somente tailnet).
 * [EN-GB]: Automated tests for tailnet-only admin (no public admin/index.html, no Tailscale hostnames, no secrets, tailnet-only templates).
 * [AI-CTX]:
 * @llm-context: Test suite at scripts/test-admin-tailnet.mjs verifying removal of public admin/index.html and safety of infra/tailnet/ + docs/admin-tailnet.md.
 * @llm-invariant: Zero network calls, zero secrets; fails if public admin entry returns or templates bind 0.0.0.0/[::].
 * @llm-security: Enforces no-store/noindex, loopback proxy 127.0.0.1:8091, and webhook-only public vhost separation note.
 */

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

// 1. Public admin entry must be removed so GitHub Pages /admin/ returns 404
assert.equal(
  fs.existsSync(path.join(repoRoot, 'admin/index.html')),
  false,
  'admin/index.html must be removed from public GitHub Pages repo'
);

// 2. Tailnet artifacts and runbook must exist
const nginxPath = path.join(repoRoot, 'infra/tailnet/nginx-tenorio-tailnet.conf.template');
const corefilePath = path.join(repoRoot, 'infra/tailnet/Corefile.template');
const runbookPath = path.join(repoRoot, 'docs/admin-tailnet.md');

for (const filePath of [nginxPath, corefilePath, runbookPath]) {
  assert.ok(fs.existsSync(filePath), `Expected file to exist: ${filePath}`);
}

const nginx = fs.readFileSync(nginxPath, 'utf8');
const corefile = fs.readFileSync(corefilePath, 'utf8');
const runbook = fs.readFileSync(runbookPath, 'utf8');

// 3. No Tailscale hostnames (*.ts.net) and no secrets in artifacts
const secretRe = /(ghp_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9]{20,}|tskey-[A-Za-z0-9-]{10,}|ORIGIN_SECRET\s*=\s*['"][^'"]+['"])/;
for (const [label, content] of [
  ['nginx template', nginx],
  ['Corefile template', corefile],
  ['runbook', runbook],
]) {
  assert.ok(!/ts\.net/i.test(content), `${label} must not expose any Tailscale hostname (.ts.net)`);
  assert.ok(!secretRe.test(content), `${label} must not contain any secret`);
}

// 4. Nginx template must bind strictly to TAILNET_IP:443 and proxy to 127.0.0.1:8091
assert.ok(nginx.includes('listen TAILNET_IP:443 ssl'), 'Nginx template must listen on TAILNET_IP:443 ssl');
assert.ok(!/^\s*listen\s+(0\.0\.0\.0|\[\::\]|443)\b/m.test(nginx), 'Nginx template must not bind 0.0.0.0, [::], or wildcard 443');
assert.ok(nginx.includes('proxy_pass http://127.0.0.1:8091;'), 'Nginx template must proxy /api/ to 127.0.0.1:8091');
assert.ok(nginx.includes('no-store'), 'Nginx template must set Cache-Control no-store');
assert.ok(nginx.includes('noindex'), 'Nginx template must set X-Robots-Tag noindex');
assert.ok(nginx.includes('X-Requested-With'), 'Nginx template must preserve CSRF X-Requested-With header');
assert.ok(nginx.includes('Cookie'), 'Nginx template must preserve Cookie header');
assert.ok(nginx.includes('painel.html'), 'Nginx template must map /admin/ to painel.html');

// 5. CoreDNS template must bind strictly to TAILNET_IP and cover tenorio.fot.br + www
assert.ok(corefile.includes('bind TAILNET_IP'), 'Corefile template must bind only to TAILNET_IP');
assert.ok(!/bind\s+0\.0\.0\.0/.test(corefile), 'Corefile template must not bind 0.0.0.0');
assert.ok(corefile.includes('tenorio.fot.br'), 'Corefile template must answer tenorio.fot.br');
assert.ok(corefile.includes('www.tenorio.fot.br'), 'Corefile template must answer www.tenorio.fot.br');
assert.ok(/DoH/i.test(runbook) && /IPv6/i.test(runbook) && /MagicDNS/i.test(runbook), 'Runbook must document DoH/IPv6/MagicDNS caveats');
assert.ok(/exact-screen approval/i.test(runbook), 'Runbook must require Pedro exact-screen approval for Tailscale split-DNS');
assert.ok(/rollback/i.test(runbook), 'Runbook must include rollback steps');

console.log('OK: test-admin-tailnet passed (no public admin/index.html, tailnet-only templates, no ts.net hostnames, no secrets).');
