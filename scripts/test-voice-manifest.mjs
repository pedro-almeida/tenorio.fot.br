#!/usr/bin/env node
/*
[PT-BR]: Testes do manifesto de voz, integridade dos arquivos e carregamento de áudio sob demanda.
[EN-GB]: Tests for the voice manifest, file integrity, and on-demand audio loading.
[AI-CTX]:
@llm-context: Standalone test script for scripts/check-voice-manifest.mjs and assets/js/voice-audio.js.
@llm-invariant: Covers schema, locale coverage, drift, safe paths, ready/pending audio rules, and click-only fetch/playback.
@llm-workflow: Run via node scripts/test-voice-manifest.mjs with Node.js built-ins only.
*/
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';
import { extractCanonicalTexts, isSafeAudioPath, sha256, validateManifest } from './check-voice-manifest.mjs';

const require = createRequire(import.meta.url);
const audioApi = require(path.resolve(path.dirname(fileURLToPath(import.meta.url)), '../assets/js/voice-audio.js'));
const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const manifest = JSON.parse(fs.readFileSync(path.join(root, 'assets/data/voice-manifest.json'), 'utf8'));
const sourceTexts = extractCanonicalTexts();

function test(name, fn) {
  fn();
  console.log(`PASS: ${name}`);
}

async function asyncTest(name, fn) {
  await fn();
  console.log(`PASS: ${name}`);
}

function clone(value) {
  return JSON.parse(JSON.stringify(value));
}

test('manifest schema covers all frozen sections in every supported locale', () => {
  validateManifest(manifest, sourceTexts);
  assert.equal(manifest.entries.length, 55);
  assert.ok(manifest.entries.every((entry) => entry.status === 'ready' || entry.status === 'pending'));
  assert.ok(manifest.entries.filter((entry) => entry.status === 'ready').every((entry) => entry.voice && entry.provider && entry.audioPath && entry.audioSha256));
  assert.ok(manifest.entries.filter((entry) => entry.status === 'pending').every((entry) => entry.voice === null && entry.provider === null && entry.audioPath === null && entry.audioSha256 === null));
  assert.ok(manifest.entries.some((entry) => entry.id === 'home' && entry.sourceRef === 'index.html'));
  for (const file of [
    'assets/data/voice-manifest.json',
    'assets/js/voice-audio.js',
    'scripts/check-voice-manifest.mjs',
    'scripts/test-voice-manifest.mjs',
    'docs/voice-audio.md'
  ]) {
    const source = fs.readFileSync(path.join(root, file), 'utf8');
    for (const marker of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:', '@llm-']) {
      assert.ok(source.includes(marker), `${file} missing Mozok marker ${marker}`);
    }
  }
});

test('frozen text hashes detect source drift and reject malformed schemas', () => {
  const drifted = clone(sourceTexts);
  drifted['pt-BR'].inicio += ' texto alterado';
  assert.throws(() => validateManifest(manifest, drifted), /Frozen text drift/);

  const missing = clone(manifest);
  missing.entries.pop();
  assert.throws(() => validateManifest(missing, sourceTexts), /cover every section and locale/);

  const duplicate = clone(manifest);
  duplicate.entries[1] = clone(duplicate.entries[0]);
  assert.throws(() => validateManifest(duplicate, sourceTexts), /Duplicate manifest entry/);
});

test('audio paths are confined to the approved same-origin MP3 directory', () => {
  for (const unsafe of [
    '../voice.mp3',
    '/assets/audio/voice/pt-BR/inicio.mp3',
    'https://other.invalid/audio.mp3',
    'assets/audio/voice/../private.mp3',
    'assets/audio/voice/pt-BR/inicio.wav'
  ]) {
    assert.equal(isSafeAudioPath(unsafe), false, unsafe);
    assert.equal(audioApi.safeAudioPath(unsafe), false, unsafe);
  }
  assert.equal(isSafeAudioPath('assets/audio/voice/pt-BR/inicio.mp3'), true);
});

