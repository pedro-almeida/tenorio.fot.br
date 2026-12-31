#!/usr/bin/env node
/*
[PT-BR]: Valida textos congelados e hashes de áudio do manifesto de voz sem dependências.
[EN-GB]: Validates frozen voice text and audio hashes without additional dependencies.
[AI-CTX]:
@llm-context: Standalone validator for assets/data/voice-manifest.json and its deterministic index/i18n sources.
@llm-invariant: Detects text drift, unsafe paths, missing or corrupt ready MP3s, invalid pending entries, and any TTS key/provider leakage.
@llm-workflow: Run with node scripts/check-voice-manifest.mjs; --refresh-text-hashes updates only source refs and text hashes.
*/
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const root = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const manifestPath = path.join(root, 'assets/data/voice-manifest.json');
const locales = ['pt-BR', 'en-GB', 'uk', 'it', 'es'];
const sourceFile = 'index.html';

function sha256(value) {
  return crypto.createHash('sha256').update(value).digest('hex');
}

function normalizeText(value) {
  return String(value || '').normalize('NFC').replace(/\s+/g, ' ').trim();
}

function decodeEntities(value) {
  return value.replace(/&(#x[\da-f]+|#\d+|amp|apos|quot|lt|gt|nbsp);/gi, function (match, entity) {
    if (entity[0] === '#') {
      const codePoint = entity[1].toLowerCase() === 'x'
        ? parseInt(entity.slice(2), 16)
        : parseInt(entity.slice(1), 10);
      return Number.isFinite(codePoint) ? String.fromCodePoint(codePoint) : match;
    }
    return { amp: '&', apos: "'", quot: '"', lt: '<', gt: '>', nbsp: ' ' }[entity.toLowerCase()] || match;
  });
}

function getAttribute(attributes, name) {
  const found = attributes.match(new RegExp('(?:^|\\s)' + name + '="([^"]*)"', 'i'));
  return found ? decodeEntities(found[1]) : '';
}

function splitBlocks(text) {
  let clean = String(text || '').replace(/\s+/g, ' ').trim();
  const parts = [];
  while (clean.length > 280) {
    let boundary = clean.lastIndexOf(' ', 280);
    if (boundary < Math.floor(280 * 0.6)) boundary = 280;
    parts.push(clean.slice(0, boundary).trim());
    clean = clean.slice(boundary).trim();
  }
  if (clean) parts.push(clean);
  return parts;
}

function translateMarkup(markup, dictionary) {
  return markup.replace(/<([a-z][\w:-]*)\b([^>]*\bdata-i18n="([^"]+)"[^>]*)>[\s\S]*?<\/\1\s*>/gi, function (whole, _tag, _attributes, key) {
    return dictionary[key] || whole;
  });
}

function stripHiddenSubtrees(markup) {
  const voidTags = new Set(['area', 'base', 'br', 'col', 'embed', 'hr', 'img', 'input', 'link', 'meta', 'param', 'source', 'track', 'wbr']);
  const tags = /<\/?([a-z][\w:-]*)\b[^>]*>/gi;
  const stack = [];
  let visible = '';
  let cursor = 0;
  let match;
  while ((match = tags.exec(markup))) {
    const token = match[0];
    const tag = match[1].toLowerCase();
    const isClosing = token.startsWith('</');
    if (!isClosing) {
      if (!stack.some((item) => item.hidden)) visible += markup.slice(cursor, match.index);
      const hidden = /\bhidden(?:\s|=|$)/i.test(token) || /\baria-hidden="true"/i.test(token);
      if (!stack.some((item) => item.hidden) && !hidden) visible += token;
      if (!voidTags.has(tag) && !/\/>$/.test(token)) stack.push({ tag, hidden });
    } else {
      const hiddenBeforeClose = stack.some((item) => item.hidden);
      if (!hiddenBeforeClose) visible += markup.slice(cursor, match.index) + token;
      for (let index = stack.length - 1; index >= 0; index -= 1) {
        if (stack[index].tag === tag) {
          stack.length = index;
          break;
        }
      }
    }
    cursor = tags.lastIndex;
  }
  if (!stack.some((item) => item.hidden)) visible += markup.slice(cursor);
  return visible;
}

