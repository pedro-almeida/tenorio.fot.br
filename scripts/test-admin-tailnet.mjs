/**
 * [PT-BR]: Testes automatizados garantindo que o shell administrativo e seus ativos existam exclusivamente em infra/tailnet/admin/ (fora da raiz pública), sem referências públicas, mantendo galeria.html intacta.
 * [EN-GB]: Automated tests ensuring the admin shell and admin-only assets live exclusively under infra/tailnet/admin/ (out of public root/assets), with zero public references while keeping galeria.html intact.
 * [AI-CTX]:
 * @llm-context: Test suite at scripts/test-admin-tailnet.mjs verifying complete relocation of painel.html/dashboard.js/dashboard.css to infra/tailnet/admin/ and tailnet-only Nginx/CoreDNS/deploy configs.
 * @llm-invariant: Zero network calls, zero secrets; fails immediately if any admin shell/asset reappears in public root or assets/ or is referenced from public pages.
 * @llm-security: Enforces TAILNET_IP-only binds, /painel.html -> /admin/ redirect inside tailnet, /infra/ 404 block, no-store/noindex, loopback proxy 127.0.0.1:8091, and client gallery preservation.
 */

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

// 1. No admin shell or admin-only asset may exist anywhere in the public root or public assets/ tree
const forbiddenPublicPaths = [
  'painel.html',
  'admin',
  'admin/index.html',
  'assets/js/dashboard.js',
  'assets/css/dashboard.css',
];

for (const rel of forbiddenPublicPaths) {
  assert.equal(
    fs.existsSync(path.join(repoRoot, rel)),
    false,
    `Admin file/dir must NOT exist in public tree: ${rel}`
  );
}

// 2. Client gallery (galeria.html) and shared studio assets MUST stay public and intact
for (const requiredPublic of [
  'index.html',
  '404.html',
  'galeria.html',
  'assets/css/style.css',
  'assets/css/studio-tokens.css',
  'assets/css/client-gallery.css',
  'assets/js/client-gallery.js',
]) {
  assert.ok(
    fs.existsSync(path.join(repoRoot, requiredPublic)),
    `Public page/asset must remain intact: ${requiredPublic}`
  );
}

// 3. Scan every public root page, sitemap, security.txt, and every file in assets/ for forbidden admin references
function walkFiles(dir) {
  const results = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...walkFiles(full));
    } else if (/\.(html|js|css|json|xml|txt|webmanifest)$/i.test(entry.name)) {
      results.push(full);
    }
  }
  return results;
}

const rootPublicFiles = fs
  .readdirSync(repoRoot)
  .filter((name) => /\.(html|xml|webmanifest)$/i.test(name))
  .map((name) => path.join(repoRoot, name));

const publicTreeFiles = [
  ...rootPublicFiles,
  ...walkFiles(path.join(repoRoot, 'assets')),
  ...(fs.existsSync(path.join(repoRoot, '.well-known')) ? walkFiles(path.join(repoRoot, '.well-known')) : []),
];

