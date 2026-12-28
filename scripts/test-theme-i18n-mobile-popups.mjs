#!/usr/bin/env node
/*
[PT-BR]: Testes de regressão automatizados para tema salvo vs sistema, detecção de idioma navigator.languages, contraste de botões no modo escuro e pop-ups mobile (lightbox e painel de acessibilidade).
[EN-GB]: Automated regression tests for saved vs system theme, navigator.languages detection, dark-mode button contrast, and mobile popups (lightbox and accessibility panel).
[AI-CTX]:
@llm-context: Standalone Node.js regression test at scripts/test-theme-i18n-mobile-popups.mjs (zero external dependencies).
@llm-invariant: Verifies WCAG AA contrast ratios for critical button pairs, saved preference precedence, ordered language mapping, safe-area/touch-target CSS, and scroll-lock restoration invariants.
@llm-workflow: Run via node scripts/test-theme-i18n-mobile-popups.mjs.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');

const i18n = require(path.join(repoRoot, 'assets/js/i18n.js'));
const indexHtml = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const styleCss = fs.readFileSync(path.join(repoRoot, 'assets/css/style.css'), 'utf8');
const a11yCss = fs.readFileSync(path.join(repoRoot, 'assets/css/a11y-panel.css'), 'utf8');
const a11yJs = fs.readFileSync(path.join(repoRoot, 'assets/js/a11y-panel.js'), 'utf8');
const mainJs = fs.readFileSync(path.join(repoRoot, 'assets/js/main.js'), 'utf8');

function hexToRgb(hex) {
  const clean = hex.replace('#', '');
  return [
    parseInt(clean.slice(0, 2), 16),
    parseInt(clean.slice(2, 4), 16),
    parseInt(clean.slice(4, 6), 16)
  ];
}

function luminance(hex) {
  const [r, g, b] = hexToRgb(hex).map((v) => {
    const s = v / 255;
    return s <= 0.03928 ? s / 12.92 : Math.pow((s + 0.055) / 1.055, 2.4);
  });
  return 0.2126 * r + 0.7152 * g + 0.0722 * b;
}

function contrastRatio(fg, bg) {
  const l1 = luminance(fg);
  const l2 = luminance(bg);
  const light = Math.max(l1, l2);
  const dark = Math.min(l1, l2);
  return (light + 0.05) / (dark + 0.05);
}

function makeMemoryStorage(initial = {}) {
  const map = new Map(Object.entries(initial));
  return {
    getItem: (k) => (map.has(k) ? map.get(k) : null),
    setItem: (k, v) => map.set(k, String(v))
  };
}

let passed = 0;
function test(name, fn) {
  fn();
  passed += 1;
  console.log(`PASS: ${name}`);
}

// 1. Theme: pre-paint script and saved preference precedence
test('index.html has synchronous pre-paint theme script before stylesheets', () => {
  const scriptIdx = indexHtml.indexOf("localStorage.getItem('tenorio_a11y_prefs')");
  const styleIdx = indexHtml.indexOf('assets/css/style.css');
  assert.ok(scriptIdx > -1, 'pre-paint theme script must exist in index.html');
  assert.ok(styleIdx > -1, 'style.css link must exist in index.html');
  assert.ok(scriptIdx < styleIdx, 'pre-paint theme script must execute before style.css');
  assert.match(indexHtml, /typeof parsed\.dark === 'boolean'/);
});

test('a11y-panel.js never lets prefers-color-scheme override saved dark preference', () => {
  assert.match(a11yJs, /function hasSavedDarkPref\(\)/);
  assert.match(a11yJs, /if \(hasSavedDarkPref\(\)\) return;/);
  assert.match(a11yJs, /window\.addEventListener\('pageshow'/);
  assert.match(a11yJs, /var hasDark = parsed && typeof parsed\.dark === 'boolean';/);
});

// 2. Language detection: navigator.languages order, fallback pt-BR, saved wins
test('i18n detects navigator.languages in order and maps prefixes', () => {
  assert.equal(i18n.detectBrowserLanguage({ languages: ['fr-FR', 'en-US', 'pt-BR'] }), 'en-GB');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['uk-UA', 'en-GB'] }), 'uk');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['ua', 'pt-BR'] }), 'uk');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['it-IT'] }), 'it');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['es-AR'] }), 'es');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['pt-PT'] }), 'pt-BR');
  assert.equal(i18n.detectBrowserLanguage({ languages: ['de-DE', 'ja-JP'] }), 'pt-BR');
  assert.equal(i18n.detectBrowserLanguage({ languages: [], language: 'it' }), 'it');
  assert.equal(i18n.detectBrowserLanguage({ languages: [], language: '' }), 'pt-BR');
});

test('i18n saved preference always beats navigator.languages', () => {
  const store = makeMemoryStorage({ tenorio_lang: 'es' });
  const nav = { languages: ['uk-UA', 'en-US'] };
  assert.equal(i18n.readLanguagePreference(store, nav), 'es');
});

test('i18n empty storage falls back to navigator.languages', () => {
  const store = makeMemoryStorage();
  const nav = { languages: ['de-DE', 'it-IT'] };
  assert.equal(i18n.readLanguagePreference(store, nav), 'it');
});

// 3. Contrast & dark/light button states
test('filter-btn[aria-pressed="true"] does not use var(--ink) white-on-white in dark mode', () => {
  assert.doesNotMatch(styleCss, /\.filter-btn\[aria-pressed="true"\]\{background:#F7F4EF;color:var\(--ink\)\}/);
  assert.match(styleCss, /\.filter-btn\[aria-pressed="true"\][^{]*\{background:#F7F4EF;color:#1C140D/);
  assert.match(a11yCss, /html\.a11y-dark \.filter-btn\[aria-pressed='true'\]/);
});

test('dark-section secondary text uses #D6CCC0 instead of var(--line)', () => {
  assert.doesNotMatch(styleCss, /\.section-dark \.kicker,\.section-dark \.section-lead\{color:var\(--line\)\}/);
  assert.doesNotMatch(styleCss, /\.consent-note\{margin:0;font-size:\.88rem;color:var\(--line\)\}/);
  assert.doesNotMatch(styleCss, /\.cta-band p\{max-width:52ch;color:var\(--line\)/);
  assert.match(styleCss, /\.section-dark \.kicker,\.section-dark \.section-lead\{color:#D6CCC0\}/);
});

test('critical button and text color pairs meet WCAG AA (>= 4.5:1)', () => {
  const pairs = [
    ['active filter btn', '#1C140D', '#F7F4EF'],
    ['dark section secondary text', '#D6CCC0', '#140E09'],
    ['dark section primary text', '#F7F4EF', '#2C1F14'],
    ['dark btn-primary', '#F7F4EF', '#8B5E3C'],
    ['dark btn-primary hover', '#F7F4EF', '#6B462B'],
    ['a11y dark pressed btn', '#2C1F14', '#EDE7DD'],
    ['light mode primary btn', '#F7F4EF', '#2C1F14']
  ];
  for (const [label, fg, bg] of pairs) {
    const ratio = contrastRatio(fg, bg);
    assert.ok(ratio >= 4.5, `${label} (${fg} on ${bg}) contrast ${ratio.toFixed(2)}:1 < 4.5:1`);
  }
});

// 4. Mobile popups: lightbox & a11y panel
test('lightbox and a11y panel enforce safe-area, overscroll-behavior, and 44px touch targets', () => {
  assert.match(styleCss, /\.lightbox[^{]*\{[^}]*env\(safe-area-inset-/);
  assert.match(styleCss, /\.lightbox[^{]*\{[^}]*overscroll-behavior:contain/);
  assert.match(styleCss, /\.lightbox-btn\{[^}]*min-width:44px;min-height:44px/);
  assert.match(a11yCss, /\.a11y-backdrop\s*\{/);
  assert.match(a11yCss, /\.a11y-panel\s*\{[^}]*env\(safe-area-inset-/);
  assert.match(a11yCss, /\.a11y-panel\s*\{[^}]*overscroll-behavior:\s*contain/);
  assert.match(a11yCss, /\.a11y-close-btn\s*\{[^}]*min-height:\s*44px/);
  assert.match(a11yCss, /\.a11y-lang-btn\s*\{[^}]*min-height:\s*44px/);
});

test('lightbox and a11y panel lock/restore scroll, trap Tab, and handle Escape/backdrop/pagehide', () => {
  assert.match(mainJs, /function restoreLightboxScroll\(\)/);
  assert.match(mainJs, /function closeLightbox\(\)/);
  assert.match(mainJs, /event\.key === 'Escape'/);
  assert.match(mainJs, /event\.key === 'ArrowLeft'/);
  assert.match(mainJs, /event\.key === 'ArrowRight'/);
  assert.match(mainJs, /event\.key === 'Tab'/);
  assert.match(mainJs, /window\.addEventListener\('pagehide', restoreLightboxScroll\)/);

  assert.match(a11yJs, /function restoreScroll\(\)/);
  assert.match(a11yJs, /backdrop\.addEventListener\('click'/);
  assert.match(a11yJs, /window\.addEventListener\('pagehide'/);
  assert.match(a11yJs, /event\.key === 'Escape'/);
  assert.match(a11yJs, /event\.key === 'Tab'/);
});

console.log(`OK: ${passed} regression tests passed.`);
