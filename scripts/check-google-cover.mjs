#!/usr/bin/env node
/*
[PT-BR]: Script de validação reproduzível da capa candidata do Perfil do Google (issue #138): formato, proporção 16:9, resolução, tamanho, ausência de metadados EXIF/GPS/XMP/ICC, proveniência no registro de consentimento e exclusão estrita de A02.
[EN-GB]: Reproducible validator for the Google Business Profile candidate cover (issue #138): format, 16:9 ratio, resolution, byte size, absence of EXIF/GPS/XMP/ICC metadata, consent-registry provenance, and strict A02 exclusion.
[AI-CTX]:
@llm-context: Standalone Node.js verifier at scripts/check-google-cover.mjs for issue #138.
@llm-invariant: Fails non-zero if cover deviates from 16:9, falls outside 10 KB..5 MB, is below 1024x576, retains EXIF/GPS/XMP/ICC/COM metadata, lacks consent-registry authorization, or includes/references A02 as a candidate.
@llm-consent: Enforces A01/A03-A12 whitelist, allowMinors: false, blockedClients check, and pending Pedro approval status.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);

const repoRoot = path.resolve(__dirname, '..');
const coverDir = path.join(repoRoot, 'docs/assets/google-cover');
const coverRelPath = 'docs/assets/google-cover/capa-google-a11-16x9.jpg';
const coverAbsPath = path.join(repoRoot, coverRelPath);
const previewAbsPath = path.join(coverDir, 'preview-safe-area-a11.png');
const docAbsPath = path.join(repoRoot, 'docs/depoimentos-e-capa-google.md');
const registryPath = path.join(repoRoot, 'assets/data/consent-registry.json');
const consent = require(path.join(repoRoot, 'assets/js/consent-registry.js'));

const TARGET_CODE = 'A11';
const ALLOWED_CODES = new Set(['A01', 'A03', 'A04', 'A05', 'A06', 'A07', 'A08', 'A09', 'A10', 'A11', 'A12']);
const MIN_BYTES = 10 * 1024;
const MAX_BYTES = 5 * 1024 * 1024;
const MIN_WIDTH = 1024;
const MIN_HEIGHT = 576;
const RECOMMENDED_WIDTH = 2120;
const RECOMMENDED_HEIGHT = 1192;

function parseJpegInfo(buf) {
  assert.ok(buf.length >= 4, 'JPEG buffer too short');
  assert.strictEqual(buf[0], 0xff, 'Invalid JPEG SOI byte 0');
  assert.strictEqual(buf[1], 0xd8, 'Invalid JPEG SOI byte 1');

  let offset = 2;
  let width = 0;
  let height = 0;
  const markersFound = [];

  while (offset < buf.length) {
    if (buf[offset] !== 0xff) {
      break;
    }
    while (offset < buf.length && buf[offset] === 0xff) {
      offset += 1;
    }
    if (offset >= buf.length) break;
    const marker = buf[offset];
    offset += 1;

    // Standalone markers without length
    if (marker === 0xd8 || marker === 0xd9 || (marker >= 0xd0 && marker <= 0xd7) || marker === 0x01) {
      if (marker === 0xd9) break;
      continue;
    }

    assert.ok(offset + 2 <= buf.length, `Truncated JPEG segment length for marker 0x${marker.toString(16)}`);
    const segLen = buf.readUInt16BE(offset);
    assert.ok(segLen >= 2 && offset + segLen <= buf.length, `Invalid JPEG segment length ${segLen}`);

    // Disallow metadata segments: APP1 (EXIF/XMP), APP2 (ICC), APP13 (IPTC/Photoshop), COM (comment)
    if (marker === 0xe1 || marker === 0xe2 || marker === 0xed || marker === 0xfe) {
      markersFound.push(`0xFF${marker.toString(16).toUpperCase()}`);
    }

    // SOF0..SOF3, SOF5..SOF7, SOF9..SOF11, SOF13..SOF15 contain dimensions
    if (
      (marker >= 0xc0 && marker <= 0xc3) ||
      (marker >= 0xc5 && marker <= 0xc7) ||
      (marker >= 0xc9 && marker <= 0xcb) ||
      (marker >= 0xcd && marker <= 0xcf)
    ) {
      height = buf.readUInt16BE(offset + 3);
      width = buf.readUInt16BE(offset + 5);
    }

    if (marker === 0xda) {
      // Start of Scan: image data follows
      break;
    }

    offset += segLen;
  }

  return { width, height, markersFound };
}

// 1. Validate candidate cover existence, format, size, dimensions, and aspect ratio
assert.ok(fs.existsSync(coverAbsPath), `Missing candidate cover: ${coverRelPath}`);
const coverBuf = fs.readFileSync(coverAbsPath);
assert.ok(
  coverBuf.length >= MIN_BYTES && coverBuf.length <= MAX_BYTES,
  `Cover size ${coverBuf.length} bytes outside allowed range [${MIN_BYTES}, ${MAX_BYTES}]`
);

const jpegInfo = parseJpegInfo(coverBuf);
assert.ok(jpegInfo.width >= MIN_WIDTH && jpegInfo.height >= MIN_HEIGHT, `Cover below minimum 1024x576: ${jpegInfo.width}x${jpegInfo.height}`);
assert.strictEqual(jpegInfo.width, RECOMMENDED_WIDTH, `Expected recommended width ${RECOMMENDED_WIDTH}, got ${jpegInfo.width}`);
assert.strictEqual(jpegInfo.height, RECOMMENDED_HEIGHT, `Expected recommended height ${RECOMMENDED_HEIGHT}, got ${jpegInfo.height}`);

const ratio = jpegInfo.width / jpegInfo.height;
const targetRatio = 16 / 9;
assert.ok(
  Math.abs(ratio - targetRatio) <= 0.005,
  `Cover aspect ratio ${ratio.toFixed(5)} deviates from 16:9 (${targetRatio.toFixed(5)})`
);

// 2. Verify zero EXIF/GPS/XMP/IPTC/ICC/COM metadata
assert.deepStrictEqual(
  jpegInfo.markersFound,
  [],
  `Forbidden JPEG metadata segments found: ${jpegInfo.markersFound.join(', ')}`
);
for (const sig of ['Exif\u0000\u0000', 'http://ns.adobe.com/xap/', 'Photoshop 3.0', 'ICC_PROFILE']) {
  assert.ok(!coverBuf.includes(Buffer.from(sig)), `Metadata signature "${sig}" found in ${coverRelPath}`);
}

// 3. Validate safe-area preview image exists as visual proof
assert.ok(fs.existsSync(previewAbsPath), 'Missing safe-area preview image preview-safe-area-a11.png');

// 4. Strict A02 exclusion in cover directory and consent registry
const coverFiles = fs.readdirSync(coverDir).filter((name) => !name.startsWith('.'));
for (const name of coverFiles) {
  assert.ok(!/a02/i.test(name), `Excluded code A02 must never appear in docs/assets/google-cover/: ${name}`);
}

const registry = JSON.parse(fs.readFileSync(registryPath, 'utf8'));
assert.ok(
  !registry.items.some((item) => item.instagramCode === 'A02' || item.id === 'a02'),
  'Excluded code A02 must never appear in consent-registry.json'
);
assert.strictEqual(registry.policy.allowMinors, false, 'policy.allowMinors must remain false');

// 5. Provenance check: TARGET_CODE must be in whitelist and pass consent gate
assert.ok(ALLOWED_CODES.has(TARGET_CODE), `Code ${TARGET_CODE} is not in allowed A01/A03-A12 whitelist`);
const sourceEntry = registry.items.find((item) => item.instagramCode === TARGET_CODE);
assert.ok(sourceEntry, `Code ${TARGET_CODE} not found in consent-registry.json`);
assert.strictEqual(sourceEntry.containsMinor, false, `${TARGET_CODE} must have containsMinor: false`);
assert.strictEqual(sourceEntry.marketingConsent, true, `${TARGET_CODE} must have marketingConsent: true`);
assert.strictEqual(
  consent.isAuthorizedForPortfolio(sourceEntry),
  true,
  `${TARGET_CODE} failed consent.isAuthorizedForPortfolio gate`
);
const sourceAbsPath = path.join(repoRoot, sourceEntry.src);
assert.ok(fs.existsSync(sourceAbsPath), `Missing source asset on disk: ${sourceEntry.src}`);

// 6. Confirm documentation records provenance and pending-approval status
const docContent = fs.readFileSync(docAbsPath, 'utf8');
for (const required of [
  'Issue #138',
  'A11',
  'assets/img/portfolio/a11.webp',
  'docs/assets/google-cover/capa-google-a11-16x9.jpg',
  '2120 × 1192 px',
  'aguardando aprovação exata do Pedro — NÃO PUBLICAR'
]) {
  assert.ok(docContent.includes(required), `Missing required provenance text in docs/depoimentos-e-capa-google.md: "${required}"`);
}

console.log(
  `OK: Google cover validated (${coverRelPath}, ${jpegInfo.width}x${jpegInfo.height}px, 16:9 ratio=${ratio.toFixed(4)}, ${(coverBuf.length / 1024).toFixed(1)} KB, EXIF/GPS/XMP/ICC-free, source=${TARGET_CODE} -> ${sourceEntry.src}, A02 excluded, pending Pedro approval).`
);
