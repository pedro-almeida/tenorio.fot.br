#!/usr/bin/env node
/*
[PT-BR]: Verifica paridade de rotas EN/PT, tags canonical e hreflang (pt-BR e x-default) e existência local dos links internos nos HTMLs da raiz.
[EN-GB]: Verifies EN/PT route parity, canonical and hreflang tags (pt-BR and x-default), and local existence of internal links in root HTML files.
[AI-CTX]:
@llm-context: Offline route parity and internal link check at scripts/test-route-parity.mjs.
@llm-invariant: Fails if any EN-only route lacks a PT equivalent, if index.html/linktree.html lack matching canonical/pt-BR/x-default tags, if broken /en/ references exist, or if any internal HTML link target is missing.
@llm-workflow: Run offline via node scripts/test-route-parity.mjs (also invoked by .github/workflows/ci.yml).
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const CANONICAL_EXPECTATIONS = [
  { file: 'index.html', url: 'https://tenorio.fot.br/' },
  { file: 'linktree.html', url: 'https://tenorio.fot.br/linktree.html' }
];

function extractLinkHref(html, attrName, attrValue) {
  const re = /<link\b[^>]*>/gi;
  let match;
  while ((match = re.exec(html)) !== null) {
    const tag = match[0];
    const attrRe = new RegExp(`\\b${attrName}\\s*=\\s*["']${attrValue}["']`, 'i');
    if (attrRe.test(tag)) {
      const hrefMatch = /\bhref\s*=\s*["']([^"']+)["']/i.exec(tag);
      if (hrefMatch) return hrefMatch[1];
    }
  }
  return null;
}

// 1. Inventory root HTML routes and check for any EN-only routes without PT equivalent.
const rootHtmlFiles = fs
  .readdirSync(repoRoot, { withFileTypes: true })
  .filter((entry) => entry.isFile() && entry.name.endsWith('.html'))
  .map((entry) => entry.name)
  .sort();

assert.ok(rootHtmlFiles.length > 0, 'Expected at least one root HTML file');

const rootSet = new Set(rootHtmlFiles);
const enOnlyRoutes = [];

for (const file of rootHtmlFiles) {
  if (file.endsWith('-en.html')) {
    const ptEquivalent = file.replace(/-en\.html$/, '.html');
    if (!rootSet.has(ptEquivalent)) {
      enOnlyRoutes.push(file);
    }
  }
}

const enDir = path.join(repoRoot, 'en');
if (fs.existsSync(enDir) && fs.statSync(enDir).isDirectory()) {
  const enDirFiles = fs
    .readdirSync(enDir, { withFileTypes: true })
    .filter((entry) => entry.isFile() && entry.name.endsWith('.html'))
    .map((entry) => entry.name);
  for (const file of enDirFiles) {
    if (!rootSet.has(file)) {
      enOnlyRoutes.push(`en/${file}`);
    }
  }
}

assert.equal(
  enOnlyRoutes.length,
  0,
  `Found EN-only route(s) without PT equivalent: ${enOnlyRoutes.join(', ')}`
);

// 2. Verify canonical, hreflang="pt-BR", and hreflang="x-default" on i18n-enabled public pages.
for (const { file, url } of CANONICAL_EXPECTATIONS) {
  const html = fs.readFileSync(path.join(repoRoot, file), 'utf8');
  assert.equal(
    extractLinkHref(html, 'rel', 'canonical'),
    url,
    `${file}: expected <link rel="canonical" href="${url}">`
  );
  assert.equal(
    extractLinkHref(html, 'hreflang', 'pt-BR'),
    url,
    `${file}: expected <link rel="alternate" hreflang="pt-BR" href="${url}">`
  );
  assert.equal(
    extractLinkHref(html, 'hreflang', 'x-default'),
    url,
    `${file}: expected <link rel="alternate" hreflang="x-default" href="${url}">`
  );
}

// 3. Reject broken /en/ hreflang or internal link references, and verify all internal <a href> targets exist.
let verifiedLinks = 0;
const anchorRe = /<a\b[^>]*\bhref\s*=\s*["']([^"']+)["'][^>]*>/gi;
const brokenEnRefRe = /\bhreflang\s*=\s*["']en(?:-[a-z]+)?["']/i;

for (const file of rootHtmlFiles) {
  const html = fs.readFileSync(path.join(repoRoot, file), 'utf8');

  if (brokenEnRefRe.test(html)) {
    const enHref = extractLinkHref(html, 'hreflang', 'en') || extractLinkHref(html, 'hreflang', 'en-GB');
    assert.ok(
      enHref && !enHref.includes('/en/'),
      `${file}: hreflang="en*" must not point to a nonexistent /en/ URL (${enHref})`
    );
  }

  let match;
  anchorRe.lastIndex = 0;
  while ((match = anchorRe.exec(html)) !== null) {
    const rawHref = match[1].trim();
    if (!rawHref || rawHref.startsWith('#')) {
      continue;
    }

    const schemeMatch = /^([a-z][a-z0-9+.-]*):/i.exec(rawHref);
    if (schemeMatch) {
      const scheme = schemeMatch[1].toLowerCase();
      assert.ok(
        scheme === 'http' || scheme === 'https' || scheme === 'mailto' || scheme === 'tel',
        `${file}: disallowed URL scheme "${scheme}:" in href="${rawHref}"`
      );
      continue;
    }

    assert.ok(
      !rawHref.startsWith('/en/') && !rawHref.startsWith('en/'),
      `${file}: internal link points to nonexistent /en/ route: ${rawHref}`
    );

    const cleanPath = rawHref.split('#')[0].split('?')[0];
    if (!cleanPath) continue;

    const targetRel = cleanPath === '/' ? 'index.html' : cleanPath.replace(/^\/+/, '');
    const targetAbs = path.join(repoRoot, targetRel);
    assert.ok(
      fs.existsSync(targetAbs),
      `${file}: broken internal link "${rawHref}" (resolved to missing ${targetRel})`
    );
    verifiedLinks += 1;
  }
}

console.log(
  `OK: route parity verified (${rootHtmlFiles.length} root HTML routes, 0 EN-only routes, canonical+hreflang aligned on ${CANONICAL_EXPECTATIONS.map((e) => e.file).join(', ')}, ${verifiedLinks} internal link(s) verified).`
);
