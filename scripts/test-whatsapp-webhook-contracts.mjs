/*
 * [PT-BR]: Testes isolados de contrato de webhook da WhatsApp Cloud API com fixtures sintéticos (verificação GET, HMAC SHA-256, janela 24h e formatos de mensagem/status).
 * [EN-GB]: Isolated synthetic WhatsApp Cloud API webhook contract tests (GET verification, X-Hub-Signature-256 HMAC SHA-256, 24h window rules, and inbound/status shapes).
 * [AI-CTX]:
 * @llm-context: Standalone Node.js contract test suite validating docs/fixtures/whatsapp-webhook-contracts.json and docs/runbooks/whatsapp-cloud-api-webhooks.md without Rust/Cargo builds.
 * @llm-invariant: Zero live network calls, zero real phone numbers, zero real secrets, zero Rust crate edits.
 * @llm-security: Enforces constant-time token and HMAC SHA-256 signature verification over raw UTF-8 payload bytes.
 */

import test from 'node:test';
import assert from 'node:assert/strict';
import crypto from 'node:crypto';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(__dirname, '..');
const FIXTURES_PATH = path.join(REPO_ROOT, 'docs', 'fixtures', 'whatsapp-webhook-contracts.json');
const RUNBOOK_PATH = path.join(REPO_ROOT, 'docs', 'runbooks', 'whatsapp-cloud-api-webhooks.md');

const fixtures = JSON.parse(fs.readFileSync(FIXTURES_PATH, 'utf8'));
const runbookText = fs.readFileSync(RUNBOOK_PATH, 'utf8');

function constantTimeEqualStrings(a, b) {
  const bufA = Buffer.from(String(a), 'utf8');
  const bufB = Buffer.from(String(b), 'utf8');
  if (bufA.length !== bufB.length) return false;
  return crypto.timingSafeEqual(bufA, bufB);
}

function handleVerificationChallenge(query, expectedVerifyToken) {
  const mode = query['hub.mode'];
  const token = query['hub.verify_token'];
  const challenge = query['hub.challenge'];

  if (!mode || !token || !challenge) {
    return { status: 400, body: 'missing_parameters' };
  }
  if (mode !== 'subscribe' || !constantTimeEqualStrings(token, expectedVerifyToken)) {
    return { status: 403, body: 'forbidden' };
  }
  return { status: 200, body: String(challenge) };
}

function signPayload(rawBody, appSecret) {
  const digest = crypto.createHmac('sha256', appSecret).update(rawBody, 'utf8').digest('hex');
  return `sha256=${digest}`;
}

function verifySignatureHeader(rawBody, signatureHeader, appSecret) {
  if (typeof signatureHeader !== 'string' || !/^sha256=[0-9a-f]{64}$/.test(signatureHeader)) {
    return false;
  }
  const expected = signPayload(rawBody, appSecret);
  return constantTimeEqualStrings(expected, signatureHeader);
}

function evaluate24hWindow(lastInboundUnixSec, nowUnixSec) {
  const elapsedSec = nowUnixSec - lastInboundUnixSec;
  if (elapsedSec < 0) {
    return { freeFormAllowed: false, reason: 'invalid_clock_skew' };
  }
  if (elapsedSec <= 86400) {
    return { freeFormAllowed: true, requiresTemplate: false };
  }
  return { freeFormAllowed: false, requiresTemplate: true };
}

test('GET verification challenge accepts valid subscribe + verify_token', () => {
  const res = handleVerificationChallenge(
    fixtures.verification_challenge.valid,
    fixtures.synthetic_config.verify_token,
  );
  assert.equal(res.status, 200);
  assert.equal(res.body, fixtures.verification_challenge.valid['hub.challenge']);
});