function extractCanonicalTexts() {
  const html = fs.readFileSync(path.join(root, sourceFile), 'utf8');
  const i18n = JSON.parse(fs.readFileSync(path.join(root, 'assets/data/i18n.json'), 'utf8')).translations;
  const sections = [];
  const sectionPattern = /<section\b([^>]*)>([\s\S]*?)<\/section>/gi;
  let match;
  while ((match = sectionPattern.exec(html))) {
    const id = getAttribute(match[1], 'id');
    if (!id || !/<h[1-6]\b/i.test(match[2])) continue;
    sections.push({ id, markup: stripHiddenSubtrees(match[2]) });
  }
  assert.ok(sections.length > 0, 'No speakable homepage sections found.');

  const result = {};
  const sectionOrder = sections.map((section) => section.id);
  for (const locale of locales) {
    const dictionary = i18n[locale];
    assert.ok(dictionary, `Missing i18n locale ${locale}.`);
    result[locale] = {};
    for (const section of sections) {
      const blocks = [];
      const elementPattern = /<(h[1-6]|p|li)\b([^>]*)>([\s\S]*?)<\/\1\s*>|<img\b([^>]*)>/gi;
      let element;
      while ((element = elementPattern.exec(section.markup))) {
        const tag = element[1] ? element[1].toLowerCase() : 'img';
        const attributes = element[1] ? element[2] : element[4];
        if (/\bhidden(?:\s|=|$)/i.test(attributes) || /aria-hidden="true"/i.test(attributes)) continue;
        let text;
        if (tag === 'img') {
          const altKey = getAttribute(attributes, 'data-i18n-alt');
          text = altKey ? (dictionary[altKey] || '') : getAttribute(attributes, 'alt');
        } else {
          const translated = translateMarkup(element[3], dictionary);
          text = decodeEntities(translated.replace(/<[^>]*>/g, ' '));
          const key = getAttribute(attributes, 'data-i18n');
          if (key) text = dictionary[key] || text;
        }
        blocks.push(...splitBlocks(text));
      }
      result[locale][section.id] = normalizeText(blocks.join(' '));
    }
    result[locale].home = normalizeText(sectionOrder.map((id) => result[locale][id]).join(' '));
  }
  return result;
}

