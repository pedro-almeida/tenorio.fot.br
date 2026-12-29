/*
[PT-BR]: Testes offline e contratos sintéticos da caixa de entrada WhatsApp somente leitura e rascunhos locais no painel admin (envio bloqueado por padrão).
[EN-GB]: Offline unit and synthetic contract tests for the admin read-only WhatsApp inbox and local draft UI (outbound send locked OFF by default).
[AI-CTX]:
@llm-context: Offline Node test suite at scripts/test-whatsapp-admin-inbox.mjs exercising infra/tailnet/admin/dashboard.js and index.html contracts.
@llm-invariant: Synthetic data only; zero network calls; outbound send remains fail-closed by default; zero calls to WhatsApp write endpoints in dashboard.js.
@llm-security: Verifies disabled send controls, fail-closed gate checks, and absence of outbox/enqueue/decide/opt-in routes in admin UI code.
*/

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { createRequire } from 'node:module';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const require = createRequire(import.meta.url);

const dashboardPath = path.join(repoRoot, 'infra/tailnet/admin/dashboard.js');
const indexHtmlPath = path.join(repoRoot, 'infra/tailnet/admin/index.html');

const {
  SHADOW_MODE_GATES,
  normalizeWhatsappShadowInbox,
  normalizeWhatsappConversationDetail,
  createWhatsappLocalDraftStore,
  attemptWhatsappOutboundSend
} = require(dashboardPath);

test('normalizeWhatsappShadowInbox handles backend WhatsAppConversation shape and legacy shadow shape', () => {
  const snapshot = normalizeWhatsappShadowInbox({
    conversations: [
      {
        conversation_id: 'syn-conv-backend-1',
        wa_id_masked: '••••0199',
        opt_in_status: 'opted_in',
        pending_draft_count: 2
      },
      {
        id: 'syn-conv-legacy-2',
        wa_id: '5500000000242',
        status: 'shadow-review',
        drafts: [{ draft_id: 'syn-draft-1' }]
      }
    ]
  });

  assert.equal(snapshot.source, 'whatsapp-shadow-read-only');
  assert.equal(snapshot.readOnly, true);
  assert.equal(snapshot.outboundSendAllowed, false);
  assert.equal(snapshot.humanApprovalRequired, true);
  assert.equal(snapshot.count, 2);

  assert.equal(snapshot.conversations[0].id, 'syn-conv-backend-1');
  assert.equal(snapshot.conversations[0].displayLabel, 'Conversa ••••0199');
  assert.equal(snapshot.conversations[0].status, 'opted_in');
  assert.equal(snapshot.conversations[0].pendingDraftCount, 2);
  assert.equal(snapshot.conversations[0].readOnly, true);
  assert.equal(snapshot.conversations[0].outboundSendAllowed, false);

  assert.equal(snapshot.conversations[1].id, 'syn-conv-legacy-2');
  assert.equal(snapshot.conversations[1].displayLabel, 'Conversa ••••0242');
  assert.equal(snapshot.conversations[1].status, 'shadow-review');
  assert.equal(snapshot.conversations[1].pendingDraftCount, 1);
  assert.equal(snapshot.conversations[1].readOnly, true);
  assert.equal(snapshot.conversations[1].outboundSendAllowed, false);
});