test('ready entries require an existing MP3 with a matching byte hash', () => {
  const fixtureRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'voice-manifest-'));
  try {
    const bytes = Buffer.from('synthetic approved MP3 fixture');
    const audioPath = 'assets/audio/voice/pt-BR/inicio.mp3';
    const file = path.join(fixtureRoot, audioPath);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file, bytes);

    const ready = clone(manifest);
    for (const item of ready.entries) {
      Object.assign(item, { status: 'pending', audioPath: null, audioSha256: null, voice: null, provider: null });
    }
    const entry = ready.entries.find((item) => item.id === 'inicio' && item.locale === 'pt-BR');
    Object.assign(entry, {
      status: 'ready',
      audioPath,
      audioSha256: sha256(bytes),
      voice: 'Approved fixture voice',
      provider: 'Approved fixture provider'
    });
    validateManifest(ready, sourceTexts, fixtureRoot);

    entry.audioSha256 = '0'.repeat(64);
    assert.throws(() => validateManifest(ready, sourceTexts, fixtureRoot), /audioSha256 does not match/);
    entry.audioSha256 = sha256(bytes);
    fs.unlinkSync(file);
    assert.throws(() => validateManifest(ready, sourceTexts, fixtureRoot), /ready MP3 does not exist/);
  } finally {
    fs.rmSync(fixtureRoot, { recursive: true, force: true });
  }
});

test('pending entries do not need an audio file and require null audio/voice metadata', () => {
  validateManifest(manifest, sourceTexts);
  const invalid = clone(manifest);
  const pendingEntry = Object.assign(invalid.entries[0], {
    status: 'pending',
    audioPath: null,
    audioSha256: null,
    voice: null,
    provider: null
  });
  validateManifest(invalid, sourceTexts);
  pendingEntry.audioPath = 'assets/audio/voice/pt-BR/inicio.mp3';
  assert.throws(() => validateManifest(invalid, sourceTexts), /pending audioPath must be null/);
});

