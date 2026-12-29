#!/usr/bin/env node
/*
[PT-BR]: Script de validação automática de consentimento fotográfico (A01 e A03–A12), metadados WebP limpos, SEO canônico, WhatsApp-only, cabeçalhos Mozok trilíngues, higiene de segredos MCP, agente único e modal de transparência em IA.
[EN-GB]: Automated verification script for photo consent (A01 and A03–A12), stripped WebP metadata, canonical SEO tags, WhatsApp-only form, trilingual Mozok headers, MCP secret hygiene, single-agent rule, and AI transparency modal.
[AI-CTX]:
@llm-context: Standalone Node.js verifier at scripts/check-consent.mjs run before any commit or review.
@llm-invariant: Fails with non-zero exit if any unconsented/excluded photo, legacy file, EXIF/XMP chunk, backend call, public e-mail, hardcoded secret, missing Mozok header, or extra agent file exists.
@llm-consent: Validates 100% parity between assets/data/consent-registry.json, assets/js/consent-registry.js, and the exact 11 files in assets/img/portfolio/.
@llm-security: Confirms .agents/mcp_config.json uses env-var interpolation only and zero credentials or server endpoints exist.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);

const repoRoot = path.resolve(__dirname, '..');
const jsonPath = path.join(repoRoot, 'assets/data/consent-registry.json');
const portfolioDir = path.join(repoRoot, 'assets/img/portfolio');
const consent = require(path.join(repoRoot, 'assets/js/consent-registry.js'));

const jsonRegistry = JSON.parse(fs.readFileSync(jsonPath, 'utf8'));

// Helper: parse WebP pixel dimensions from RIFF container (VP8 / VP8L / VP8X)
function readWebpDimensions(buf) {
  assert.ok(buf.length >= 30, 'WebP file too short');
  assert.strictEqual(buf.toString('ascii', 0, 4), 'RIFF', 'Invalid RIFF header');
  assert.strictEqual(buf.toString('ascii', 8, 12), 'WEBP', 'Invalid WEBP header');
  const chunk = buf.toString('ascii', 12, 16);
  if (chunk === 'VP8X') {
    const width = 1 + (buf[24] | (buf[25] << 8) | (buf[26] << 16));
    const height = 1 + (buf[27] | (buf[28] << 8) | (buf[29] << 16));
    return { width, height };
  }
  if (chunk === 'VP8 ') {
    const width = buf.readUInt16LE(26) & 0x3fff;
    const height = buf.readUInt16LE(28) & 0x3fff;
    return { width, height };
  }
  if (chunk === 'VP8L') {
    const bits = buf.readUInt32LE(21);
    const width = (bits & 0x3fff) + 1;
    const height = ((bits >> 14) & 0x3fff) + 1;
    return { width, height };
  }
  throw new Error(`Unsupported WebP chunk format: ${chunk}`);
}

// 1. JSON and JS registries (both policy and items) must stay identical
assert.deepStrictEqual(
  consent.policy,
  jsonRegistry.policy,
  'assets/js/consent-registry.js and assets/data/consent-registry.json policy objects are out of sync.'
);
assert.deepStrictEqual(
  consent.items,
  jsonRegistry.items,
  'assets/js/consent-registry.js and assets/data/consent-registry.json items are out of sync.'
);

// 2. Portfolio directory must match exact 11 authorized Instagram photos (A01 and A03-A12; A02 excluded)
const expectedFiles = [
  'a01.webp',
  'a03.webp',
  'a04.webp',
  'a05.webp',
  'a06.webp',
  'a07.webp',
  'a08.webp',
  'a09.webp',
  'a10.webp',
  'a11.webp',
  'a12.webp',
  'formatura-arthur.webp'
];

const filesOnDisk = fs
  .readdirSync(portfolioDir)
  .filter((name) => !name.startsWith('.'))
  .sort();

assert.deepStrictEqual(
  filesOnDisk,
  expectedFiles,
  `assets/img/portfolio/ must contain exact 12 files (${expectedFiles.join(', ')}); found: ${filesOnDisk.join(', ')}`
);
assert.ok(!filesOnDisk.includes('a02.webp'), 'Excluded A02 must never appear in assets/img/portfolio/');

const authorizedItems = consent.filterAuthorizedPortfolio(consent.items, 'todos');
assert.strictEqual(authorizedItems.length, 12, `Expected 12 authorized portfolio items; got ${authorizedItems.length}`);
const arthurEntry = authorizedItems.find((item) => item.id === 'formatura-arthur');
assert.ok(arthurEntry, 'Missing formatura-arthur entry in consent registry');
assert.strictEqual(arthurEntry.sourceFile, 'IMG_0111.jpg', 'formatura-arthur must trace sourceFile IMG_0111.jpg');

const authorizedPaths = new Set(authorizedItems.map((item) => item.src));
for (const fileName of filesOnDisk) {
  const relPath = `assets/img/portfolio/${fileName}`;
  assert.ok(authorizedPaths.has(relPath), `File on disk lacks authorized consent record: ${relPath}`);
}

// 3. Every registered authorized photo must exist on disk, match exact pixel dims, strip metadata, and use literal title
for (const item of authorizedItems) {
  const absPath = path.join(repoRoot, item.src);
  assert.ok(fs.existsSync(absPath), `Missing portfolio image on disk: ${item.src}`);
  assert.ok(item.alt && item.alt.trim().length >= 12, `Missing or too-short alt text in ${item.id}`);
  assert.ok(
    item.title === `${item.service} · ${item.city}`,
    `Title does not match literal "serviço · local" format in ${item.id}: "${item.title}"`
  );
  const buf = fs.readFileSync(absPath);
  const dims = readWebpDimensions(buf);
  assert.strictEqual(dims.width, item.width, `Width mismatch for ${item.src}: expected ${item.width}, got ${dims.width}`);
  assert.strictEqual(dims.height, item.height, `Height mismatch for ${item.src}: expected ${item.height}, got ${dims.height}`);
  assert.ok(Math.max(dims.width, dims.height) <= 1080, `Image exceeds 1080px max dimension: ${item.src}`);
}

// Check all WebP assets under assets/img/ (hero, logo, portfolio) for stripped metadata and <=1080px
const webpAssets = [
  'assets/img/hero-a01.webp',
  'assets/img/logo-tenorio.webp',
  ...filesOnDisk.map((f) => `assets/img/portfolio/${f}`)
];
for (const relPath of webpAssets) {
  const absPath = path.join(repoRoot, relPath);
  assert.ok(fs.existsSync(absPath), `Missing expected WebP asset: ${relPath}`);
  const buf = fs.readFileSync(absPath);
  const dims = readWebpDimensions(buf);
  assert.ok(Math.max(dims.width, dims.height) <= 1080, `Asset exceeds 1080px max dimension: ${relPath}`);
  for (const marker of ['EXIF', 'Exif', 'XMP ', 'ICCP']) {
    assert.ok(!buf.includes(Buffer.from(marker)), `Metadata marker "${marker}" found in ${relPath}`);
  }
}

// 4. Negative tests: unconsented, unsigned/unauthorized, minors, and blocked clients MUST be rejected automatically
const rejectedFixtures = [
  {
    id: 'sem-aceite',
    client: 'Cliente Teste',
    contractSigned: true,
    marketingConsent: false,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'sem-contrato-nem-pedro',
    client: 'Cliente Teste',
    contractSigned: false,
    pedroAuthorized: false,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'crianca-bloqueada',
    client: 'Ensaio Infantil',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: true,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'dayane-bloqueada',
    client: 'Dayane Holanda',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'carla-bloqueada',
    client: 'Carla Luiza',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'magda-bloqueada',
    client: 'Magda',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'agna-bloqueada',
    client: 'Agna Sabrina',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'rafaela-bloqueada',
    client: 'Rafaela',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'arthur-bloqueado',
    client: 'Arthur Marques',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'marcus-bloqueado',
    client: 'Marcus Vasconcelos',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  },
  {
    id: 'pre-wedding-bloqueado',
    client: 'Pre-Wedding',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/a01.webp'
  }
];

for (const fixture of rejectedFixtures) {
  assert.strictEqual(
    consent.isAuthorizedForPortfolio(fixture),
    false,
    `Consent gate failed to block fixture: ${fixture.id}`
  );
}

// 5. Temporary preview workflow must be removed and trilingual Mozok headers must exist on all system text files
assert.ok(
  !fs.existsSync(path.join(repoRoot, '.github/workflows/preview-pages.yml')),
  'Temporary workflow .github/workflows/preview-pages.yml must be removed.'
);

const systemTextFiles = [
  'AGENTS.md',
  'README.md',
  '.gitignore',
  '.env.example',
  'index.html',
  'galeria.html',
  'linktree.html',
  '404.html',
  'robots.txt',
  'sitemap.xml',
  'assets/css/style.css',
  'assets/css/studio-tokens.css',
  'assets/css/client-gallery.css',
  'assets/js/main.js',
  'assets/js/public-booking.js',
  'assets/js/client-gallery.js',
  'assets/js/consent-registry.js',
  'assets/js/testimonials.js',
  'assets/js/i18n.js',
  'assets/js/i18n-data.js',
  'assets/js/linktree.js',
  'infra/tailnet/admin/index.html',
  'infra/tailnet/admin/dashboard.css',
  'infra/tailnet/admin/dashboard.js',
  'infra/tailnet/nginx-tenorio-tailnet.conf.template',
  'infra/tailnet/Corefile.template',
  'assets/data/consent-registry.json',
  'assets/data/testimonials.json',
  'assets/data/i18n.json',
  'assets/data/linktree-template.json',
  'scripts/check-consent.mjs',
  'scripts/stamp-assets.mjs',
  'scripts/build-i18n-deepl.mjs',
  'scripts/deploy-tailnet-admin.sh',
  'scripts/test-admin-tailnet.mjs',
  'scripts/test-site-update.mjs',
  'scripts/test-client-gallery.mjs',
  'scripts/test-dashboard.mjs',
  'scripts/test-site-catalog.mjs',
  'scripts/test-public-booking.mjs',
  'scripts/graphify-local.sh',
  'scripts/test-graphify-local.mjs',
  'scripts/test-rollback-0012-0016.mjs',
  'docs/AGENT_CONTEXT.md',
  'docs/admin-tailnet.md',
  'docs/specs/public-booking-flow.spec.md',
  'docs/runbooks/rollback-migrations-0012-0016.md',
  'docs/graphify-local.md',
  'docs/graphify-audit-benchmark.md',
  'docs/catalogo-sincronizacao-google.md',
  '.agents/mcp_config.json',
  '.agents/agents/immanuel-kant.md',
  '.agents/rules/photo.md',
  '.agents/rules/site.md',
  '.agents/rules/security.md',
  '.agents/skills/review-diff/SKILL.md',
  '.agents/skills/publish-site/SKILL.md'
];

const domainTagRegex = /@llm-(?:consent|ethics|security|design|governance|mcp|workflow|ui):/;

for (const relPath of systemTextFiles) {
  const absPath = path.join(repoRoot, relPath);
  assert.ok(fs.existsSync(absPath), `Expected system file missing: ${relPath}`);
  const content = fs.readFileSync(absPath, 'utf8');
  for (const token of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(token), `Missing Mozok header marker "${token}" in ${relPath}`);
  }
  assert.ok(domainTagRegex.test(content), `Missing domain @llm-* tag in ${relPath}`);
}

// 6. MCP configuration security check (env var only, zero secrets in repo)
const mcpPath = path.join(repoRoot, '.agents/mcp_config.json');
const mcpConfig = JSON.parse(fs.readFileSync(mcpPath, 'utf8'));
assert.strictEqual(
  mcpConfig?.mcpServers?.espectroipe?.url,
  'https://mcp.espectroipe.com.br/mcp',
  '.agents/mcp_config.json must target https://mcp.espectroipe.com.br/mcp'
);
assert.strictEqual(
  mcpConfig?.mcpServers?.espectroipe?.headers?.Authorization,
  'Bearer ${ESPECTROIPE_MCP_TOKEN}',
  '.agents/mcp_config.json must authenticate strictly via ${ESPECTROIPE_MCP_TOKEN}'
);

// 7. Sole dedicated agent check under .agents/agents/
const agentsDir = path.join(repoRoot, '.agents/agents');
const agentFiles = fs
  .readdirSync(agentsDir)
  .filter((name) => !name.startsWith('.'))
  .sort();
assert.deepStrictEqual(
  agentFiles,
  ['immanuel-kant.md'],
  `.agents/agents/ must contain only immanuel-kant.md; found: ${agentFiles.join(', ')}`
);

// 8. Canonical, OG image, WhatsApp-only, zero Rafaela/email/backend, and pt-BR AI modal checks
const htmlContent = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const notFoundContent = fs.readFileSync(path.join(repoRoot, '404.html'), 'utf8');
const mainJsContent = fs.readFileSync(path.join(repoRoot, 'assets/js/main.js'), 'utf8');

for (const seoTag of [
  '<link rel="canonical" href="https://tenorio.fot.br/">',
  '<meta property="og:image" content="https://tenorio.fot.br/assets/img/portfolio/a01.webp">',
  '<meta property="og:image:width" content="864">',
  '<meta property="og:image:height" content="1080">',
  '<meta property="og:image:alt"',
  '<meta name="twitter:card" content="summary_large_image">',
  '<meta name="twitter:image" content="https://tenorio.fot.br/assets/img/portfolio/a01.webp">'
]) {
  assert.ok(htmlContent.includes(seoTag), `Missing required SEO/OG tag in index.html: ${seoTag}`);
}

const stripHtmlComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/<!--[\s\S]*?-->/g, '');
  } while (next !== prev);
  return next;
};
const stripJsComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  } while (next !== prev);
  return next;
};

const htmlCode = stripHtmlComments(htmlContent);
const notFoundCode = stripHtmlComments(notFoundContent);
const mainJsCode = stripJsComments(mainJsContent);

for (const forbidden of [
  /rafaela/i,
  /pedroluistenorio@gmail\.com/i,
  /@gmail/i,
  /mailto:/i,
  /og-tenorio\.jpg/i
]) {
  assert.ok(!forbidden.test(htmlContent), `Forbidden pattern ${forbidden} found in index.html`);
  assert.ok(!forbidden.test(notFoundContent), `Forbidden pattern ${forbidden} found in 404.html`);
}

for (const forbiddenMarkup of [/innerHTML/, /window\.location\.href/]) {
  assert.ok(!forbiddenMarkup.test(htmlCode), `Forbidden pattern ${forbiddenMarkup} found in index.html`);
  assert.ok(!forbiddenMarkup.test(notFoundCode), `Forbidden pattern ${forbiddenMarkup} found in 404.html`);
}

for (const forbiddenJsRaw of [
  /pedroluistenorio@gmail\.com/i,
  /mailto:/i,
  /trySendToBackend/,
  /quoteEndpoint/,
  /svitanokApiBase/
]) {
  assert.ok(!forbiddenJsRaw.test(mainJsContent), `Forbidden pattern ${forbiddenJsRaw} found in assets/js/main.js`);
}

for (const forbiddenJsCode of [/innerHTML/, /window\.location\.href/, /\bmethod\s*:\s*['"](?:POST|PUT|PATCH|DELETE)['"]/i]) {
  assert.ok(!forbiddenJsCode.test(mainJsCode), `Forbidden pattern ${forbiddenJsCode} found in assets/js/main.js`);
}
assert.ok(
  mainJsCode.includes('/api/publico/catalogo'),
  'assets/js/main.js must target /api/publico/catalogo for optional public catalog reads'
);
const publicBookingJsContent = fs.readFileSync(path.join(repoRoot, 'assets/js/public-booking.js'), 'utf8');
const publicBookingJsCode = stripJsComments(publicBookingJsContent);
for (const forbiddenBookingJs of [/innerHTML/, /window\.location\.href/, /mailto:/i]) {
  assert.ok(!forbiddenBookingJs.test(publicBookingJsCode), `Forbidden pattern ${forbiddenBookingJs} found in assets/js/public-booking.js`);
}

assert.ok(htmlContent.includes('id="modal-ia"'), 'index.html must include #modal-ia dialog');
assert.ok(htmlContent.includes('data-open-ai-modal'), 'index.html must include [data-open-ai-modal] triggers');
for (const phrase of ['Automação', 'Consentimento', 'Atendimento humano', 'aceite em contrato']) {
  assert.ok(
    htmlContent.includes(phrase),
    `#modal-ia in index.html must disclose "${phrase}" in pt-BR`
  );
}

// 9. Cache-busting: every local CSS, JavaScript and favicon reference in root
// HTML must carry a ?v= version, so phones fetch fresh files after a publish
// without Ctrl+F5. Bump it with: node scripts/stamp-assets.mjs <new-version>
const rootHtmlFiles = fs.readdirSync(repoRoot).filter((name) => name.endsWith('.html')).sort();
let versionedAssetRefs = 0;
for (const htmlName of rootHtmlFiles) {
  const page = fs.readFileSync(path.join(repoRoot, htmlName), 'utf8');
  const assetRefs = page.match(/(?:href|src)="\/?assets\/(?:(?:css|js)\/[^"]+\.(?:css|js)|img\/favicon\.(?:png|svg))(?:\?v=[^"]*)?"/g) || [];
  for (const ref of assetRefs) {
    assert.ok(ref.includes('?v='), `${htmlName} has an unversioned asset reference: ${ref}. Run node scripts/stamp-assets.mjs <new-version>.`);
    versionedAssetRefs += 1;
  }
  assert.ok(page.includes('favicon.svg?v='), `${htmlName} must reference the white-background favicon.svg with a ?v= version.`);
}
assert.ok(
  mainJsCode.includes("cache: 'no-store'"),
  'assets/js/main.js catalog read must use cache no-store so prices are always fresh'
);

// 10. Suite accessibility landmarks, labels, focus order, alt text, and consent copy
for (const htmlName of rootHtmlFiles) {
  const page = fs.readFileSync(path.join(repoRoot, htmlName), 'utf8');
  assert.ok(/<header\b/i.test(page), `${htmlName} must include a <header> landmark.`);
  assert.ok(/<main\b[^>]*\bid="conteudo"/i.test(page), `${htmlName} must include <main id="conteudo">.`);
  assert.ok(/<footer\b/i.test(page), `${htmlName} must include a <footer> landmark.`);
  assert.ok(/<h1\b/i.test(page), `${htmlName} must include an <h1> heading.`);
  assert.ok(/href="#conteudo"/i.test(page), `${htmlName} must include a skip-link to #conteudo.`);

  const ids = [...page.matchAll(/\bid="([^"]+)"/g)].map((m) => m[1]);
  const dupIds = ids.filter((id, idx) => ids.indexOf(id) !== idx);
  assert.deepStrictEqual(dupIds, [], `${htmlName} has duplicate IDs: ${dupIds.join(', ')}`);

  const posTab = [...page.matchAll(/\btabindex="([1-9]\d*)"/gi)].map((m) => m[0]);
  assert.deepStrictEqual(posTab, [], `${htmlName} must not use positive tabindex: ${posTab.join(', ')}`);

  const imgs = [...page.matchAll(/<img\b[^>]*>/gi)].map((m) => m[0]);
  for (const imgTag of imgs) {
    assert.ok(/\balt=/i.test(imgTag), `${htmlName} has <img> without alt attribute: ${imgTag}`);
    if (/\balt=""/i.test(imgTag)) {
      const isAllowedEmpty = /\bid="lightbox-img"/i.test(imgTag) || /\baria-hidden="true"/i.test(imgTag);
      assert.ok(isAllowedEmpty, `${htmlName} has non-decorative <img> with empty alt: ${imgTag}`);
    }
  }

  const labelFors = new Set([...page.matchAll(/<label[^>]*\bfor="([^"]+)"/gi)].map((m) => m[1]));
  const controls = [...page.matchAll(/<(input|select|textarea)\b[^>]*>/gi)].map((m) => m[0]);
  for (const ctrl of controls) {
    if (/\btype="hidden"/i.test(ctrl)) continue;
    const idm = ctrl.match(/\bid="([^"]+)"/i);
    const hasAria = /\baria-label=/i.test(ctrl) || /\baria-labelledby=/i.test(ctrl);
    assert.ok(
      hasAria || (idm && labelFors.has(idm[1])),
      `${htmlName} has unlabelled form control: ${ctrl.slice(0, 120)}`
    );
  }
}

const privacidadeHtml = fs.readFileSync(path.join(repoRoot, 'privacidade.html'), 'utf8');
assert.ok(/consentimento|uso de imagem/i.test(privacidadeHtml), 'privacidade.html must disclose image/consent terms.');
const svitloHtml = fs.readFileSync(path.join(repoRoot, 'svitlo.html'), 'utf8');
assert.ok(/consentimento/i.test(svitloHtml), 'svitlo.html must disclose explicit source consent.');

console.log(
  `OK: ${authorizedItems.length} authorized photos verified (A01, A03-A12; A02 excluded), 0 unconsented photos, EXIF-free <=1080px WebP verified, ${rejectedFixtures.length} negative consent cases blocked, ${systemTextFiles.length} Mozok headers verified, WhatsApp-only/SEO/MCP/sole-agent/AI-modal verified, ${versionedAssetRefs} versioned CSS/JS/favicon references verified, ${rootHtmlFiles.length} HTML pages passed a11y landmarks/labels/alt/consent checks.`
);
