#!/usr/bin/env node
/*
[PT-BR]: Verifica o inventário de rotas públicas e internas, diretivas noindex, sitemap.xml, robots.txt, bloqueios 404 do template Nginx e ausência de vazamento de rascunhos (issue #173).
[EN-GB]: Verifies the public/internal route inventory, noindex directives, sitemap.xml, robots.txt, Nginx public-edge 404 denies, and zero draft leakage (issue #173).
[AI-CTX]:
@llm-context: Offline route classification and draft-isolation verifier at scripts/test-internal-routes.mjs for issue #173.
@llm-invariant: Every root HTML file must be explicitly classified; only index.html is indexable and listed in sitemap.xml; drafts and internal dirs are blocked from crawlers, public JS/data bundles, and the public Nginx edge template.
@llm-security: Enforces fail-closed route hygiene, zero draft links or metadata leaks, and noindex/nofollow on error, draft, and operator-only views.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const INDEXABLE_PUBLIC = ['index.html'];
const NOINDEX_PUBLIC_LEGAL_OR_ERROR = ['404.html', 'privacidade.html', 'termos.html'];
const NOINDEX_DEFAULT_OFF_TEMPLATE = ['linktree.html'];
const NOINDEX_INTERNAL_OR_AUTH_GATED = [
  'curadoria-elogios.html',
  'galeria.html',
  'piloto-inbound.html',
  'svitanok.html',
  'svitlo.html'
];

const EXPECTED_ROOT_HTML = [
  ...INDEXABLE_PUBLIC,
  ...NOINDEX_PUBLIC_LEGAL_OR_ERROR,
  ...NOINDEX_DEFAULT_OFF_TEMPLATE,
  ...NOINDEX_INTERNAL_OR_AUTH_GATED
].sort();

// 1. Every root HTML file must be explicitly classified.
const actualRootHtml = fs
  .readdirSync(repoRoot, { withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith('.html'))
  .map((entry) => entry.name)
  .sort();

assert.deepStrictEqual(
  actualRootHtml,
  EXPECTED_ROOT_HTML,
  `Root HTML inventory mismatch.\nExpected: ${EXPECTED_ROOT_HTML.join(', ')}\nActual: ${actualRootHtml.join(', ')}`
);

// 2. Every non-indexable root HTML must carry <meta name="robots" content="noindex...">
const noindexFiles = [
  ...NOINDEX_PUBLIC_LEGAL_OR_ERROR,
  ...NOINDEX_DEFAULT_OFF_TEMPLATE,
  ...NOINDEX_INTERNAL_OR_AUTH_GATED
];
for (const file of noindexFiles) {
  const html = fs.readFileSync(path.join(repoRoot, file), 'utf8');
  assert.match(
    html,
    /<meta\s+name="robots"\s+content="noindex(?:\s*,\s*nofollow)?"\s*>/i,
    `${file} must declare meta robots noindex`
  );
}

// 3. 404.html and all internal/default-OFF templates must use strict noindex, nofollow.
for (const file of ['404.html', ...NOINDEX_DEFAULT_OFF_TEMPLATE, ...NOINDEX_INTERNAL_OR_AUTH_GATED]) {
  const html = fs.readFileSync(path.join(repoRoot, file), 'utf8');
  assert.match(
    html,
    /<meta\s+name="robots"\s+content="noindex,\s*nofollow"\s*>/i,
    `${file} must declare meta robots noindex, nofollow`
  );
}

// 4. sitemap.xml must list ONLY the canonical public home page.
const sitemap = fs.readFileSync(path.join(repoRoot, 'sitemap.xml'), 'utf8');
const sitemapLocs = [...sitemap.matchAll(/<loc>([^<]+)<\/loc>/g)].map((m) => m[1].trim());
assert.deepStrictEqual(
  sitemapLocs,
  ['https://tenorio.fot.br/'],
  `sitemap.xml must expose only https://tenorio.fot.br/, got: ${sitemapLocs.join(', ')}`
);

// 5. robots.txt must disallow internal/draft directories without naming specific draft files.
const robots = fs.readFileSync(path.join(repoRoot, 'robots.txt'), 'utf8');
for (const disallow of [
  '/galeria',
  '/galeria.html',
  '/admin/',
  '/api/',
  '/infra/',
  '/docs/',
  '/backend/',
  '/scripts/',
  '/cloudflare/'
]) {
  assert.ok(robots.includes(`Disallow: ${disallow}`), `robots.txt must disallow ${disallow}`);
}
assert.ok(!/ofertas-rascunho|tabela-precos-teste/i.test(robots), 'robots.txt must not advertise draft filenames');

// 6. Zero draft references across root HTML, sitemap, robots, assets/js, and assets/data.
function walkTextFiles(dir, out = []) {
  if (!fs.existsSync(dir)) return out;
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) walkTextFiles(full, out);
    else if (/\.(html|js|json|xml|txt)$/i.test(entry.name)) out.push(full);
  }
  return out;
}

const publicScanFiles = [
  ...actualRootHtml.map((f) => path.join(repoRoot, f)),
  path.join(repoRoot, 'sitemap.xml'),
  path.join(repoRoot, 'robots.txt'),
  ...walkTextFiles(path.join(repoRoot, 'assets', 'js')),
  ...walkTextFiles(path.join(repoRoot, 'assets', 'data'))
];

const forbiddenDraftLeakRe =
  /(ofertas-rascunho|tabela-precos-teste|rascunho-interno|checklist-lancamento|arrependimento-nao-publicar)/i;
for (const filePath of publicScanFiles) {
  const rel = path.relative(repoRoot, filePath);
  const content = fs.readFileSync(filePath, 'utf8');
  assert.ok(
    !forbiddenDraftLeakRe.test(content),
    `Public file/bundle ${rel} must NOT reference unpublished drafts or internal docs`
  );
}

// 7. index.html must not link to internal/auth-gated or default-OFF routes.
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
for (const hiddenRoute of [...NOINDEX_DEFAULT_OFF_TEMPLATE, ...NOINDEX_INTERNAL_OR_AUTH_GATED]) {
  assert.ok(
    !indexHtml.includes(hiddenRoute),
    `index.html must NOT link to or reference non-public route ${hiddenRoute}`
  );
}

// 8. Public Nginx edge template must fail-closed 404 on internal dirs/drafts/operator views.
const nginxTemplate = fs
  .readFileSync(path.join(repoRoot, 'infra/nginx/public-edge-minimal.conf.template'), 'utf8')
  .replace(/#.*$/gm, '');
const escapeRe = (s) => s.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
for (const denied of [
  'location ^~ /docs/',
  'location ^~ /backend/',
  'location ^~ /scripts/',
  'location ^~ /cloudflare/',
  'location ^~ /.agents/',
  'location ^~ /.github/',
  'location = /curadoria-elogios.html',
  'location = /piloto-inbound.html'
]) {
  assert.match(
    nginxTemplate,
    new RegExp(`${escapeRe(denied)}\\s*\\{\\s*return\\s+404;\\s*\\}`),
    `public-edge-minimal.conf.template must deny ${denied} with return 404;`
  );
}

// 9. Every HTML draft under docs/ofertas-rascunho/ must carry noindex, nofollow and RASCUNHO banner.
const draftOffersDir = path.join(repoRoot, 'docs/ofertas-rascunho');
const draftHtmls = fs
  .readdirSync(draftOffersDir, { withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith('.html'))
  .map((entry) => entry.name)
  .sort();
assert.ok(draftHtmls.length > 0, 'Expected draft HTML files under docs/ofertas-rascunho/');
for (const file of draftHtmls) {
  const html = fs.readFileSync(path.join(draftOffersDir, file), 'utf8');
  assert.match(html, /<meta\s+name="robots"\s+content="noindex,\s*nofollow"\s*>/i, `${file} must be noindex, nofollow`);
  assert.ok(html.includes('RASCUNHO — NÃO PUBLICADO'), `${file} must carry RASCUNHO banner`);
}

console.log(
  `OK: test-internal-routes passed (${actualRootHtml.length} root HTML routes classified, 1 sitemap URL, ${publicScanFiles.length} public/bundle files scanned with 0 draft leaks, 8 Nginx public-edge 404 denies, ${draftHtmls.length} draft HTMLs verified).`
);