test('GET verification challenge rejects invalid token, invalid mode, or missing params', () => {
  const badToken = handleVerificationChallenge(
    fixtures.verification_challenge.invalid_token,
    fixtures.synthetic_config.verify_token,
  );
  assert.equal(badToken.status, 403);

  const badMode = handleVerificationChallenge(
    fixtures.verification_challenge.invalid_mode,
    fixtures.synthetic_config.verify_token,
  );
  assert.equal(badMode.status, 403);

  const missing = handleVerificationChallenge(
    { 'hub.mode': 'subscribe' },
    fixtures.synthetic_config.verify_token,
  );
  assert.equal(missing.status, 400);
});

test('X-Hub-Signature-256 HMAC SHA-256 validates authentic raw body and rejects tampering', () => {
  const rawBody = JSON.stringify(fixtures.inbound_message);
  const secret = fixtures.synthetic_config.app_secret;
  const validSig = signPayload(rawBody, secret);

  assert.equal(verifySignatureHeader(rawBody, validSig, secret), true);
  assert.equal(verifySignatureHeader(`${rawBody} `, validSig, secret), false);
  assert.equal(verifySignatureHeader(rawBody, validSig, 'wrong_secret'), false);
  assert.equal(verifySignatureHeader(rawBody, 'sha1=deadbeef', secret), false);
  assert.equal(verifySignatureHeader(rawBody, '', secret), false);
  assert.equal(verifySignatureHeader(rawBody, undefined, secret), false);
});

test('Inbound message fixture matches WhatsApp Cloud API text message contract shape', () => {
  const payload = fixtures.inbound_message;
  assert.equal(payload.object, 'whatsapp_business_account');
  assert.equal(Array.isArray(payload.entry), true);
  assert.equal(payload.entry.length, 1);

  const change = payload.entry[0].changes[0];
  assert.equal(change.field, 'messages');
  assert.equal(change.value.messaging_product, 'whatsapp');

  const msg = change.value.messages[0];
  assert.match(msg.id, /^wamid\.SYNTHETIC_/);
  assert.match(msg.from, /^550090000000\d$/);
  assert.match(msg.timestamp, /^\d+$/);
  assert.equal(msg.type, 'text');
  assert.equal(typeof msg.text.body, 'string');
  assert.ok(msg.text.body.length > 0);
});

test('Status receipt fixture matches WhatsApp Cloud API delivery status contract shape', () => {
  const payload = fixtures.status_receipt;
  assert.equal(payload.object, 'whatsapp_business_account');

  const change = payload.entry[0].changes[0];
  assert.equal(change.field, 'messages');

  const status = change.value.statuses[0];
  assert.match(status.id, /^wamid\.SYNTHETIC_/);
  assert.ok(['sent', 'delivered', 'read', 'failed'].includes(status.status));
  assert.match(status.timestamp, /^\d+$/);
  assert.match(status.recipient_id, /^550090000000\d$/);
});

test('24-hour customer service window enforces free-form vs template boundary', () => {
  const inboundTs = Number(fixtures.inbound_message.entry[0].changes[0].value.messages[0].timestamp);
  assert.deepEqual(evaluate24hWindow(inboundTs, inboundTs + 3600), {
    freeFormAllowed: true,
    requiresTemplate: false,
  });
  assert.deepEqual(evaluate24hWindow(inboundTs, inboundTs + 86400), {
    freeFormAllowed: true,
    requiresTemplate: false,
  });
  assert.deepEqual(evaluate24hWindow(inboundTs, inboundTs + 86401), {
    freeFormAllowed: false,
    requiresTemplate: true,
  });
});

test('Runbook documents required sections and Mozok header', () => {
  assert.match(runbookText, /\[PT-BR\]:/);
  assert.match(runbookText, /\[EN-GB\]:/);
  assert.match(runbookText, /\[AI-CTX\]:/);
  assert.match(runbookText, /hub\.mode/);
  assert.match(runbookText, /hub\.verify_token/);
  assert.match(runbookText, /hub\.challenge/);
  assert.match(runbookText, /X-Hub-Signature-256/);
  assert.match(runbookText, /24-Hour Customer Service Window/i);
});