function isSafeAudioPath(audioPath) {
  return typeof audioPath === 'string'
    && /^assets\/audio\/voice\/[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*\.mp3$/.test(audioPath);
}

function validateManifest(manifest, sourceTexts, repoRoot = root) {
  assert.equal(manifest.schemaVersion, 1, 'schemaVersion must be 1.');
  assert.ok(Array.isArray(manifest._mozok) && manifest._mozok.length >= 3, 'Manifest requires its trilingual Mozok header.');
  assert.ok(Array.isArray(manifest.entries), 'entries must be an array.');
  const expectedIds = Object.keys(sourceTexts[locales[0]]).sort();
  const keys = new Set();
  assert.equal(manifest.entries.length, expectedIds.length * locales.length, 'Manifest must cover every section and locale exactly once.');

  for (const entry of manifest.entries) {
    assert.ok(entry && typeof entry === 'object', 'Each manifest entry must be an object.');
    assert.deepEqual(Object.keys(entry).sort(), [
      'audioPath', 'audioSha256', 'id', 'locale', 'provider', 'sourceRef', 'status', 'textSha256', 'voice'
    ].sort(), 'Each entry must match the voice manifest schema exactly.');
    assert.ok(expectedIds.includes(entry.id), `Unknown section id: ${entry.id}.`);
    assert.ok(locales.includes(entry.locale), `Unsupported locale: ${entry.locale}.`);
    const key = entry.id + '\u0000' + entry.locale;
    assert.ok(!keys.has(key), `Duplicate manifest entry: ${entry.id}/${entry.locale}.`);
    keys.add(key);
    const expectedSourceRef = entry.id === 'home' ? sourceFile : sourceFile + '#' + entry.id;
    assert.equal(entry.sourceRef, expectedSourceRef, `${entry.id}/${entry.locale} must reference its canonical source.`);
    assert.equal(entry.textSha256, sha256(normalizeText(sourceTexts[entry.locale][entry.id])), `Frozen text drift: ${entry.id}/${entry.locale}. Refresh only after reviewing the copy.`);
    assert.ok(/^[a-f0-9]{64}$/.test(entry.textSha256), `Invalid text hash: ${entry.id}/${entry.locale}.`);
    assert.ok(entry.status === 'pending' || entry.status === 'ready', `Invalid status: ${entry.id}/${entry.locale}.`);
    if (entry.status === 'pending') {
      assert.equal(entry.audioPath, null, `${entry.id}/${entry.locale}: pending audioPath must be null.`);
      assert.equal(entry.audioSha256, null, `${entry.id}/${entry.locale}: pending audioSha256 must be null.`);
      assert.equal(entry.voice, null, `${entry.id}/${entry.locale}: pending voice must be null.`);
      assert.equal(entry.provider, null, `${entry.id}/${entry.locale}: pending provider must be null.`);
    } else {
      assert.ok(isSafeAudioPath(entry.audioPath), `${entry.id}/${entry.locale}: unsafe audioPath.`);
      assert.ok(/^[a-f0-9]{64}$/.test(entry.audioSha256), `${entry.id}/${entry.locale}: ready audioSha256 must be SHA-256.`);
      assert.ok(typeof entry.voice === 'string' && entry.voice.trim(), `${entry.id}/${entry.locale}: ready voice must be approved and named.`);
      assert.ok(typeof entry.provider === 'string' && entry.provider.trim(), `${entry.id}/${entry.locale}: ready provider must be approved and named.`);
      const fullPath = path.resolve(repoRoot, entry.audioPath);
      assert.ok(fullPath.startsWith(path.resolve(repoRoot) + path.sep), `${entry.id}/${entry.locale}: audio path escapes repository.`);
      assert.ok(fs.existsSync(fullPath) && fs.statSync(fullPath).isFile(), `${entry.id}/${entry.locale}: ready MP3 does not exist.`);
      assert.equal(sha256(fs.readFileSync(fullPath)), entry.audioSha256, `${entry.id}/${entry.locale}: audioSha256 does not match file.`);
    }
  }
  assert.equal(keys.size, expectedIds.length * locales.length, 'Missing section locale entry.');
}

function checkFrontendSafety() {
  const frontFiles = ['index.html', 'assets/js/a11y-panel.js', 'assets/js/page-speech.js', 'assets/js/voice-audio.js'];
  const source = frontFiles.map((file) => fs.readFileSync(path.join(root, file), 'utf8')).join('\n');
  assert.doesNotMatch(source, /\b(?:OPENAI_API_KEY|ELEVENLABS_API_KEY|TTS_API_KEY|api[_-]?key)\b/i, 'A TTS/API key must never be shipped to the browser.');
  assert.doesNotMatch(source, /(?:api\.openai\.com|api\.elevenlabs\.io|text-to-speech|texttospeech)/i, 'A paid or external TTS service must not be called by the frontend.');
  assert.match(source, /preload\s*=\s*['"]none['"]/);
  assert.match(source, /fetcher\(MANIFEST_URL/);
  assert.match(source, /audio\.play\(\)/);
  assert.doesNotMatch(fs.readFileSync(path.join(root, 'index.html'), 'utf8'), /<audio\b/i, 'No audio may be preloaded in HTML.');
}

const sourceTexts = extractCanonicalTexts();
if (process.argv.includes('--refresh-text-hashes')) {
  const existing = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
  const oldEntries = new Map((existing.entries || []).map((entry) => [entry.id + '\u0000' + entry.locale, entry]));
  const entries = [];
  for (const locale of locales) {
    for (const id of Object.keys(sourceTexts[locale]).sort()) {
      const old = oldEntries.get(id + '\u0000' + locale);
      entries.push(Object.assign({}, old || {
        id,
        locale,
        status: 'pending',
        audioPath: null,
        audioSha256: null,
        voice: null,
        provider: null
      }, {
        id,
        locale,
        sourceRef: id === 'home' ? sourceFile : sourceFile + '#' + id,
        textSha256: sha256(normalizeText(sourceTexts[locale][id]))
      }));
    }
  }
  existing.entries = entries;
  fs.writeFileSync(manifestPath, JSON.stringify(existing, null, 2) + '\n');
}

const manifest = JSON.parse(fs.readFileSync(manifestPath, 'utf8'));
validateManifest(manifest, sourceTexts);
checkFrontendSafety();
const readyCount = manifest.entries.filter((entry) => entry.status === 'ready').length;
const pendingCount = manifest.entries.length - readyCount;
console.log(`OK: ${manifest.entries.length} frozen section/locale texts verified (${readyCount} ready, ${pendingCount} pending).`);

export {
  extractCanonicalTexts,
  isSafeAudioPath,
  sha256,
  stripHiddenSubtrees,
  validateManifest
};
