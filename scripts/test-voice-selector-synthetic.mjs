#!/usr/bin/env node
/*
[PT-BR]: Prova sintética e testes de regressão do seletor de voz, sem publicar manifesto nem usar áudio real.
[EN-GB]: Synthetic proof and regression tests for the voice selector, without publishing a manifest or using real audio.
[AI-CTX]:
@llm-context: Standalone synthetic regression test at scripts/test-voice-selector-synthetic.mjs for issue #171.
@llm-invariant: Zero production edits, zero manifest publishing, zero real voices or PII; uses only in-memory synthetic fixtures and Node.js built-ins.
@llm-workflow: Run via node scripts/test-voice-selector-synthetic.mjs.
*/
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const require = createRequire(import.meta.url);
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const voiceAudio = require(path.join(root, 'assets/js/voice-audio.js'));
const pageSpeech = require(path.join(root, 'assets/js/page-speech.js'));

const ORIGIN = 'https://tenorio.fot.br';
const SYNTHETIC_TEXT = 'Synthetic test paragraph  for   voice selector.';
const SYNTHETIC_HASH = crypto
  .createHash('sha256')
  .update(voiceAudio.normalizeText(SYNTHETIC_TEXT))
  .digest('hex');

function createWindowStub() {
  const listeners = new Map();
  return {
    location: { href: `${ORIGIN}/`, origin: ORIGIN },
    crypto: crypto.webcrypto,
    addEventListener(event, handler) {
      listeners.set(event, handler);
    },
    emit(event) {
      const handler = listeners.get(event);
      if (handler) handler();
    }
  };
}

function createAudioDocumentStub(options = {}) {
  const created = [];
  return {
    created,
    createElement(tag) {
      assert.equal(tag, 'audio');
      const instance = {
        preload: '',
        src: '',
        paused: false,
        loaded: false,
        onended: null,
        onerror: null,
        pause() { this.paused = true; },
        removeAttribute(attr) { if (attr === 'src') this.src = ''; },
        load() { this.loaded = true; },
        play() {
          if (options.playImpl) return options.playImpl(instance);
          return Promise.resolve();
        }
      };
      created.push(instance);
      return instance;
    }
  };
}

function deferred() {
  let resolve;
  let reject;
  const promise = new Promise((res, rej) => {
    resolve = res;
    reject = rej;
  });
  return { promise, resolve, reject };
}

async function flushMicrotasks() {
  await new Promise((resolve) => setTimeout(resolve, 25));
}

async function asyncTest(name, fn) {
  await fn();
  console.log(`PASS: ${name}`);
}

function test(name, fn) {
  fn();
  console.log(`PASS: ${name}`);
}

test('page-speech synthetic selector disables browser voices and keeps strict rate allowlist', () => {
  const seen = [];
  const reader = pageSpeech.createController({
    getLanguage: () => 'pt-BR',
    onVoices: (available, selected) => seen.push({ available, selected })
  });
  assert.deepEqual(seen[0], { available: [], selected: null });
  assert.deepEqual(reader.getMatchingVoices('pt-BR'), []);
  assert.deepEqual(reader.refreshVoices(), []);
  assert.equal(reader.setVoice('synthetic-voice-pt-BR'), false);
  assert.equal(reader.setVoice(''), false);
  for (const allowed of [0.75, 1, 1.25, 1.5]) {
    assert.equal(reader.setRate(allowed), true, `rate ${allowed}`);
    assert.equal(reader.getRate(), allowed);
  }
  for (const denied of [0, 0.5, 2, NaN]) {
    assert.equal(reader.setRate(denied), false, `rate ${denied}`);
  }
});

await asyncTest('selector picks exact (sectionId, locale) synthetic entry and appends lowercase hash cache-bust', async () => {
  const hashUpper = 'AB'.repeat(32);
  const manifest = {
    entries: [
      {
        id: 'inicio',
        locale: 'pt-BR',
        status: 'ready',
        textSha256: SYNTHETIC_HASH,
        audioPath: 'assets/audio/voice/pt-BR/inicio.mp3',
        audioSha256: hashUpper
      },
      {
        id: 'inicio',
        locale: 'en-GB',
        status: 'ready',
        textSha256: SYNTHETIC_HASH,
        audioPath: 'assets/audio/voice/en-GB/inicio.mp3',
        audioSha256: 'cd'.repeat(32)
      }
    ]
  };
  let currentLang = 'en-GB';
  const statuses = [];
  const fallbacks = [];
  const doc = createAudioDocumentStub();
  const win = createWindowStub();
  const controller = voiceAudio.createController({
    fetch: async () => ({ ok: true, json: async () => manifest }),
    document: doc,
    window: win,
    crypto: crypto.webcrypto,
    getLanguage: () => currentLang,
    onStatus: (s) => statuses.push(s),
    onFallback: (t) => fallbacks.push(t)
  });

  controller.play('inicio', SYNTHETIC_TEXT);
  await flushMicrotasks();
  assert.equal(doc.created.length, 1);
  assert.equal(doc.created[0].preload, 'none');
  assert.equal(doc.created[0].src, `${ORIGIN}/assets/audio/voice/en-GB/inicio.mp3?v=${'cd'.repeat(32)}`);
  assert.deepEqual(fallbacks, []);
  assert.ok(statuses.includes('speaking'));

  currentLang = 'pt-BR';
  controller.play('inicio', SYNTHETIC_TEXT);
  await flushMicrotasks();
  assert.equal(doc.created.length, 2);
  assert.equal(doc.created[1].src, `${ORIGIN}/assets/audio/voice/pt-BR/inicio.mp3?v=${hashUpper.toLowerCase()}`);
});