const forbiddenPublicRefPatterns = [
  /\bpainel\.html\b/i,
  /\bdashboard\.js\b/i,
  /\bdashboard\.css\b/i,
  /infra\/tailnet\/admin/i,
  /(?:href|src)\s*=\s*["']\/?admin(?:\/|["'?#])/i,
];

for (const filePath of publicTreeFiles) {
  const rel = path.relative(repoRoot, filePath);
  const content = fs.readFileSync(filePath, 'utf8');
  for (const pattern of forbiddenPublicRefPatterns) {
    assert.ok(
      !pattern.test(content),
      `Public file ${rel} must NOT reference admin shell or admin-only assets (matched ${pattern})`
    );
  }
}

const robotsTxt = fs.readFileSync(path.join(repoRoot, 'robots.txt'), 'utf8');
assert.ok(!/\bpainel\.html\b/i.test(robotsTxt), 'robots.txt must not advertise painel.html');
assert.ok(robotsTxt.includes('Disallow: /admin/'), 'robots.txt must disallow /admin/');
assert.ok(robotsTxt.includes('Disallow: /infra/'), 'robots.txt must disallow /infra/');

// 4. Relocated admin shell and assets must exist under infra/tailnet/admin/ and use /admin/* + /assets/*
const adminHtmlPath = path.join(repoRoot, 'infra/tailnet/admin/index.html');
const adminJsPath = path.join(repoRoot, 'infra/tailnet/admin/dashboard.js');
const adminCssPath = path.join(repoRoot, 'infra/tailnet/admin/dashboard.css');
const nginxPath = path.join(repoRoot, 'infra/tailnet/nginx-tenorio-tailnet.conf.template');
const corefilePath = path.join(repoRoot, 'infra/tailnet/Corefile.template');
const runbookPath = path.join(repoRoot, 'docs/admin-tailnet.md');
const deployTailnetScript = path.join(repoRoot, 'scripts/deploy-tailnet-admin.sh');

for (const p of [adminHtmlPath, adminJsPath, adminCssPath, nginxPath, corefilePath, runbookPath, deployTailnetScript]) {
  assert.ok(fs.existsSync(p), `Expected tailnet artifact to exist: ${path.relative(repoRoot, p)}`);
}

const adminHtml = fs.readFileSync(adminHtmlPath, 'utf8');
assert.ok(adminHtml.includes('<meta name="robots" content="noindex, nofollow">'), 'Admin shell must stay noindex, nofollow');
assert.ok(adminHtml.includes('href="/assets/css/style.css?v='), 'Admin shell must load shared /assets/css/style.css');
assert.ok(adminHtml.includes('href="/assets/css/studio-tokens.css?v='), 'Admin shell must load shared /assets/css/studio-tokens.css');
assert.ok(adminHtml.includes('href="/admin/dashboard.css?v='), 'Admin shell must load /admin/dashboard.css');
assert.ok(adminHtml.includes('src="/admin/dashboard.js?v='), 'Admin shell must load /admin/dashboard.js');
assert.ok(!adminHtml.includes('assets/css/dashboard.css'), 'Admin shell must not reference old assets/css/dashboard.css');
assert.ok(!adminHtml.includes('assets/js/dashboard.js'), 'Admin shell must not reference old assets/js/dashboard.js');

// 5. No Tailscale hostnames (*.ts.net) and no secrets in tailnet configs/runbook/deploy script
const nginx = fs.readFileSync(nginxPath, 'utf8');
const corefile = fs.readFileSync(corefilePath, 'utf8');
const runbook = fs.readFileSync(runbookPath, 'utf8');
const deploySh = fs.readFileSync(deployTailnetScript, 'utf8');

const secretRe = /(ghp_[A-Za-z0-9]{20,}|sk-[A-Za-z0-9]{20,}|tskey-[A-Za-z0-9-]{10,}|ORIGIN_SECRET\s*=\s*['"][^'"]+['"])/;
for (const [label, content] of [
  ['nginx template', nginx],
  ['Corefile template', corefile],
  ['runbook', runbook],
  ['deploy-tailnet-admin.sh', deploySh],
]) {
  assert.ok(!/ts\.net/i.test(content), `${label} must not expose any Tailscale hostname (.ts.net)`);
  assert.ok(!secretRe.test(content), `${label} must not contain any secret`);
}

// 6. Nginx template must bind strictly to TAILNET_IP:443, serve /admin/ from infra/tailnet/admin/, redirect /painel.html -> /admin/, block /infra/, and proxy /api/
assert.ok(nginx.includes('listen TAILNET_IP:443 ssl'), 'Nginx template must listen on TAILNET_IP:443 ssl');
assert.ok(!/^\s*listen\s+(0\.0\.0\.0|\[\::\]|443)\b/m.test(nginx), 'Nginx template must not bind 0.0.0.0, [::], or wildcard 443');
assert.ok(/location\s*=\s*\/painel\.html\s*\{[\s\S]*?return\s+301\s+\/admin\/;/m.test(nginx), 'Nginx template must redirect /painel.html to /admin/');
assert.ok(/location\s*=\s*\/admin\s*\{[\s\S]*?return\s+301\s+\/admin\/;/m.test(nginx), 'Nginx template must redirect /admin to /admin/');
assert.ok(nginx.includes('infra/tailnet/admin/index.html'), 'Nginx template must serve /admin/ from infra/tailnet/admin/index.html');
assert.ok(nginx.includes('infra/tailnet/admin/;'), 'Nginx template must serve /admin/* assets from infra/tailnet/admin/');
assert.ok(/location\s+\^~\s+\/infra\/\s*\{\s*return\s+404;/m.test(nginx), 'Nginx template must block raw /infra/ HTTP access with 404');
assert.ok(nginx.includes('proxy_pass http://127.0.0.1:8091;'), 'Nginx template must proxy /api/ to 127.0.0.1:8091');
assert.ok(nginx.includes('no-store'), 'Nginx template must set Cache-Control no-store');
assert.ok(nginx.includes('noindex'), 'Nginx template must set X-Robots-Tag noindex');
assert.ok(nginx.includes('X-Requested-With'), 'Nginx template must preserve CSRF X-Requested-With header');
assert.ok(nginx.includes('Cookie'), 'Nginx template must preserve Cookie header');
assert.ok(nginx.includes('Set-Cookie'), 'Nginx template must pass Set-Cookie header');

// 7. CoreDNS template must bind strictly to TAILNET_IP and cover tenorio.fot.br + www
assert.ok(corefile.includes('bind TAILNET_IP'), 'Corefile template must bind only to TAILNET_IP');
assert.ok(!/bind\s+0\.0\.0\.0/.test(corefile), 'Corefile template must not bind 0.0.0.0');
assert.ok(corefile.includes('tenorio.fot.br'), 'Corefile template must answer tenorio.fot.br');
assert.ok(corefile.includes('www.tenorio.fot.br'), 'Corefile template must answer www.tenorio.fot.br');
assert.ok(/DoH/i.test(runbook) && /IPv6/i.test(runbook) && /MagicDNS/i.test(runbook), 'Runbook must document DoH/IPv6/MagicDNS caveats');
assert.ok(/exact-screen approval/i.test(runbook), 'Runbook must require Pedro exact-screen approval for Tailscale split-DNS');
assert.ok(/rollback/i.test(runbook), 'Runbook must include rollback steps');

// 8. Deploy script must pass bash -n and --dry-run
execFileSync('bash', ['-n', deployTailnetScript], { stdio: 'inherit' });
const dryOut = execFileSync('bash', [deployTailnetScript, '--dry-run', '--tailnet-ip', '100.64.0.42'], { encoding: 'utf8' });
assert.match(dryOut, /100\.64\.0\.42/);
assert.match(dryOut, /SHA256SUMS/);
assert.match(dryOut, /curl --resolve tenorio\.fot\.br:443:100\.64\.0\.42/);

console.log(
  `OK: test-admin-tailnet passed (${publicTreeFiles.length} public files scanned for zero admin leaks, galeria.html intact, tailnet-only Nginx/CoreDNS/deploy verified).`
);
