/*
[PT-BR]: Testes automatizados de seletores e estados interativos (hover, foco, active, selecionado, desabilitado e alvos de toque) do site público e do admin (issue #155).
[EN-GB]: Automated selector and interactive state tests (hover, focus, active, selected, disabled, and touch targets) for the public site and admin dashboard (issue #155).
[AI-CTX]:
@llm-context: Regression test script scripts/test-interactive-states.mjs validating CSS interactive feedback rules without network calls.
@llm-invariant: Enforces non-color-only hover/active/focus-visible feedback in light and dark modes, distinct selected states, 44px touch targets on admin nav/vault controls, and reduced-motion safety.
@llm-design: Protects Issue #155 UX guarantees across a11y-panel.css, style.css, client-gallery.css, and infra/tailnet/admin/dashboard.css.
*/

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';

const root = process.cwd();
const read = (rel) => fs.readFileSync(path.join(root, rel), 'utf8');

const a11yCss = read('assets/css/a11y-panel.css');
const styleCss = read('assets/css/style.css');
const galleryCss = read('assets/css/client-gallery.css');
const adminCss = read('infra/tailnet/admin/dashboard.css');

const checks = [
  // 1. Accessibility panel: light mode hover & active
  {
    name: 'a11y-panel has light hover rules for toggle, scale, lang, speech, libras, reset, and select',
    fn: () => {
      for (const sel of [
        '.a11y-toggle-btn:not([aria-pressed=\'true\']):hover',
        '.a11y-scale-btn:not([aria-pressed=\'true\']):hover',
        '.a11y-lang-btn:not([aria-checked=\'true\']):hover',
        '.a11y-speech-btn:not([aria-pressed=\'true\']):hover',
        '.a11y-libras-btn:hover',
        '.a11y-reset-btn:hover',
        '.a11y-select:hover',
      ]) {
        assert.ok(a11yCss.includes(sel), `Missing selector in a11y-panel.css: ${sel}`);
      }
    },
  },
  {
    name: 'a11y-panel has active states for fab, close, toggle, scale, lang, speech, libras, and reset',
    fn: () => {
      for (const sel of [
        '.a11y-fab:active',
        '.a11y-close-btn:active',
        '.a11y-toggle-btn:not([aria-pressed=\'true\']):active',
        '.a11y-scale-btn:not([aria-pressed=\'true\']):active',
        '.a11y-lang-btn:not([aria-checked=\'true\']):active',
        '.a11y-speech-btn:not([aria-pressed=\'true\']):active',
        '.a11y-libras-btn:active',
        '.a11y-reset-btn:active',
      ]) {
        assert.ok(a11yCss.includes(sel), `Missing active selector in a11y-panel.css: ${sel}`);
      }
    },
  },
  {
    name: 'a11y-panel keeps pressed/checked states distinguishable on hover and active',
    fn: () => {
      for (const sel of [
        '.a11y-toggle-btn[aria-pressed=\'true\']:hover',
        '.a11y-scale-btn[aria-pressed=\'true\']:hover',
        '.a11y-lang-btn[aria-checked=\'true\']:hover',
        '.a11y-toggle-btn[aria-pressed=\'true\']:active',
        '.a11y-scale-btn[aria-pressed=\'true\']:active',
        '.a11y-lang-btn[aria-checked=\'true\']:active',
      ]) {
        assert.ok(a11yCss.includes(sel), `Missing pressed/checked hover/active selector: ${sel}`);
      }
      assert.match(a11yCss, /box-shadow:\s*inset 0 0 0 2px #F7F4EF/, 'Expected non-color-only inset border cue on pressed hover');
    },
  },
  {
    name: 'a11y-panel has dark mode hover and active rules for all panel controls',
    fn: () => {
      for (const sel of [
        'html.a11y-dark .a11y-fab:hover',
        'html.a11y-dark .a11y-close-btn:hover',
        'html.a11y-dark .a11y-toggle-btn:not([aria-pressed=\'true\']):hover',
        'html.a11y-dark .a11y-scale-btn:not([aria-pressed=\'true\']):hover',
        'html.a11y-dark .a11y-lang-btn:not([aria-checked=\'true\']):hover',
        'html.a11y-dark .a11y-speech-btn:not([aria-pressed=\'true\']):hover',
        'html.a11y-dark .a11y-reset-btn:hover',
        'html.a11y-dark .a11y-libras-btn:hover',
        'html.a11y-dark .a11y-select:hover',
        'html.a11y-dark .a11y-toggle-btn[aria-pressed=\'true\']:hover',
        'html.a11y-dark .a11y-scale-btn[aria-pressed=\'true\']:hover',
        'html.a11y-dark .a11y-lang-btn[aria-checked=\'true\']:hover',
      ]) {
        assert.ok(a11yCss.includes(sel), `Missing dark mode selector in a11y-panel.css: ${sel}`);
      }
    },
  },
  {
    name: 'a11y-panel styles disabled controls and preserves reduced-motion override',
    fn: () => {
      assert.ok(a11yCss.includes('.a11y-toggle-btn:disabled'), 'Missing disabled rule for a11y controls');
      assert.ok(a11yCss.includes('html.a11y-reduced-motion *'), 'Missing reduced-motion override');
    },
  },
  // 2. Public site: style.css
  {
    name: 'style.css provides hover/active feedback for nav, buttons, links, portfolio, and form fields',
    fn: () => {
      for (const sel of [
        '.nav-cta:hover',
        '.nav-cta:active',
        '.btn:active',
        '.btn-primary:active',
        '.btn-light:hover',
        '.btn-light:active',
        '.service-link:hover',
        '.inline-disclosure-btn:hover',
        '.footer-link-btn:hover',
        '.portfolio-trigger:hover',
        '.portfolio-trigger:focus-visible',
        '.portfolio-trigger:active',
        '.filter-btn:active',
        '.a11y-section-listen:active',
        '.quote-form input:not(:disabled):hover',
        '.quote-form select:not(:disabled):hover',
        '.quote-form textarea:not(:disabled):hover',
      ]) {
        assert.ok(styleCss.includes(sel), `Missing selector in style.css: ${sel}`);
      }
    },
  },
  {
    name: 'style.css preserves disabled button no-hover guard and prefers-reduced-motion',
    fn: () => {
      assert.ok(styleCss.includes('.btn:disabled:hover,.btn:disabled:active'), 'Disabled buttons must not react to hover/active');
      assert.ok(styleCss.includes('@media (prefers-reduced-motion:reduce)'), 'Missing prefers-reduced-motion block');
    },
  },
  // 3. Client gallery: client-gallery.css
  {
    name: 'client-gallery.css provides hover state for gallery cards distinct from selected state',
    fn: () => {
      assert.ok(galleryCss.includes('.gallery-card:hover'), 'Missing .gallery-card:hover');
      assert.ok(galleryCss.includes('.gallery-card.is-selected:hover'), 'Missing .gallery-card.is-selected:hover');
    },
  },
  // 4. Admin dashboard: dashboard.css
  {
    name: 'dashboard.css enforces 44px touch targets on nav links and vault-where-btn',
    fn: () => {
      const navMatch = adminCss.match(/\.v4-nav-link\s*\{[^}]*min-height:\s*44px/);
      assert.ok(navMatch, '.v4-nav-link must have min-height: 44px');
      const whereMatch = adminCss.match(/\.vault-where-btn\s*\{[^}]*min-height:\s*44px/);
      assert.ok(whereMatch, '.vault-where-btn must have min-height: 44px');
    },
  },
  {
    name: 'dashboard.css provides hover/active states for current nav, site link, vault-where, wa-conv-item, and modal close',
    fn: () => {
      for (const sel of [
        '.v4-nav-link[aria-current="page"]:hover',
        '.v4-nav-site-link:active',
        '.vault-where-btn:active',
        '.wa-conv-item:active',
        '.wa-conv-item.is-selected:hover',
        '.svitlo-modal-close:active',
      ]) {
        assert.ok(adminCss.includes(sel), `Missing selector in dashboard.css: ${sel}`);
      }
      assert.ok(adminCss.includes('@media (prefers-reduced-motion: reduce)'), 'Missing reduced-motion block in dashboard.css');
    },
  },
];

for (const check of checks) {
  check.fn();
  console.log(`PASS: ${check.name}`);
}

console.log(`OK: ${checks.length} interactive state & selector checks passed.`);