await asyncTest('selector never falls back cross-locale when requested locale is missing or non-ready', async () => {
  const manifest = {
    entries: [
      {
        id: 'inicio',
        locale: 'pt-BR',
        status: 'ready',
        textSha256: SYNTHETIC_HASH,
        audioPath: 'assets/audio/voice/pt-BR/inicio.mp3',
        audioSha256: 'ef'.repeat(32)
      },
      {
        id: 'inicio',
        locale: 'it',
        status: 'draft',
        textSha256: SYNTHETIC_HASH,
        audioPath: 'assets/audio/voice/it/inicio.mp3',
        audioSha256: '11'.repeat(32)
      }
    ]
  };
  for (const lang of ['uk', 'it']) {
    const doc = createAudioDocumentStub();
    const fallbacks = [];
    const controller = voiceAudio.createController({
      fetch: async () => ({ ok: true, json: async () => manifest }),
      document: doc,
      window: createWindowStub(),
      crypto: crypto.webcrypto,
      getLanguage: () => lang,
      onFallback: (t) => fallbacks.push(t)
    });
    controller.play('inicio', SYNTHETIC_TEXT);
    await flushMicrotasks();
    assert.equal(doc.created.length, 0, `no cross-locale audio for ${lang}`);
    assert.deepEqual(fallbacks, [SYNTHETIC_TEXT], `fallback triggered for ${lang}`);
  }
});

await asyncTest('selector cancels stale in-flight request on stop or languagechange without creating audio', async () => {
  const pending = deferred();
  const doc = createAudioDocumentStub();
  const win = createWindowStub();
  const fallbacks = [];
  const controller = voiceAudio.createController({
    fetch: () => pending.promise,
    document: doc,
    window: win,
    crypto: crypto.webcrypto,
    getLanguage: () => 'pt-BR',
    onFallback: (t) => fallbacks.push(t)
  });

  controller.play('inicio', SYNTHETIC_TEXT);
  win.emit('languagechange');
  pending.resolve({
    ok: true,
    json: async () => ({
      entries: [{
        id: 'inicio',
        locale: 'pt-BR',
        status: 'ready',
        textSha256: SYNTHETIC_HASH,
        audioPath: 'assets/audio/voice/pt-BR/inicio.mp3',
        audioSha256: '22'.repeat(32)
      }]
    })
  });
  await flushMicrotasks();
  assert.equal(doc.created.length, 0);
  assert.deepEqual(fallbacks, []);
  assert.equal(controller.isActive(), false);
});

await asyncTest('selector omits invalid audioSha256 query param and falls back on resume failure', async () => {
  let playCalls = 0;
  const doc = createAudioDocumentStub({
    playImpl() {
      playCalls += 1;
      if (playCalls === 1) return Promise.resolve();
      return Promise.reject(new Error('synthetic resume failure'));
    }
  });
  const fallbacks = [];
  const controller = voiceAudio.createController({
    fetch: async () => ({
      ok: true,
      json: async () => ({
        entries: [{
          id: 'inicio',
          locale: 'es',
          status: 'ready',
          textSha256: SYNTHETIC_HASH,
          audioPath: 'assets/audio/voice/es/inicio.mp3',
          audioSha256: 'not-a-sha256'
        }]
      })
    }),
    document: doc,
    window: createWindowStub(),
    crypto: crypto.webcrypto,
    getLanguage: () => 'es',
    onFallback: (t) => fallbacks.push(t)
  });

  assert.equal(controller.pause(), false);
  assert.equal(controller.resume(), false);

  controller.play('inicio', SYNTHETIC_TEXT);
  await flushMicrotasks();
  assert.equal(doc.created[0].src, `${ORIGIN}/assets/audio/voice/es/inicio.mp3`);
  assert.equal(controller.pause(), true);
  assert.equal(controller.resume(), true);
  await flushMicrotasks();
  assert.deepEqual(fallbacks, [SYNTHETIC_TEXT]);
  assert.equal(controller.isActive(), false);
});

console.log('OK: synthetic voice selector proof and regression suite passed (no manifest published).');
