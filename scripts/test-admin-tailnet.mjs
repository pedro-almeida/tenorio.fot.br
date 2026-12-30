/**
 * [PT-BR]: Testes automatizados garantindo que o shell administrativo e seus ativos existam exclusivamente em infra/tailnet/admin/ (fora da raiz pública), sem referências públicas, sem bug de alias de arquivo em /admin/, e com pré-checagens de VPS verificadas.
 * [EN-GB]: Automated tests ensuring the admin shell and admin-only assets live exclusively under infra/tailnet/admin/ (out of public root/assets), with zero public references, no trailing-slash file-alias Nginx bug on /admin/, and verified VPS preflight checks.
 * [AI-CTX]:
 * @llm-context: Test suite at scripts/test-admin-tailnet.mjs verifying relocation of painel.html/dashboard.js/dashboard.css, Nginx /admin/ directory alias semantics, and deploy-tailnet-admin.sh preflight checks.
 * @llm-invariant: Zero network calls, zero secrets; fails immediately if any admin shell/asset reappears in public root or assets/, if /admin/ uses a file alias with index, or if preflight checks regress.
 * @llm-security: Enforces TAILNET_IP-only binds, /painel.html -> /admin/ redirect inside tailnet, /infra/ 404 block, no-store/noindex, loopback proxy 127.0.0.1:8091, and client gallery preservation.
 */

import assert from 'node:assert/strict';
import { execFileSync, spawnSync } from 'node:child_process';
import fs from 'node:fs';
import { createRequire } from 'node:module';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);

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

