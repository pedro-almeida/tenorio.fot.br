#!/usr/bin/env node
/*
[PT-BR]: Verifica cobertura completa de chaves i18n (pt-BR, en-GB, uk, it, es), ausência de caminhos quebrados de imagem e consistência do painel de acessibilidade.
[EN-GB]: Verifies full i18n key coverage (pt-BR, en-GB, uk, it, es), zero broken image paths, and Accessibility panel language switcher invariants.
[AI-CTX]:
@llm-context: Automated test script at scripts/test-i18n-coverage.mjs validating index.html, a11y-panel.js, i18n.json, and i18n-data.js.
@llm-invariant: Fails if any data-i18n* key or a11y-panel key is missing or empty in any of the 5 supported languages, or if any local img src is missing on disk.
@llm-workflow: Run via node scripts/test-i18n-coverage.mjs.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const LANGUAGES = ['pt-BR', 'en-GB', 'uk', 'it', 'es'];

const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const a11yJs = fs.readFileSync(path.join(repoRoot, 'assets/js/a11y-panel.js'), 'utf8');
const i18nJson = JSON.parse(fs.readFileSync(path.join(repoRoot, 'assets/data/i18n.json'), 'utf8'));

const sandbox = { window: {} };
vm.runInNewContext(fs.readFileSync(path.join(repoRoot, 'assets/js/i18n-data.js'), 'utf8'), sandbox);
const i18nData = sandbox.window.TENORIO_I18N_DATA;

assert.ok(i18nData && i18nData.translations, 'i18n-data.js must define window.TENORIO_I18N_DATA.translations');

// 1. Collect all i18n keys referenced in index.html and a11y-panel.js.
const usedKeys = new Set();
const attrRe = /data-i18n(?:-(?:alt|placeholder|aria-label))?="([^"]+)"/g;
for (const match of indexHtml.matchAll(attrRe)) {
  usedKeys.add(match[1]);
}
const a11yCallRe = /i18nText\('([^']+)'/g;
for (const match of a11yJs.matchAll(a11yCallRe)) {
  usedKeys.add(match[1]);
}
const a11yKeyPropRe = /(?:nameKey|labelKey):\s*'([^']+)'/g;
for (const match of a11yJs.matchAll(a11yKeyPropRe)) {
  usedKeys.add(match[1]);
}

assert.ok(usedKeys.size >= 80, `Expected broad i18n coverage (>= 80 keys), found ${usedKeys.size}`);

// 2. Verify all 5 languages have identical key sets in i18n.json and i18n-data.js, and every used key is non-empty.
const jsonPtKeys = Object.keys(i18nJson.translations['pt-BR']).sort();
for (const lang of LANGUAGES) {
  const jsonDict = i18nJson.translations[lang];
  const jsDict = i18nData.translations[lang];
  assert.ok(jsonDict, `Missing language ${lang} in i18n.json`);
  assert.ok(jsDict, `Missing language ${lang} in i18n-data.js`);
  assert.deepEqual(Object.keys(jsonDict).sort(), jsonPtKeys, `i18n.json key mismatch in ${lang}`);
  assert.deepEqual(Object.keys(jsDict).sort(), jsonPtKeys, `i18n-data.js key mismatch in ${lang}`);

  for (const key of usedKeys) {
    assert.equal(typeof jsonDict[key], 'string', `Missing key "${key}" for ${lang} in i18n.json`);
    assert.ok(jsonDict[key].trim().length > 0, `Empty key "${key}" for ${lang} in i18n.json`);
    assert.equal(typeof jsDict[key], 'string', `Missing key "${key}" for ${lang} in i18n-data.js`);
    assert.ok(jsDict[key].trim().length > 0, `Empty key "${key}" for ${lang} in i18n-data.js`);
  }
}

// 3. Ensure duplicate header #site-lang selector was removed from index.html.
assert.equal(indexHtml.includes('id="site-lang"'), false, 'Duplicate #site-lang selector must be removed from header');

// 4. Verify zero broken /assets/fotos/otimizadas/ references and every local <img src> exists on disk.
assert.equal(indexHtml.includes('fotos/otimizadas'), false, 'index.html must not reference /assets/fotos/otimizadas/');
const imgRe = /<img[^>]+src="([^"]+)"/g;
let imgCount = 0;
for (const match of indexHtml.matchAll(imgRe)) {
  const rawSrc = match[1].trim();
  if (!rawSrc || /^https?:\/\//i.test(rawSrc)) continue;
  const cleanSrc = rawSrc.split('?')[0].replace(/^\//, '');
  const fullPath = path.join(repoRoot, cleanSrc);
  assert.ok(fs.existsSync(fullPath), `Image path in index.html does not exist on disk: ${cleanSrc}`);
  imgCount += 1;
}
assert.ok(imgCount >= 6, `Expected at least 6 local images in index.html, found ${imgCount}`);

console.log(`OK: ${usedKeys.size} i18n keys verified across ${LANGUAGES.length} languages, 0 broken image paths (${imgCount} local imgs checked), #site-lang removed from header.`);