test('frontend contains no TTS key/provider and only initializes audio with preload none', () => {
  const source = ['index.html', 'assets/js/a11y-panel.js', 'assets/js/page-speech.js', 'assets/js/voice-audio.js']
    .map((file) => fs.readFileSync(path.join(root, file), 'utf8')).join('\n');
  assert.doesNotMatch(source, /\b(?:OPENAI_API_KEY|ELEVENLABS_API_KEY|TTS_API_KEY|api[_-]?key)\b/i);
  assert.doesNotMatch(source, /(?:api\.openai\.com|api\.elevenlabs\.io|text-to-speech|texttospeech)/i);
  assert.match(source, /audio\.preload\s*=\s*['"]none['"]/);
  assert.doesNotMatch(fs.readFileSync(path.join(root, 'index.html'), 'utf8'), /<audio\b/i);
});

await asyncTest('manifest and audio remain untouched until play is called; ready audio is on-demand', async () => {
  const text = 'Frozen section text';
  const hashA = 'a'.repeat(64);
  const hashB = 'b'.repeat(64);
  const entry = {
    id: 'inicio',
    locale: 'pt-BR',
    status: 'ready',
    textSha256: sha256(text),
    audioPath: 'assets/audio/voice/pt-BR/inicio.mp3',
    audioSha256: hashA
  };
  let fetchCalls = 0;
  let audioCreates = 0;
  const statuses = [];
  let mockAudio;
  const windowRef = {
    location: { href: 'https://tenorio.fot.br/', origin: 'https://tenorio.fot.br' },
    crypto: crypto.webcrypto,
    addEventListener() {}
  };
  const documentRef = {
    createElement(tag) {
      assert.equal(tag, 'audio');
      audioCreates += 1;
      mockAudio = {
        preload: '',
        src: '',
        pause() {},
        removeAttribute() {},
        load() {},
        play() { return Promise.resolve(); }
      };
      return mockAudio;
    }
  };
  const controller = audioApi.createController({
    fetch: async () => {
      fetchCalls += 1;
      return { ok: true, json: async () => ({ entries: [entry] }) };
    },
    document: documentRef,
    window: windowRef,
    crypto: crypto.webcrypto,
    getLanguage: () => 'pt-BR',
    onStatus: (status) => statuses.push(status)
  });
  assert.equal(fetchCalls, 0);
  assert.equal(audioCreates, 0);
  controller.play('inicio', text);
  assert.equal(fetchCalls, 1);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(audioCreates, 1);
  assert.equal(mockAudio.preload, 'none');
  assert.equal(mockAudio.src, `https://tenorio.fot.br/assets/audio/voice/pt-BR/inicio.mp3?v=${hashA}`);
  assert.ok(statuses.includes('speaking'));
  assert.equal(controller.pause(), true);
  assert.ok(statuses.includes('paused'));
  assert.equal(controller.resume(), true);
  assert.equal(controller.isActive(), true);
  controller.stop(false);
  assert.equal(controller.isActive(), false);

  let mockAudioB;
  const controllerB = audioApi.createController({
    fetch: async () => ({ ok: true, json: async () => ({ entries: [{ ...entry, audioSha256: hashB }] }) }),
    document: {
      createElement(tag) {
        assert.equal(tag, 'audio');
        mockAudioB = { preload: '', src: '', pause() {}, removeAttribute() {}, load() {}, play() { return Promise.resolve(); } };
        return mockAudioB;
      }
    },
    window: windowRef,
    crypto: crypto.webcrypto,
    getLanguage: () => 'pt-BR'
  });
  controllerB.play('inicio', text);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(mockAudioB.src, `https://tenorio.fot.br/assets/audio/voice/pt-BR/inicio.mp3?v=${hashB}`);
  assert.notEqual(mockAudioB.src, mockAudio.src);
});

await asyncTest('pending, network failure, text mismatch, and unsafe path use the browser-reader fallback', async () => {
  const cases = [
    async () => ({ ok: true, json: async () => ({ entries: [{ id: 'inicio', locale: 'pt-BR', status: 'pending' }] }) }),
    async () => { throw new Error('offline'); },
    async () => ({ ok: true, json: async () => ({ entries: [{
      id: 'inicio', locale: 'pt-BR', status: 'ready', textSha256: '0'.repeat(64),
      audioPath: 'assets/audio/voice/pt-BR/inicio.mp3'
    }] }) }),
    async () => ({ ok: true, json: async () => ({ entries: [{
      id: 'inicio', locale: 'pt-BR', status: 'ready', textSha256: sha256('Frozen section text'),
      audioPath: 'https://other.invalid/voice.mp3'
    }] }) })
  ];
  for (const [caseIndex, fetchResult] of cases.entries()) {
    let fallbackText = null;
    let audioCreates = 0;
    const controller = audioApi.createController({
      fetch: fetchResult,
      document: { createElement() { audioCreates += 1; return {}; } },
      window: { location: { href: 'https://tenorio.fot.br/', origin: 'https://tenorio.fot.br' }, crypto: crypto.webcrypto, addEventListener() {} },
      crypto: crypto.webcrypto,
      getLanguage: () => 'pt-BR',
      onFallback: (text) => { fallbackText = text; }
    });
    controller.play('inicio', 'Frozen section text');
    await new Promise((resolve) => setTimeout(resolve, 20));
    assert.equal(fallbackText, 'Frozen section text', `fallback case ${caseIndex}`);
    assert.equal(audioCreates, 0, `audio creation case ${caseIndex}`);
  }
});

await asyncTest('a rejected audio playback falls back to browser speech', async () => {
  const text = 'Frozen section text';
  let fallbackText = null;
  const controller = audioApi.createController({
    fetch: async () => ({ ok: true, json: async () => ({ entries: [{
      id: 'inicio',
      locale: 'pt-BR',
      status: 'ready',
      textSha256: sha256(text),
      audioPath: 'assets/audio/voice/pt-BR/inicio.mp3'
    }] }) }),
    document: {
      createElement() {
        return {
          preload: '',
          pause() {},
          removeAttribute() {},
          load() {},
          play() { return Promise.reject(new Error('audio unavailable')); }
        };
      }
    },
    window: { location: { href: 'https://tenorio.fot.br/', origin: 'https://tenorio.fot.br' }, crypto: crypto.webcrypto, addEventListener() {} },
    crypto: crypto.webcrypto,
    getLanguage: () => 'pt-BR',
    onFallback: (value) => { fallbackText = value; }
  });
  controller.play('inicio', text);
  await new Promise((resolve) => setTimeout(resolve, 20));
  assert.equal(fallbackText, text);
});

console.log('OK: frozen manifest schema, hashes, pending/ready assets, frontend safety, and click-only audio playback verified.');