// 6. Nginx template regression check: FORBID `alias` on /admin/ (must use `root` + `try_files` for nginx 1.18 compatibility)
function hasAdminAliasDirective(confText) {
  const uncommented = confText.replace(/#.*$/gm, '');
  const locationBlocks = [...uncommented.matchAll(/location\s+(?:=\s*|\^~\s*|\~\*?\s*)?(\S+)\s*\{([\s\S]*?)\}/gm)];
  for (const [, locUri, body] of locationBlocks) {
    if (locUri.startsWith('/admin') && /\balias\s+[^;]+;/m.test(body)) {
      return locUri;
    }
  }
  return false;
}

// Self-test detector against both file-alias and directory-alias /admin/ regressions on nginx 1.18
assert.equal(
  Boolean(
    hasAdminAliasDirective(
      'server { index index.html; location = /admin/ { alias /opt/tenorio-projeto/infra/tailnet/admin/index.html; } }'
    )
  ),
  true,
  'Regression detector must reject file alias on = /admin/'
);
assert.equal(
  Boolean(
    hasAdminAliasDirective(
      'server { index index.html; location ^~ /admin/ { alias /opt/tenorio-projeto/infra/tailnet/admin/; index index.html; } }'
    )
  ),
  true,
  'Regression detector must reject directory alias on ^~ /admin/'
);
assert.equal(
  hasAdminAliasDirective(nginx),
  false,
  `Nginx template must NOT use alias in any /admin location (found on: ${hasAdminAliasDirective(nginx)})`
);

const nginxUncommented = nginx.replace(/#.*$/gm, '');
assert.ok(!/\balias\s+/m.test(nginxUncommented), 'Nginx template must contain zero alias directives');
assert.ok(nginxUncommented.includes('listen TAILNET_IP:443 ssl'), 'Nginx template must listen on TAILNET_IP:443 ssl');
assert.ok(!/^\s*listen\s+(0\.0\.0\.0|\[\::\]|443)\b/m.test(nginxUncommented), 'Nginx template must not bind 0.0.0.0, [::], or wildcard 443');
assert.ok(/location\s*=\s*\/painel\.html\s*\{[\s\S]*?return\s+301\s+\/admin\/;/m.test(nginxUncommented), 'Nginx template must redirect /painel.html to /admin/');
assert.ok(/location\s*=\s*\/admin\s*\{[\s\S]*?return\s+301\s+\/admin\/;/m.test(nginxUncommented), 'Nginx template must redirect /admin to /admin/');
assert.ok(!/location\s*=\s*\/admin\/\s*\{/m.test(nginxUncommented), 'Nginx template must not define an exact = /admin/ block');
assert.ok(
  /location\s+\^~\s+\/admin\/\s*\{[\s\S]*?root\s+\/opt\/tenorio\/tenorio\.fot\.br\/infra\/tailnet;[\s\S]*?index\s+index\.html;[\s\S]*?try_files\s+\$uri\s+\$uri\/\s+=404;[\s\S]*?default_type\s+text\/html;[\s\S]*?autoindex\s+off;/m.test(
    nginxUncommented
  ),
  'Nginx template must serve /admin/ and /admin/* via root .../infra/tailnet + index index.html + try_files $uri $uri/ =404 + default_type text/html + autoindex off'
);
assert.ok(/location\s+\^~\s+\/infra\/\s*\{\s*return\s+404;/m.test(nginxUncommented), 'Nginx template must block raw /infra/ HTTP access with 404');
assert.ok(nginxUncommented.includes('proxy_pass http://127.0.0.1:8091;'), 'Nginx template must proxy /api/ to 127.0.0.1:8091');
assert.ok(nginxUncommented.includes('no-store'), 'Nginx template must set Cache-Control no-store');
assert.ok(nginxUncommented.includes('noindex'), 'Nginx template must set X-Robots-Tag noindex');
assert.ok(nginxUncommented.includes('X-Requested-With'), 'Nginx template must preserve CSRF X-Requested-With header');
assert.ok(nginxUncommented.includes('Cookie'), 'Nginx template must preserve Cookie header');
assert.ok(nginxUncommented.includes('Set-Cookie'), 'Nginx template must pass Set-Cookie header');

// 7. CoreDNS template & Runbook preconditions check
assert.ok(corefile.includes('bind TAILNET_IP'), 'Corefile template must bind only to TAILNET_IP');
assert.ok(!/bind\s+0\.0\.0\.0/.test(corefile), 'Corefile template must not bind 0.0.0.0');
assert.ok(corefile.includes('tenorio.fot.br'), 'Corefile template must answer tenorio.fot.br');
assert.ok(corefile.includes('www.tenorio.fot.br'), 'Corefile template must answer www.tenorio.fot.br');
assert.ok(/DoH/i.test(runbook) && /IPv6/i.test(runbook) && /MagicDNS/i.test(runbook), 'Runbook must document DoH/IPv6/MagicDNS caveats');
assert.ok(runbook.includes('tailscale serve --https=443 off'), 'Runbook must document disabling Tailscale Serve on :443');
assert.ok(/wildcard\s+`listen 80;`\s*\/\s*`listen 443 ssl;`/i.test(runbook), 'Runbook must document rebinding wildcard listen 80/443 vhosts');
assert.ok(/CoreDNS/i.test(runbook) && /coredns\.service/i.test(runbook), 'Runbook must document CoreDNS binary and systemd unit precondition');
assert.ok(runbook.includes('/opt/tenorio-projeto'), 'Runbook must document /opt/tenorio-projeto --repo-dir clone path');
assert.ok(/exact-screen approval/i.test(runbook), 'Runbook must require Pedro exact-screen approval for Tailscale split-DNS');
assert.ok(/rollback/i.test(runbook), 'Runbook must include rollback steps');

// 8. Deploy script syntax, --dry-run, and isolated --preflight-only failure/pass tests
execFileSync('bash', ['-n', deployTailnetScript], { stdio: 'inherit' });
const dryOut = execFileSync('bash', [deployTailnetScript, '--dry-run', '--tailnet-ip', '100.64.0.42', '--repo-dir', '/opt/tenorio-projeto'], {
  encoding: 'utf8',
});
assert.match(dryOut, /Preflight 1\/3/);
assert.match(dryOut, /Preflight 2\/3/);
assert.match(dryOut, /Preflight 3\/3/);
assert.match(dryOut, /100\.64\.0\.42/);
assert.match(dryOut, /\/opt\/tenorio-projeto/);
assert.match(dryOut, /SHA256SUMS/);
assert.match(dryOut, /curl --resolve tenorio\.fot\.br:443:100\.64\.0\.42/);

const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'tenorio-preflight-'));
try {
  const binDir = path.join(tmpRoot, 'bin');
  const sitesEnabled = path.join(tmpRoot, 'sites-enabled');
  const confD = path.join(tmpRoot, 'conf.d');
  const systemdDir = path.join(tmpRoot, 'systemd');
  fs.mkdirSync(binDir);
  fs.mkdirSync(sitesEnabled);
  fs.mkdirSync(confD);
  fs.mkdirSync(systemdDir);

  const fakeTailscale = path.join(binDir, 'fake-tailscale');
  const fakeSs = path.join(binDir, 'fake-ss');
  const fakeCoredns = path.join(binDir, 'fake-coredns');

  const writeExecutable = (p, body) => {
    fs.writeFileSync(p, `#!/usr/bin/env bash\n${body}\n`);
    fs.chmodSync(p, 0o755);
  };

  // Baseline clean stubs
  writeExecutable(fakeTailscale, 'echo "{}"');
  writeExecutable(fakeSs, 'exit 0');
  writeExecutable(fakeCoredns, 'exit 0');
  fs.writeFileSync(path.join(sitesEnabled, 'public-explicit.conf'), 'server {\n  listen 198.51.100.10:80;\n  listen 198.51.100.10:443 ssl;\n}\n');
  fs.writeFileSync(path.join(systemdDir, 'coredns.service'), '[Unit]\nDescription=CoreDNS\n');

  const baseEnv = {
    ...process.env,
    TAILSCALE_BIN: fakeTailscale,
    SS_BIN: fakeSs,
    COREDNS_BIN: fakeCoredns,
    NGINX_SITES_ENABLED: sitesEnabled,
    NGINX_CONF_D: confD,
    SYSTEMD_UNIT_PATHS: systemdDir,
  };

  const runPreflight = (envOverrides = {}) =>
    spawnSync('bash', [deployTailnetScript, '--preflight-only', '--tailnet-ip', '100.64.0.42'], {
      env: { ...baseEnv, ...envOverrides },
      encoding: 'utf8',
    });

  // Clean preflight passes
  const okRes = runPreflight();
  assert.equal(okRes.status, 0, `Expected clean preflight to pass, got stderr: ${okRes.stderr}`);
  assert.match(okRes.stdout, /Preflight checks passed\./);

  // (a1) Tailscale Serve holding :443 fails preflight
  writeExecutable(fakeTailscale, 'echo \'{"TCP":{"443":{"HTTPS":true}}}\'');
  const tsFail = runPreflight();
  assert.notEqual(tsFail.status, 0, 'Preflight must fail when Tailscale Serve holds :443');
  assert.match(tsFail.stderr, /tailscale serve --https=443 off/);
  writeExecutable(fakeTailscale, 'echo "{}"');

  // (a2) Non-nginx process holding TAILNET_IP:443 in ss fails preflight
  writeExecutable(fakeSs, 'echo \'LISTEN 0 128 100.64.0.42:443 0.0.0.0:* users:(("tailscaled",pid=123,fd=9))\'');
  const ssFail = runPreflight();
  assert.notEqual(ssFail.status, 0, 'Preflight must fail when non-nginx listener holds TAILNET_IP:443');
  assert.match(ssFail.stderr, /already held by a non-nginx listener/);
  writeExecutable(fakeSs, 'exit 0');

  // (b) Wildcard listen 80 / 443 in another enabled vhost fails preflight
  const wildcardConf = path.join(sitesEnabled, 'wildcard-conflict.conf');
  fs.writeFileSync(wildcardConf, 'server {\n  listen 443 ssl;\n}\n');
  const wcFail = runPreflight();
  assert.notEqual(wcFail.status, 0, 'Preflight must fail on wildcard listen 443');
  assert.match(wcFail.stderr, /wildcard listen 80\/443 detected/);
  assert.match(wcFail.stderr, /wildcard-conflict\.conf/);
  fs.unlinkSync(wildcardConf);

  // (c1) Missing CoreDNS binary fails preflight
  const noBinFail = runPreflight({ COREDNS_BIN: path.join(binDir, 'nonexistent-coredns') });
  assert.notEqual(noBinFail.status, 0, 'Preflight must fail when CoreDNS binary is missing');
  assert.match(noBinFail.stderr, /CoreDNS binary not found/);

  // (c2) Missing coredns.service unit fails preflight
  const emptySystemd = path.join(tmpRoot, 'empty-systemd');
  fs.mkdirSync(emptySystemd);
  const noUnitFail = runPreflight({ SYSTEMD_UNIT_PATHS: emptySystemd, COREDNS_SERVICE: 'coredns-nonexistent-test' });
  assert.notEqual(noUnitFail.status, 0, 'Preflight must fail when coredns systemd unit is missing');
  assert.match(noUnitFail.stderr, /systemd unit coredns-nonexistent-test\.service not found/);
} finally {
  fs.rmSync(tmpRoot, { recursive: true, force: true });
}

// 9. Host guard contract, mobile viewport/overflow guards, and friendly route doc invariants
const { isLocalOrTailscaleHost, evaluateAdminAccessGuard } = require(adminJsPath);
assert.equal(isLocalOrTailscaleHost('localhost'), true);
assert.equal(isLocalOrTailscaleHost('100.64.0.10'), true);
assert.equal(isLocalOrTailscaleHost('100.63.0.1'), false);
assert.equal(isLocalOrTailscaleHost('tenorio.fot.br'), false);
assert.equal(
  evaluateAdminAccessGuard({ hostname: 'tenorio.fot.br', user: { username: 'owner' } }).reason,
  'non_tailscale_host'
);
assert.equal(
  evaluateAdminAccessGuard({ hostname: '100.64.0.10', user: null }).reason,
  'missing_session'
);
assert.equal(
  evaluateAdminAccessGuard({ hostname: '100.64.0.10', user: { username: 'owner' } }).allowed,
  true
);

assert.ok(
  adminHtml.includes('<meta name="viewport" content="width=device-width, initial-scale=1">'),
  'Admin shell must declare mobile viewport meta'
);
const adminCss = fs.readFileSync(adminCssPath, 'utf8');
for (const guard of [
  'overflow-x: clip;',
  'min-width: 0;',
  'max-width: 100%;',
  '@media (max-width: 900px)',
  '@media (max-width: 680px)',
  '@media (prefers-reduced-motion: reduce)',
]) {
  assert.ok(adminCss.includes(guard), `Admin CSS must preserve mobile/a11y guard: ${guard}`);
}

const documentedHttpsUrls = Array.from(runbook.matchAll(/`(https:\/\/[^`\s]+)`/g), (m) => m[1]);
const hasCanonicalAdminRoute = documentedHttpsUrls.some((rawUrl) => {
  try {
    const parsed = new URL(rawUrl);
    return (
      parsed.protocol === 'https:' &&
      parsed.hostname === 'tenorio.fot.br' &&
      parsed.pathname === '/admin/' &&
      parsed.search === '' &&
      parsed.hash === ''
    );
  } catch {
    return false;
  }
});
assert.ok(hasCanonicalAdminRoute, 'Runbook must document canonical friendly route');
assert.ok(runbook.includes('PENDENTE NITRO'), 'Runbook must mark live logged-in mobile proof as PENDENTE NITRO');

// Issue #121 UI polish: explicit [hidden] enforcement and neutral vault loading badge
assert.ok(
  adminCss.includes('.v4-panel-body [hidden]') && adminCss.includes('display: none !important;'),
  'Admin CSS must enforce display: none !important for [hidden] elements'
);
assert.ok(
  adminCss.includes('.vault-field-editor[hidden]') &&
    adminCss.includes('.vault-test-link-result[hidden]') &&
    adminCss.includes('.studio-surface .btn[hidden]'),
  'Admin CSS must hide collapsed vault editors, test-link result box, and hidden buttons'
);
assert.ok(
  adminCss.includes('.vault-status-badge.is-loading'),
  'Admin CSS must define neutral loading badge style for vault fields'
);

console.log(
  `OK: test-admin-tailnet passed (${publicTreeFiles.length} public files scanned, Nginx /admin/ file-alias regression blocked, 6 VPS preflight cases verified, host guard + mobile viewport/doc invariants checked).`
);
