#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação do fluxo público de reserva no front-end (default-OFF, WhatsApp fallback preservado, SIM/NÃO sem pré-seleção, campos dinâmicos de responsável para menor de 18 e resumo somente leitura).
[EN-GB]: Synthetic frontend acceptance tests for the default-OFF public booking UI (WhatsApp fallback preserved, unchecked SIM/NÃO image consent, dynamic <18 guardian fields, and read-only server summary).
[AI-CTX]:
@llm-context: Standalone Node.js test script at scripts/test-public-booking.mjs.
@llm-invariant: Uses synthetic data only; verifies zero network calls when disabled, zero pre-checked consent radios, zero editable total inputs, and safe DOM rendering.
@llm-workflow: Executed locally and in GitHub Actions CI alongside check-consent.mjs and test-site-catalog.mjs.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');

const html = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
const mainJs = require(path.join(repoRoot, 'assets/js/main.js'));
const publicBooking = require(path.join(repoRoot, 'assets/js/public-booking.js'));

// 1. Default-OFF in SITE_CONFIG and static HTML
assert.strictEqual(mainJs.SITE_CONFIG.bookingApiUrl, '', 'SITE_CONFIG.bookingApiUrl must default to empty string');
assert.ok(
  /<div[^>]+id="reserva-online"[^>]*\bhidden\b/.test(html),
  '#reserva-online must carry hidden attribute by default so WhatsApp fallback stays primary when flag is OFF'
);
assert.ok(html.includes('id="form-orcamento"'), 'WhatsApp quote fallback #form-orcamento must remain intact');

// 2. Explicit SIM / NÃO radios with NO default checked, and unchecked terms checkbox
const simTagMatch = /<input\b[^>]*id="imagem-sim"[^>]*>/.exec(html);
const naoTagMatch = /<input\b[^>]*id="imagem-nao"[^>]*>/.exec(html);
const termsTagMatch = /<input\b[^>]*id="reserva-termos"[^>]*>/.exec(html);
assert.ok(simTagMatch, 'Missing #imagem-sim radio input');
assert.ok(naoTagMatch, 'Missing #imagem-nao radio input');
assert.ok(termsTagMatch, 'Missing #reserva-termos checkbox input');
assert.ok(!/\bchecked\b/i.test(simTagMatch[0]), '#imagem-sim must NOT be pre-checked');
assert.ok(!/\bchecked\b/i.test(naoTagMatch[0]), '#imagem-nao must NOT be pre-checked');
assert.ok(!/\bchecked\b/i.test(termsTagMatch[0]), '#reserva-termos must NOT be pre-checked');

// 3. Guardian fieldset hidden by default & zero client-editable price/total/discount inputs
assert.ok(
  /<fieldset[^>]+id="reserva-responsavel-grupo"[^>]*\bhidden\b/.test(html),
  '#reserva-responsavel-grupo must be hidden until birth date indicates < 18'
);
const bookingFormSlice = html.slice(html.indexOf('id="form-reserva-publica"'), html.indexOf('</form>', html.indexOf('id="form-reserva-publica"')));
for (const forbiddenName of ['name="price"', 'name="price_cents"', 'name="amount"', 'name="discount"', 'name="total"']) {
  assert.ok(!bookingFormSlice.includes(forbiddenName), `Booking form must never include client-editable pricing input ${forbiddenName}`);
}

// 4. Age & minor (< 18) detection logic
const refDate = new Date('2026-12-22T12:00:00Z');
assert.strictEqual(publicBooking.calculateAgeYears('2010-12-23', refDate), 15);
assert.strictEqual(publicBooking.isMinorBirthDate('2009-01-01', refDate), true);
assert.strictEqual(publicBooking.isMinorBirthDate('2008-12-22', refDate), false);

// 5. Mock DOM tests: default-OFF config keeps #reserva-online hidden and makes 0 calls when bookingApiUrl is ''
function makeEl(initial = {}) {
  return {
    value: initial.value || '',
    checked: Boolean(initial.checked),
    disabled: false,
    textContent: initial.textContent || '',
    attrs: { ...(initial.attrs || {}) },
    classes: new Set(),
    childNodes: [],
    listeners: {},
    classList: {
      add(c) { this._set.add(c); },
      remove(...cs) { cs.forEach((c) => this._set.delete(c)); }
    },
    setAttribute(k, v) { this.attrs[k] = String(v); },
    removeAttribute(k) { delete this.attrs[k]; },
    hasAttribute(k) { return Object.prototype.hasOwnProperty.call(this.attrs, k); },
    appendChild(child) { this.childNodes.push(child); return child; },
    addEventListener(evt, fn) { this.listeners[evt] = fn; },
    focus() { this.focused = true; }
  };
}

