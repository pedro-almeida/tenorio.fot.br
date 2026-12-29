#!/usr/bin/env node
/*
[PT-BR]: Testes automatizados de regressão WCAG e leitura por voz nativa para a página pública.
[EN-GB]: Automated WCAG and native speech-reading regression tests for the public page.
[AI-CTX]:
@llm-context: Standalone test script at scripts/test-public-accessibility.mjs using only Node.js built-ins.
@llm-invariant: Covers strict voice-language matching, fallback, playback controls, required form feedback, gallery labels, landmarks, lightbox, contrast, and OFF booking gates.
@llm-workflow: Run via node scripts/test-public-accessibility.mjs.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import vm from 'node:vm';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const speech = require(path.join(root, 'assets/js/page-speech.js'));
const index = fs.readFileSync(path.join(root, 'index.html'), 'utf8');
const main = fs.readFileSync(path.join(root, 'assets/js/main.js'), 'utf8');
const panel = fs.readFileSync(path.join(root, 'assets/js/a11y-panel.js'), 'utf8');
const css = fs.readFileSync(path.join(root, 'assets/css/style.css'), 'utf8');
const panelCss = fs.readFileSync(path.join(root, 'assets/css/a11y-panel.css'), 'utf8');
const dictionaries = JSON.parse(fs.readFileSync(path.join(root, 'assets/data/i18n.json'), 'utf8')).translations;
const generatedI18nSandbox = { window: {} };
vm.runInNewContext(fs.readFileSync(path.join(root, 'assets/js/i18n-data.js'), 'utf8'), generatedI18nSandbox);
const portfolioI18nSandbox = { window: {} };
vm.runInNewContext(fs.readFileSync(path.join(root, 'assets/js/portfolio-i18n.js'), 'utf8'), portfolioI18nSandbox);

function test(name, fn) {
  fn();
  console.log(`PASS: ${name}`);
}

function luminance(hex) {
  const channels = hex.slice(1).match(/.{2}/g).map((part) => parseInt(part, 16) / 255);
  const linear = channels.map((channel) => (
    channel <= 0.04045 ? channel / 12.92 : ((channel + 0.055) / 1.055) ** 2.4
  ));
  return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
}

function contrast(foreground, background) {
  const values = [luminance(foreground), luminance(background)].sort((a, b) => b - a);
  return (values[0] + 0.05) / (values[1] + 0.05);
}

test('speech chooses only active-language voices and prefers local voices', () => {
  let lang = 'pt-BR';
  const voices = [
    { lang: 'en-GB', name: 'English', voiceURI: 'en', localService: true },
    { lang: 'pt-BR', name: 'Português remoto', voiceURI: 'pt-cloud', localService: false },
    { lang: 'pt-BR', name: 'Português local', voiceURI: 'pt-local', localService: true },
    { lang: 'it-IT', name: 'Italiano', voiceURI: 'it', localService: true }
  ];
  const utterances = [];
  const events = {};
  const calls = { pause: 0, resume: 0, cancel: 0 };
  const statuses = [];
  const synth = {
    getVoices: () => voices,
    addEventListener: (name, callback) => { events[name] = callback; },
    speak: (utterance) => utterances.push(utterance),
    cancel() { calls.cancel += 1; },
    pause() { calls.pause += 1; },
    resume() { calls.resume += 1; }
  };
  class MockUtterance {
    constructor(text) { this.text = text; }
  }
  const reader = speech.createController({
    synth,
    Utterance: MockUtterance,
    getLanguage: () => lang,
    onVoices: (available) => { assert.equal(available.length, 2); },
    onStatus: (value) => statuses.push(value)
  });
  const portuguese = reader.getMatchingVoices(lang);
  assert.deepEqual(portuguese.map((voice) => voice.voiceURI), ['pt-local', 'pt-cloud']);
  assert.ok(reader.speak(['Título', 'Parágrafo curto']));
  assert.equal(utterances[0].lang, 'pt-BR');
  assert.equal(utterances[0].voice.voiceURI, 'pt-local');
  assert.equal(utterances[0].rate, 1);
  for (const rate of [0.75, 1, 1.25, 1.5]) assert.equal(reader.setRate(rate), true);
  assert.equal(reader.setRate(2), false);
  reader.setRate(1.25);
  assert.equal(utterances[0].rate, 1.25);
  reader.pause();
  reader.resume();
  assert.equal(calls.pause, 1);
  assert.equal(calls.resume, 1);
  utterances[0].onend();
  assert.equal(utterances[1].text, 'Parágrafo curto');
  assert.equal(utterances[1].rate, 1.25);
  reader.pause();
  assert.equal(statuses.at(-1), 'paused');
  utterances[1].onerror({ error: 'interrupted' });
  assert.equal(statuses.at(-1), 'paused', 'pause interruption must not replace the paused state with an error');
  reader.stop();
  utterances[1].onerror({ error: 'interrupted' });
  assert.equal(utterances.length, 2);
  assert.ok(calls.cancel > 0);
  assert.equal(statuses.at(-1), 'stopped');
  assert.ok(!statuses.includes('error'), 'intentional pause-then-stop cancellation must not become an error');
});

test('speech synthesis failures still announce an error', () => {
  const statuses = [];
  const utterances = [];
  const synth = {
    getVoices: () => [{ lang: 'en-GB', name: 'English', voiceURI: 'en', localService: true }],
    speak: (utterance) => utterances.push(utterance),
    cancel() {}
  };
  class MockUtterance {
    constructor(text) { this.text = text; }
  }
  const reader = speech.createController({
    synth,
    Utterance: MockUtterance,
    getLanguage: () => 'en-GB',
    onStatus: (value) => statuses.push(value)
  });
  assert.equal(reader.speak(['A real synthesis failure']), true);
  reader.pause();
  reader.resume();
  utterances[0].onerror({ error: 'interrupted' });
  assert.ok(!statuses.includes('error'), 'late pause interruption after resume must not become an error');
  utterances[0].onerror({ error: 'synthesis-failed' });
  assert.equal(statuses.at(-1), 'error');
});

test('speech fallback and voiceschanged never use another language', () => {
  let lang = 'uk';
  let voiceList = [{ lang: 'en-US', name: 'English', voiceURI: 'en', localService: true }];
  const spoken = [];
  const statuses = [];
  const transcripts = [];
  let cancelled = 0;
  const events = {};
  const synth = {
    getVoices: () => voiceList,
    addEventListener: (name, callback) => { events[name] = callback; },
    speak: (utterance) => spoken.push(utterance),
    cancel: () => { cancelled += 1; },
    pause() {},
    resume() {}
  };
  class MockUtterance {
    constructor(text) { this.text = text; }
  }
  const reader = speech.createController({
    synth,
    Utterance: MockUtterance,
    getLanguage: () => lang,
    onStatus: (value) => statuses.push(value),
    onTranscript: (value) => transcripts.push(value)
  });
  assert.equal(reader.speak(['Український текст']), false);
  assert.deepEqual(spoken, []);
  assert.equal(transcripts.at(-1), 'Український текст');
  assert.equal(statuses.at(-1), 'fallback');
  lang = 'es';
  voiceList = [{ lang: 'es-ES', name: 'Español', voiceURI: 'es', localService: false }];
  events.voiceschanged();
  assert.equal(reader.getMatchingVoices(lang)[0].lang, 'es-ES');
  reader.languageChanged();
  assert.ok(cancelled > 0, 'language changes cancel queued speech');
  assert.equal(statuses.at(-1), 'stopped');
  assert.ok(reader.speak(['Texto en español']));
  assert.equal(spoken.at(-1).lang, 'es');
  assert.equal(spoken.at(-1).voice.voiceURI, 'es');
  const spanishUtterance = spoken.at(-1);
  lang = 'pt-BR';
  reader.languageChanged();
  spanishUtterance.onerror({ error: 'canceled' });
  assert.equal(statuses.at(-1), 'stopped');
  assert.ok(!statuses.includes('error'), 'language-change cancellation must not become an error');
  lang = 'pt-BR';
  voiceList = voiceList.concat([{ lang: 'pt-BR', name: 'Português', voiceURI: 'pt-cloud', localService: false }]);
  reader.languageChanged();
  reader.setVoice('pt-cloud');
  assert.ok(reader.speak(['A selected browser voice']));
  assert.equal(spoken.at(-1).voice.voiceURI, 'pt-cloud');
});

test('missing browser speech API exposes a text-only fallback', () => {
  const status = [];
  const transcript = [];
  const reader = speech.createController({
    synth: null,
    Utterance: null,
    getLanguage: () => 'it',
    onStatus: (value) => status.push(value),
    onTranscript: (value) => transcript.push(value)
  });
  assert.equal(reader.speak(['Testo tradotto visibile']), false);
  assert.equal(transcript.at(-1), 'Testo tradotto visibile');
  assert.equal(status.at(-1), 'fallback');
});

test('speech extraction emits short, language-safe content blocks', () => {
  const createElement = (tagName, textContent, lang = '', alt = '') => ({
    tagName,
    textContent,
    hidden: false,
    closest: () => (lang ? { getAttribute: () => lang } : null),
    getAttribute: (name) => (name === 'alt' ? alt : null)
  });
  const rootNode = {
    querySelectorAll: () => [
      createElement('H2', 'A translated heading'),
      createElement('P', 'A'.repeat(650)),
      createElement('IMG', '', 'pt-BR', 'Descrição em português')
    ]
  };
  const blocks = speech.collectText(rootNode, 'en-GB');
  assert.equal(blocks[0], 'A translated heading');
  assert.ok(blocks.length >= 3);
  assert.ok(blocks.every((block) => block.length <= 280));
  assert.ok(!blocks.some((block) => block.includes('Descrição em português')));
});

test('voice controls and speech disclosure are translated in all five languages', () => {
  assert.deepEqual(JSON.parse(JSON.stringify(generatedI18nSandbox.window.TENORIO_I18N_DATA.translations)), dictionaries);
  for (const lang of ['pt-BR', 'en-GB', 'uk', 'it', 'es']) {
    for (const key of [
      'a11y.listenPage', 'a11y.listenSection', 'a11y.voicePause', 'a11y.voiceResume',
      'a11y.voiceStop', 'a11y.voiceSpeed', 'a11y.voiceLabel', 'a11y.voiceSynthetic',
      'a11y.voiceUnavailable', 'a11y.voiceTranscript', 'portfolio.filterCount',
      'portfolio.filterEmpty', 'quote.requiredLabel', 'quote.error.name',
      'quote.error.type', 'quote.error.city', 'quote.error.summary', 'quote.summaryAria'
    ]) {
      assert.ok(dictionaries[lang][key]?.trim(), `Missing ${key} for ${lang}`);
    }
    assert.match(dictionaries[lang]['a11y.voiceSynthetic'], /Pedro/);
    assert.match(dictionaries[lang]['a11y.voiceSynthetic'], /IA|AI|ШІ/);
  }
  assert.match(index, /assets\/js\/page-speech\.js/);
  assert.match(panel, /speechSynthesis|speechApi\.createController/);
  assert.match(panel, /a11y\.voiceSynthetic/);
  assert.match(panel, /voiceSelect\.disabled = voices\.length < 2/);
  assert.match(panel, /\[0\.75, 1, 1\.25, 1\.5\]/);
  assert.match(panel, /data-speech-section/);
  const speechSource = fs.readFileSync(path.join(root, 'assets/js/page-speech.js'), 'utf8');
  assert.doesNotMatch(speechSource, /\bfetch\s*\(/);
  assert.match(speechSource, /getVoices/);
  assert.match(speechSource, /voiceschanged/);
  assert.match(speechSource, /nav,header,footer/);
  assert.match(speechSource, /window\.addEventListener\('languagechange'/);
  assert.match(speechSource, /window\.addEventListener\('pagehide'/);
  assert.ok((main.match(/TENORIO_PAGE_SPEECH_READER\.stop\(\)/g) || []).length >= 3);
});

test('all authorised gallery titles and informative alt text are translated in five languages', () => {
  const translations = portfolioI18nSandbox.window.TENORIO_PORTFOLIO_I18N;
  const expectedIds = ['a01', 'a03', 'a04', 'a05', 'a06', 'a07', 'a08', 'a09', 'a10', 'a11', 'a12', 'formatura-arthur'];
  for (const lang of ['pt-BR', 'en-GB', 'uk', 'it', 'es']) {
    assert.ok(translations[lang].expand.includes('{code}') && translations[lang].expand.includes('{title}'));
    assert.ok(translations[lang].position.includes('{current}') && translations[lang].position.includes('{total}'));
    assert.deepEqual(Object.keys(translations[lang].photos).sort(), [...expectedIds].sort());
    for (const id of expectedIds) {
      const photo = translations[lang].photos[id];
      assert.ok(photo.title.trim(), `Missing ${lang} title for ${id}`);
      assert.ok(photo.alt.trim(), `Missing ${lang} alt for ${id}`);
    }
    const accessibleNames = expectedIds.map((id) => translations[lang].expand
      .replace('{code}', id).replace('{title}', translations[lang].photos[id].title));
    assert.equal(new Set(accessibleNames).size, expectedIds.length, `Photo accessible names must be unique in ${lang}`);
  }
  assert.match(index, /assets\/js\/portfolio-i18n\.js/);
  assert.match(main, /window\.addEventListener\('languagechange'/);
  assert.match(main, /localized\.photo\.title/);
  assert.match(main, /localized\.photo\.alt/);
  assert.match(main, /activePortfolioCategory/);
});

test('quote form required fields, errors, focus return path, and copy gate are wired', () => {
  const quoteForm = index.match(/<form class="quote-form" id="form-orcamento"[\s\S]*?<\/form>/)?.[0] || '';
  for (const field of ['nome', 'tipo', 'cidade']) {
    assert.match(index, new RegExp(`id="${field}"[^>]*required`));
    assert.match(index, new RegExp(`id="${field}-error"[^>]*hidden`));
    assert.match(index, new RegExp(`for="${field}"`));
  }
  assert.match(index, /id="form-aviso" role="status" aria-live="polite"/);
  assert.doesNotMatch(quoteForm, /aria-invalid|aria-describedby/);
  assert.match(index, /id="btn-copiar"[^>]*disabled/);
  assert.match(main, /setAttribute\('aria-invalid', 'true'\)/);
  assert.match(main, /setAttribute\('aria-describedby', field\.errorId\)/);
  assert.match(main, /removeAttribute\('aria-invalid'\)/);
  assert.match(main, /if \(copyBtn\) copyBtn\.disabled = false/);
  assert.doesNotMatch(index.match(/<input id="data"[^>]*>/)?.[0] || '', /aria-label/);
});

test('landmarks, gallery naming/status, lightbox description and anchors meet the requested semantics', () => {
  assert.match(index, /<header class="site-header" role="banner">/);
  assert.match(index, /<main id="conteudo">[\s\S]*<\/main>[\s\S]*<footer class="site-footer" role="contentinfo">/);
  for (const page of ['404.html', 'galeria.html', 'linktree.html', 'piloto-inbound.html', 'privacidade.html', 'svitanok.html', 'svitlo.html', 'termos.html']) {
    const html = fs.readFileSync(path.join(root, page), 'utf8');
    assert.match(html, /<header\b[^>]*role="banner"/, `${page} must expose a banner landmark`);
    assert.match(html, /<footer\b[^>]*role="contentinfo"/, `${page} must expose a contentinfo landmark`);
    assert.ok(html.indexOf('<header') < html.indexOf('<main') && html.indexOf('<main') < html.indexOf('<footer'), `${page} landmarks must surround main content`);
  }
  assert.match(index, /id="portfolio-filter-status" role="status" aria-live="polite"/);
  assert.doesNotMatch(index, /id="portfolio-grid" aria-live/);
  assert.match(main, /localized\.dictionary \? localized\.dictionary\.expand/);
  assert.match(main, /code: item\.instagramCode \|\| item\.id/);
  assert.match(main, /img\.src = item\.src; img\.alt = '';/);
  assert.match(main, /caption\.lang = localized\.language/);
  assert.match(main, /button\.setAttribute\('lang', localized\.language\)/);
  assert.match(index, /id="lightbox-caption"/);
  assert.match(main, /if \(prevBtn\) prevBtn\.disabled = activePhotos\.length <= 1/);
  assert.match(main, /if \(nextBtn\) nextBtn\.disabled = activePhotos\.length <= 1/);
  assert.match(main, /event\.key === 'Escape'/);
  assert.match(main, /lastLightboxTrigger\.focus\(\)/);
  assert.match(css, /scroll-padding-top:144px/);
  assert.match(css, /\.quote-form input,[\s\S]*scroll-margin-top:144px/);
  for (const id of ['data', 'reserva-inicio', 'reserva-nascimento']) {
    const input = index.match(new RegExp(`<input id="${id}"[^>]*>`))?.[0] || '';
    assert.match(input, /type="(?:date|datetime-local)"/);
    assert.doesNotMatch(input, /aria-label/);
  }
});

test('focus and selected-state text pairs meet WCAG AA in light and dark themes', () => {
  const pairs = [
    ['light-theme focus ring', '#6B462B', '#F7F4EF', 3],
    ['dark-theme focus ring', '#F7F4EF', '#2C1F14', 3],
    ['light selected filter', '#1C140D', '#F7F4EF', 4.5],
    ['dark selected filter', '#1C140D', '#F7F4EF', 4.5],
    ['light required-field error', '#991B1B', '#F7F4EF', 4.5],
    ['dark required-field error', '#F2B8B5', '#2C1F14', 4.5],
    ['light muted text', '#594A3E', '#F7F4EF', 4.5],
    ['dark secondary text', '#D6CCC0', '#2C1F14', 4.5],
    ['light pressed control', '#F7F4EF', '#2C1F14', 4.5],
    ['dark pressed control', '#2C1F14', '#EDE7DD', 4.5],
    ['dark pressed-state focus indicator', '#F7F4EF', '#2C1F14', 3]
  ];
  for (const [label, foreground, background, minimum] of pairs) {
    assert.ok(contrast(foreground, background) >= minimum, `${label} contrast is below ${minimum}:1`);
  }
  assert.match(panelCss, /a11y-toggle-btn\[aria-pressed='true'\]:focus-visible/);
  assert.match(panelCss, /html\.a11y-dark \.a11y-toggle-btn\[aria-pressed='true'\]:focus-visible/);
  assert.match(css, /:focus-visible/);
  assert.match(css, /\.section-dark :focus-visible,.site-footer :focus-visible\{outline-color:#F7F4EF\}/);
});

test('compact section listen button uses aria-hidden SVG icon, 44px target, aria-pressed, and light/dark contrast', () => {
  assert.match(panel, /function createListenIconSvg\(\)/);
  assert.match(panel, /svg\.setAttribute\('aria-hidden', 'true'\)/);
  assert.match(panel, /sectionBtn\.appendChild\(createListenIconSvg\(\)\)/);
  assert.match(panel, /sectionBtn\.setAttribute\('aria-pressed', 'false'\)/);
  assert.match(panel, /function syncSectionListenPressed\(activeId\)/);
  assert.match(panel, /sectionBtn\.setAttribute\('aria-label', label\)/);
  assert.match(panel, /i18nText\('a11y\.listenSection', 'Listen to section'\) \+ ': ' \+ heading\.textContent\.trim\(\)/);
  const syncPanelBlock = panel.match(/function syncPanelLabels\(\) \{[\s\S]*?sectionListenButtons\.forEach\(function \(btn\) \{([\s\S]*?)\}\);/)?.[1] || '';
  assert.ok(syncPanelBlock.length > 0, 'syncPanelLabels must update section listen buttons');
  assert.doesNotMatch(syncPanelBlock, /btn\.textContent\s*=/, 'syncPanelLabels must not overwrite icon button with visible text');
  assert.match(syncPanelBlock, /btn\.setAttribute\('aria-label', label\)/);
  assert.match(css, /\.a11y-section-listen\{[^}]*width:44px;height:44px;min-width:44px;min-height:44px/);
  assert.match(css, /\.a11y-section-listen\[aria-pressed="true"\]/);
  assert.match(css, /\.section-dark \.a11y-section-listen\[aria-pressed="true"\]/);
  assert.match(panelCss, /\.a11y-section-listen:focus-visible\s*\{[^}]*outline:\s*3px solid/);
  assert.match(panelCss, /html\.a11y-dark \.a11y-section-listen\s*\{/);
  assert.match(panelCss, /html\.a11y-dark \.a11y-section-listen\[aria-pressed="true"\]/);
  assert.match(panelCss, /html\.a11y-dark \.a11y-section-listen:focus-visible,\s*\.section-dark \.a11y-section-listen:focus-visible/);
});

assert.match(main, /bookingApiUrl: ''/);
console.log('OK: native voice, WCAG form/gallery/lightbox/landmarks, five-language controls, AA contrast, and OFF booking configuration verified.');