test('normalizeWhatsappConversationDetail reads body_text/provider_timestamp, sorts chronologically, and stays read-only', () => {
  const detail = normalizeWhatsappConversationDetail({
    within_24h_window: true,
    drafts: [{ draft_id: 'syn-draft-a' }],
    messages: [
      {
        direction: 'outbound',
        body_text: 'Segunda mensagem sintetica',
        status: 'read',
        provider_timestamp: '2026-12-29T12:05:00Z'
      },
      {
        direction: 'inbound',
        body_text: 'Primeira mensagem sintetica',
        status: 'received',
        provider_timestamp: '2026-12-29T12:00:00Z'
      },
      {
        direction: 'outbound',
        body: 'Terceira mensagem fallback',
        status: 'sent',
        created_at: '2026-12-29T12:10:00Z'
      }
    ]
  });

  assert.equal(detail.readOnly, true);
  assert.equal(detail.outboundSendAllowed, false);
  assert.equal(detail.humanApprovalRequired, true);
  assert.equal(detail.within24hWindow, true);
  assert.equal(detail.draftsCount, 1);
  assert.equal(detail.messages.length, 3);

  assert.equal(detail.messages[0].direction, 'inbound');
  assert.equal(detail.messages[0].body, 'Primeira mensagem sintetica');
  assert.equal(detail.messages[0].timestamp, '2026-12-29T12:00:00Z');

  assert.equal(detail.messages[1].direction, 'outbound');
  assert.equal(detail.messages[1].body, 'Segunda mensagem sintetica');
  assert.equal(detail.messages[1].status, 'read');

  assert.equal(detail.messages[2].body, 'Terceira mensagem fallback');
  assert.equal(detail.messages[2].timestamp, '2026-12-29T12:10:00Z');
});

test('createWhatsappLocalDraftStore stores, updates, and clears local drafts per conversation without network calls', () => {
  const store = createWhatsappLocalDraftStore();
  assert.equal(store.readOnly, true);
  assert.equal(store.outboundSendAllowed, false);
  assert.equal(store.count(), 0);
  assert.equal(store.get('syn-conv-1'), '');

  store.set('syn-conv-1', 'Rascunho sintetico 1');
  store.set('syn-conv-2', 'Rascunho sintetico 2');
  assert.equal(store.count(), 2);
  assert.equal(store.get('syn-conv-1'), 'Rascunho sintetico 1');
  assert.equal(store.get('syn-conv-2'), 'Rascunho sintetico 2');

  store.set('syn-conv-1', 'Rascunho sintetico 1 atualizado');
  assert.equal(store.get('syn-conv-1'), 'Rascunho sintetico 1 atualizado');

  store.clear('syn-conv-1');
  assert.equal(store.get('syn-conv-1'), '');
  assert.equal(store.count(), 1);

  store.set('syn-conv-2', '');
  assert.equal(store.count(), 0);
});

test('attemptWhatsappOutboundSend remains blocked by default and fail-closed on partial overrides', () => {
  assert.equal(SHADOW_MODE_GATES.whatsappSendEnabled, false);

  const defaultResult = attemptWhatsappOutboundSend({
    conversationId: 'syn-conv-1',
    text: 'Tentativa bloqueada'
  });
  assert.equal(defaultResult.allowed, false);
  assert.equal(defaultResult.blocked, true);
  assert.equal(defaultResult.conversationId, 'syn-conv-1');
  assert.match(defaultResult.reason, /bloqueado/i);

  const partialOverride1 = attemptWhatsappOutboundSend({
    conversationId: 'syn-conv-1',
    text: 'Tentativa parcial 1',
    gates: { whatsappSendEnabled: true }
  });
  assert.equal(partialOverride1.allowed, false);
  assert.equal(partialOverride1.blocked, true);

  const partialOverride2 = attemptWhatsappOutboundSend({
    conversationId: 'syn-conv-1',
    text: 'Tentativa parcial 2',
    gates: { whatsappSendEnabled: true, readOnly: false }
  });
  assert.equal(partialOverride2.allowed, false);
  assert.equal(partialOverride2.blocked, true);
});

test('static contract check: send controls are disabled in index.html and dashboard.js calls zero WhatsApp write endpoints', () => {
  const html = fs.readFileSync(indexHtmlPath, 'utf8');
  const js = fs.readFileSync(dashboardPath, 'utf8');

  assert.match(html, /<input[^>]*id="whatsapp-send-toggle"[^>]*disabled/i);
  assert.match(html, /<button[^>]*id="btn-send-whatsapp-disabled"[^>]*disabled/i);

  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/outbox\/process/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/drafts\/[^'"]*\/enqueue/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/drafts\/[^'"]*\/decide/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/conversations\/[^'"]*\/opt-in/);
});
