#!/usr/bin/env node
/*
[PT-BR]: Guard automatizado anti-tracker para garantir ausência de pixels, analytics, cookies de anúncio e rastreadores sem consentimento nas páginas públicas.
[EN-GB]: Automated anti-tracker guard verifying zero pixels, analytics, ad cookies, or unconsented trackers in public pages and scripts.
[AI-CTX]:
@llm-context: Standalone Node.js test guard at scripts/test-anti-tracker.mjs run in CI.
@llm-invariant: Fails if any real or simulated pixel/analytics/ad-cookie/tracker appears without explicit consent gating; never adds real trackers or banners to production.
@llm-security: Scans public HTML and assets/js/*.js and exercises negative in-memory fixtures.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');

const TRACKER_RULES = [
  { id: 'ga-gtag', pattern: /\bgtag\s*\(/i, description: 'Google Analytics gtag() call' },
  { id: 'gtm-domain', pattern: /googletagmanager\.com/i, description: 'Google Tag Manager domain' },
  { id: 'ga-domain', pattern: /google-analytics\.com/i, description: 'Google Analytics domain' },
  { id: 'meta-pixel', pattern: /\bfbq\s*\(/i, description: 'Meta/Facebook Pixel fbq() call' },
  { id: 'meta-sdk', pattern: /connect\.facebook\.net/i, description: 'Meta/Facebook SDK domain' },
  { id: 'tiktok-pixel', pattern: /tiktok\.com\/i18n\/pixel/i, description: 'TikTok Pixel URL' },
  { id: 'clarity', pattern: /clarity\.ms/i, description: 'Microsoft Clarity tracker' },
  { id: 'hotjar', pattern: /hotjar\.com/i, description: 'Hotjar tracker' },
  { id: 'plausible', pattern: /plausible\.io/i, description: 'Plausible analytics' },
  { id: 'matomo', pattern: /\bmatomo\b/i, description: 'Matomo analytics' },
  { id: 'doubleclick', pattern: /doubleclick\.net/i, description: 'DoubleClick ad network' },
  { id: 'googlesyndication', pattern: /googlesyndication/i, description: 'Google AdSense/Syndication' },
  { id: 'ga-cookie', pattern: /(?:document\.cookie|Set-Cookie)[^;\n]*\b_ga=/i, description: 'Google Analytics _ga cookie' },
  { id: 'fbp-cookie', pattern: /(?:document\.cookie|Set-Cookie)[^;\n]*\b_fbp=/i, description: 'Meta Pixel _fbp cookie' },
  { id: 'ad-cookie', pattern: /(?:document\.cookie|Set-Cookie)[^;\n]*\bad_cookie=/i, description: 'Advertising cookie ad_cookie' },
  { id: 'simulated-tracker', pattern: /simulated-tracker\.invalid/i, description: 'Simulated tracker fixture domain' }
];

export function detectTrackers(source, label = 'inline') {
  const findings = [];
  for (const rule of TRACKER_RULES) {
    if (rule.pattern.test(source)) {
      findings.push({ label, id: rule.id, description: rule.description });
    }
  }
  return findings;
}

export function assertNoTrackers(source, label = 'inline') {
  const findings = detectTrackers(source, label);
  if (findings.length > 0) {
    const details = findings.map((f) => `${f.id} (${f.description}) in ${f.label}`).join('; ');
    throw new Error(`Anti-tracker guard failed: ${details}`);
  }
}

const publicHtmlFiles = [
  'index.html',
  '404.html',
  'galeria.html',
  'linktree.html',
  'privacidade.html',
  'termos.html',
  'svitanok.html',
  'svitlo.html',
  'piloto-inbound.html'
];

const jsDir = path.join(repoRoot, 'assets', 'js');
const jsFiles = fs.readdirSync(jsDir).filter((name) => name.endsWith('.js')).sort();

// 1. Scan real public HTML and JS files (must have zero trackers)
let scannedCount = 0;
for (const relPath of publicHtmlFiles) {
  const absPath = path.join(repoRoot, relPath);
  if (!fs.existsSync(absPath)) continue;
  const content = fs.readFileSync(absPath, 'utf8');
  assertNoTrackers(content, relPath);
  scannedCount += 1;
}

for (const name of jsFiles) {
  const relPath = `assets/js/${name}`;
  const absPath = path.join(jsDir, name);
  const content = fs.readFileSync(absPath, 'utf8');
  assertNoTrackers(content, relPath);
  scannedCount += 1;
}

// 2. Negative in-memory fixture tests (must FAIL/THROW on every simulated tracker without consent banner)
const negativeFixtures = [
  { name: 'simulated-pixel', code: '<script>fbq("init", "000000000000000");</script>' },
  { name: 'simulated-analytics-ga', code: '<script src="https://www.googletagmanager.com/gtag/js?id=G-TEST0000"></script>' },
  { name: 'simulated-ad-cookie', code: 'document.cookie = "ad_cookie=1; path=/";' },
  { name: 'simulated-ga-cookie', code: 'document.cookie = "_ga=GA1.1.000.000; path=/";' },
  { name: 'simulated-tracker-no-banner', code: '<script src="https://simulated-tracker.invalid/collect.js"></script>' }
];

for (const fixture of negativeFixtures) {
  assert.throws(
    () => assertNoTrackers(fixture.code, fixture.name),
    /Anti-tracker guard failed/,
    `Expected anti-tracker guard to reject fixture: ${fixture.name}`
  );
}

console.log(
  `OK: anti-tracker guard passed (${scannedCount} public files clean, ${negativeFixtures.length} simulated tracker fixtures blocked).`
);