function createMockBookingDom() {
  const elements = {
    'reserva-online': makeEl({ attrs: { hidden: '' } }),
    'form-reserva-publica': makeEl(),
    'reserva-pacote': makeEl({ value: 'essencial' }),
    'reserva-servico': makeEl({ value: 'Retrato profissional' }),
    'reserva-cidade': makeEl({ value: 'Juazeiro do Norte' }),
    'reserva-inicio': makeEl({ value: '2027-02-10T14:00' }),
    'reserva-nome': makeEl({ value: 'Cliente Sintético' }),
    'reserva-cpf': makeEl({ value: '000.111.222-33' }),
    'reserva-email': makeEl({ value: 'cliente.sintetico@example.invalid' }),
    'reserva-telefone': makeEl({ value: '88999001122' }),
    'reserva-nascimento': makeEl({ value: '1995-04-10' }),
    'reserva-observacoes': makeEl({ value: '' }),
    'reserva-responsavel-grupo': makeEl({ attrs: { hidden: '' } }),
    'responsavel-nome': makeEl(),
    'responsavel-cpf': makeEl(),
    'responsavel-parentesco': makeEl(),
    'responsavel-email': makeEl(),
    'responsavel-telefone': makeEl(),
    'imagem-sim': makeEl({ checked: false }),
    'imagem-nao': makeEl({ checked: false }),
    'reserva-termos': makeEl({ checked: true }),
    'reserva-aviso': makeEl(),
    'reserva-etapas': makeEl({ attrs: { hidden: '' } }),
    'resumo-pacote': makeEl(),
    'resumo-tabela': makeEl(),
    'resumo-sinal': makeEl(),
    'resumo-extra': makeEl(),
    'btn-reservar-horario': makeEl()
  };
  Object.values(elements).forEach((e) => { e.classList._set = e.classes; });
  const options = {
    essencial: makeEl(),
    completo: makeEl(),
    premium: makeEl()
  };
  return {
    elements,
    options,
    getElementById(id) { return elements[id] || null; },
    querySelector(sel) {
      const m = /^\[data-booking-option="([^"]+)"\]$/.exec(sel);
      return m ? options[m[1]] || null : null;
    },
    createElement(tag) {
      const created = makeEl();
      created.tagName = tag.toUpperCase();
      created.classList._set = created.classes;
      return created;
    }
  };
}

let networkCount = 0;
const offResult = await publicBooking.loadBookingConfig({ bookingApiUrl: '' }, createMockBookingDom(), async () => {
  networkCount += 1;
  throw new Error('must not fetch when bookingApiUrl is empty');
});
assert.strictEqual(offResult.enabled, false);
assert.strictEqual(networkCount, 0);

// Backend returning booking_public_enabled: false keeps #reserva-online hidden
const serverFlagOffDom = createMockBookingDom();
const serverConfigPayload = {
  booking_public_enabled: false,
  autentique_enabled: false,
  infinitepay_enabled: false,
  pix_discount_configured: false,
  hold_signature_ttl_hours: 24,
  hold_deposit_ttl_hours: 24,
  extra_photo_cents: 1000,
  packages: [
    { package_code: 'essencial', item_id: 'pacote-essencial', name: 'Essencial', treated_photos: 20, pix_price_cents: 29990, card_price_cents: 32990, deposit_card_base_cents: 16495 },
    { package_code: 'completo', item_id: 'pacote-completo', name: 'Completo', treated_photos: 35, pix_price_cents: 39990, card_price_cents: 43990, deposit_card_base_cents: 21995 },
    { package_code: 'premium', item_id: 'pacote-premium', name: 'Premium', treated_photos: 50, pix_price_cents: 49990, card_price_cents: 54990, deposit_card_base_cents: 27495 }
  ]
};
const flagOffRes = await publicBooking.loadBookingConfig(
  { bookingApiUrl: 'https://api.example.invalid' },
  serverFlagOffDom,
  async () => ({ status: 200, json: async () => serverConfigPayload })
);
assert.strictEqual(flagOffRes.enabled, false);
assert.strictEqual(serverFlagOffDom.elements['reserva-online'].hasAttribute('hidden'), true);

// Backend returning booking_public_enabled: true reveals panel and populates server-computed summary
const enabledDom = createMockBookingDom();
const flagOnRes = await publicBooking.loadBookingConfig(
  { bookingApiUrl: 'https://api.example.invalid' },
  enabledDom,
  async () => ({ status: 200, json: async () => ({ ...serverConfigPayload, booking_public_enabled: true }) })
);
assert.strictEqual(flagOnRes.enabled, true);
assert.strictEqual(enabledDom.elements['reserva-online'].hasAttribute('hidden'), false);
assert.ok(enabledDom.elements['resumo-sinal'].textContent.includes('R$ 164,95'));

// Unchecked SIM/NÃO is rejected on validation
const rejectedNoConsent = publicBooking.collectAndValidateBookingForm(enabledDom, refDate);
assert.strictEqual(rejectedNoConsent, null, 'Must reject form when neither SIM nor NÃO is checked');

// Selecting NÃO succeeds for adult without guardian
enabledDom.elements['imagem-nao'].checked = true;
const validAdult = publicBooking.collectAndValidateBookingForm(enabledDom, refDate);
assert.ok(validAdult, 'Adult with explicit NÃO consent must pass validation');
assert.strictEqual(validAdult.image_use_consent, 'NÃO');
assert.strictEqual(validAdult.guardian, null);
assert.strictEqual(Object.prototype.hasOwnProperty.call(validAdult, 'price_cents'), false);

// Changing birth date to < 18 reveals guardian group and blocks submission until guardian is filled
enabledDom.elements['reserva-nascimento'].value = '2011-05-10';
assert.strictEqual(publicBooking.syncGuardianVisibility(enabledDom, refDate), true);
assert.strictEqual(enabledDom.elements['reserva-responsavel-grupo'].hasAttribute('hidden'), false);
assert.strictEqual(publicBooking.collectAndValidateBookingForm(enabledDom, refDate), null);

enabledDom.elements['responsavel-nome'].value = 'Responsável Sintético';
enabledDom.elements['responsavel-cpf'].value = '444.555.666-77';
enabledDom.elements['responsavel-parentesco'].value = 'mãe';
enabledDom.elements['responsavel-email'].value = 'responsavel.sintetico@example.invalid';
const validMinor = publicBooking.collectAndValidateBookingForm(enabledDom, refDate);
assert.ok(validMinor, 'Minor with complete guardian fields must pass validation');
assert.strictEqual(validMinor.guardian.relationship, 'mãe');

console.log('OK: default-OFF public booking frontend, WhatsApp fallback, unchecked SIM/NÃO, dynamic <18 guardian, and server-only summary verified.');
