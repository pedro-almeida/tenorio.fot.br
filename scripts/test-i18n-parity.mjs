#!/usr/bin/env node
/*
[PT-BR]: Verifica paridade offline entre chaves pt-BR e en-GB (mínimo de 42 chaves), garante que páginas legais não recebam data-i18n e inclui autoteste negativo.
[EN-GB]: Verifies offline parity between pt-BR and en-GB keys (minimum 42 keys), ensures legal pages have no data-i18n attributes, and runs a negative self-test.
[AI-CTX]:
@llm-context: Offline PT/EN i18n parity check at scripts/test-i18n-parity.mjs validating i18n.json, i18n-data.js, portfolio-i18n.js, and untranslated legal pages.
@llm-invariant: Fails if any key is missing or empty in pt-BR or en-GB, if fewer than 42 keys exist in the main dictionaries, or if privacidade.html/termos.html contain data-i18n attributes.
@llm-workflow: Run offline via node scripts/test-i18n-parity.mjs (also invoked by .github/workflows/ci.yml).
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const MIN_MAIN_KEYS = 42;

function isPlainObject(value) {
  return value !== null && typeof value === 'object' && !Array.isArray(value);
}

function assertPtEnParity(ptDict, enDict, label, minKeys = 0) {
  assert.ok(isPlainObject(ptDict), `${label}: pt-BR dictionary must be a plain object`);
  assert.ok(isPlainObject(enDict), `${label}: en-GB dictionary must be a plain object`);

  const ptKeys = Object.keys(ptDict).sort();
  const enKeys = Object.keys(enDict).sort();
  const ptSet = new Set(ptKeys);
  const enSet = new Set(enKeys);

  if (minKeys > 0) {
    assert.ok(
      ptKeys.length >= minKeys,
      `${label}: expected at least ${minKeys} pt-BR keys, found ${ptKeys.length}`
    );
  }

  const missingInEn = ptKeys.filter((key) => !enSet.has(key));
  const missingInPt = enKeys.filter((key) => !ptSet.has(key));

  assert.equal(
    missingInEn.length,
    0,
    `${label}: missing ${missingInEn.length} key(s) in en-GB: ${missingInEn.join(', ')}`
  );
  assert.equal(
    missingInPt.length,
    0,
    `${label}: missing ${missingInPt.length} key(s) in pt-BR: ${missingInPt.join(', ')}`
  );

  for (const key of ptKeys) {
    assert.equal(typeof ptDict[key], 'string', `${label}: pt-BR["${key}"] must be a string`);
    assert.ok(ptDict[key].trim().length > 0, `${label}: pt-BR["${key}"] must not be empty`);
    assert.equal(typeof enDict[key], 'string', `${label}: en-GB["${key}"] must be a string`);
    assert.ok(enDict[key].trim().length > 0, `${label}: en-GB["${key}"] must not be empty`);
  }

  return ptKeys.length;
}

function flattenPortfolioDict(dict, label) {
  assert.ok(isPlainObject(dict), `${label}: dictionary must be a plain object`);
  const flat = {
    expand: dict.expand,
    position: dict.position
  };
  assert.ok(isPlainObject(dict.photos), `${label}: photos must be a plain object`);
  for (const [id, entry] of Object.entries(dict.photos)) {
    assert.ok(isPlainObject(entry), `${label}: photos.${id} must be a plain object`);
    flat[`photos.${id}.title`] = entry.title;
    flat[`photos.${id}.alt`] = entry.alt;
  }
  return flat;
}

// 1. Validate assets/data/i18n.json (pt-BR vs en-GB, >= 42 keys).
const i18nJson = JSON.parse(fs.readFileSync(path.join(repoRoot, 'assets/data/i18n.json'), 'utf8'));
assert.ok(isPlainObject(i18nJson.translations), 'i18n.json must define translations object');
const jsonCount = assertPtEnParity(
  i18nJson.translations['pt-BR'],
  i18nJson.translations['en-GB'],
  'assets/data/i18n.json',
  MIN_MAIN_KEYS
);

// 2. Validate assets/js/i18n-data.js (pt-BR vs en-GB, >= 42 keys).
const i18nDataSandbox = { window: {} };
vm.runInNewContext(fs.readFileSync(path.join(repoRoot, 'assets/js/i18n-data.js'), 'utf8'), i18nDataSandbox);
const i18nData = i18nDataSandbox.window.TENORIO_I18N_DATA;
assert.ok(i18nData && isPlainObject(i18nData.translations), 'i18n-data.js must define window.TENORIO_I18N_DATA.translations');
const jsCount = assertPtEnParity(
  i18nData.translations['pt-BR'],
  i18nData.translations['en-GB'],
  'assets/js/i18n-data.js',
  MIN_MAIN_KEYS
);

// 3. Validate assets/js/portfolio-i18n.js (pt-BR vs en-GB, flattened).
const portfolioSandbox = { window: {} };
vm.runInNewContext(fs.readFileSync(path.join(repoRoot, 'assets/js/portfolio-i18n.js'), 'utf8'), portfolioSandbox);
const portfolioI18n = portfolioSandbox.window.TENORIO_PORTFOLIO_I18N;
assert.ok(isPlainObject(portfolioI18n), 'portfolio-i18n.js must define window.TENORIO_PORTFOLIO_I18N');
const portfolioCount = assertPtEnParity(
  flattenPortfolioDict(portfolioI18n['pt-BR'], 'portfolio-i18n.js[pt-BR]'),
  flattenPortfolioDict(portfolioI18n['en-GB'], 'portfolio-i18n.js[en-GB]'),
  'assets/js/portfolio-i18n.js'
);

// 4. Legal pages guard: legal text must remain untranslated (zero data-i18n* attributes).
const legalPages = ['privacidade.html', 'termos.html'];
const dataI18nAttrRe = /\bdata-i18n(?:-[a-z-]+)?\s*=/i;
for (const page of legalPages) {
  const html = fs.readFileSync(path.join(repoRoot, page), 'utf8');
  assert.equal(
    dataI18nAttrRe.test(html),
    false,
    `${page} must not contain data-i18n attributes (legal text must remain untranslated)`
  );
}

// 5. Negative self-test: deleting one en-GB key must fail parity check mentioning that key.
const sampleKey = Object.keys(i18nJson.translations['pt-BR']).sort()[0];
const brokenEnDict = { ...i18nJson.translations['en-GB'] };
delete brokenEnDict[sampleKey];
assert.throws(
  () => assertPtEnParity(i18nJson.translations['pt-BR'], brokenEnDict, 'self-test', MIN_MAIN_KEYS),
  (err) => err instanceof assert.AssertionError && err.message.includes(sampleKey),
  `Negative self-test must fail and mention missing key "${sampleKey}"`
);

console.log(
  `OK: pt-BR/en-GB parity verified (i18n.json: ${jsonCount} keys >= ${MIN_MAIN_KEYS}, i18n-data.js: ${jsCount} keys >= ${MIN_MAIN_KEYS}, portfolio-i18n.js: ${portfolioCount} keys), legal pages untouched (${legalPages.join(', ')}), negative self-test passed (missing "${sampleKey}" caught).`
);
