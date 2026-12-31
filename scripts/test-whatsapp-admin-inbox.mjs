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
  maskWhatsappIdentifier,
  getWhatsappContactInitials,
  formatWhatsappConversationTime,
  filterWhatsappConversations,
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
    drafts: [
      {
        draft_id: 'syn-draft-a',
        trigger_message_id: 'syn-msg-1',
        intent: 'audio_deflection',
        draft_text: 'Olá! Sou um assistente automatizado da Tenório Fotografias (não sou o Pedro). Não consigo ouvir áudios por aqui. Pode enviar sua mensagem por texto, por favor?',
        status: 'pending_approval'
      }
    ],
    messages: [
      {
        message_id: 'syn-msg-2',
        direction: 'outbound',
        body_text: 'Segunda mensagem sintetica',
        status: 'read',
        provider_timestamp: '2026-12-29T12:05:00Z'
      },
      {
        message_id: 'syn-msg-1',
        direction: 'inbound',
        message_type: 'audio',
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
  assert.equal(detail.drafts[0].draftId, 'syn-draft-a');
  assert.equal(detail.drafts[0].triggerMessageId, 'syn-msg-1');
  assert.equal(detail.drafts[0].intent, 'audio_deflection');
  assert.equal(detail.drafts[0].status, 'pending_approval');
  assert.match(detail.drafts[0].draftText, /assistente automatizado/i);
  assert.equal(detail.messages.length, 3);

  assert.equal(detail.messages[0].messageId, 'syn-msg-1');
  assert.equal(detail.messages[0].messageType, 'audio');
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

test('getWhatsappContactInitials derives uppercase initials without exposing digits', () => {
  assert.equal(getWhatsappContactInitials('Contato Ficticio'), 'CF');
  assert.equal(getWhatsappContactInitials('Érica Souza'), 'ÉS');
  assert.equal(getWhatsappContactInitials('Conversa ••••0199'), 'CO');
  assert.equal(getWhatsappContactInitials('Estudio'), 'ES');
  assert.equal(getWhatsappContactInitials('••••0199'), 'WA');
  assert.equal(getWhatsappContactInitials(''), 'WA');
});

test('maskWhatsappIdentifier always masks raw phone numbers and preserves already masked codes', () => {
  assert.equal(maskWhatsappIdentifier('5500000000199'), '••••0199');
  assert.equal(maskWhatsappIdentifier('+55 (00) 90000-0242'), '••••0242');
  assert.equal(maskWhatsappIdentifier('••••0199'), '••••0199');
  assert.equal(maskWhatsappIdentifier('1234'), '••••');
  assert.equal(maskWhatsappIdentifier(''), 'contato-oculto');

  const snapshot = normalizeWhatsappShadowInbox({
    conversations: [
      {
        conversation_id: 'syn-conv-mask',
        wa_id_masked: '5500000000987',
        opt_in_status: 'unknown',
        last_inbound_at: '2026-12-30T15:30:00Z',
        updated_at: '2026-12-30T16:00:00Z'
      }
    ]
  });
  assert.equal(snapshot.conversations[0].maskedCode, '••••0987');
  assert.equal(snapshot.conversations[0].displayLabel, 'Conversa ••••0987');
  assert.equal(snapshot.conversations[0].lastInboundAt, '2026-12-30T15:30:00Z');
  assert.equal(snapshot.conversations[0].updatedAt, '2026-12-30T16:00:00Z');
  assert.equal(snapshot.conversations[0].lastActivitySource, 'last_inbound_at');
  assert.equal(snapshot.conversations[0].avatarInitials, 'CO');
});

test('formatWhatsappConversationTime prefers last_inbound_at and falls back to updated_at with full readable title', () => {
  const opts = { now: '2026-12-30T18:00:00Z', timeZone: 'UTC' };

  const fromInboundSameDay = formatWhatsappConversationTime(
    '2026-12-30T14:25:00Z',
    '2026-12-30T17:50:00Z',
    opts
  );
  assert.equal(fromInboundSameDay.source, 'last_inbound_at');
  assert.equal(fromInboundSameDay.label, '14:25');
  assert.equal(fromInboundSameDay.title, 'Última mensagem recebida em 30/12/2026 14:25');
  assert.equal(fromInboundSameDay.iso, '2026-12-30T14:25:00.000Z');

  const fromUpdatedFallback = formatWhatsappConversationTime(
    null,
    '2026-12-28T09:05:00Z',
    opts
  );
  assert.equal(fromUpdatedFallback.source, 'updated_at');
  assert.equal(fromUpdatedFallback.label, '28/12');
  assert.equal(fromUpdatedFallback.title, 'Atualizada em 28/12/2026 09:05');

  const previousYear = formatWhatsappConversationTime(
    '',
    '2025-11-10T20:15:00Z',
    opts
  );
  assert.equal(previousYear.source, 'updated_at');
  assert.equal(previousYear.label, '10/11/2025');
  assert.equal(previousYear.title, 'Atualizada em 10/11/2025 20:15');

  const missing = formatWhatsappConversationTime('', '', opts);
  assert.equal(missing.label, '—');
  assert.equal(missing.iso, '');
  assert.equal(missing.source, '');
});

test('filterWhatsappConversations filters locally on displayed masked fields without exposing raw phones', () => {
  const conversations = normalizeWhatsappShadowInbox({
    conversations: [
      {
        conversation_id: 'syn-conv-1',
        contact_name: 'Estúdio Modelo',
        wa_id: '5500000000101',
        opt_in_status: 'opted_in'
      },
      {
        conversation_id: 'syn-conv-2',
        wa_id_masked: '••••0202',
        opt_in_status: 'unknown'
      }
    ]
  }).conversations;

  assert.equal(filterWhatsappConversations(conversations, '').length, 2);
  assert.equal(filterWhatsappConversations(conversations, 'estudio').length, 1);
  assert.equal(filterWhatsappConversations(conversations, 'estudio')[0].id, 'syn-conv-1');
  assert.equal(filterWhatsappConversations(conversations, '0202').length, 1);
  assert.equal(filterWhatsappConversations(conversations, '0202')[0].id, 'syn-conv-2');
  assert.equal(filterWhatsappConversations(conversations, 'opted_in')[0].id, 'syn-conv-1');

  // Must not match hidden unmasked digits that are not displayed.
  assert.equal(filterWhatsappConversations(conversations, '5500000000101').length, 0);
  // Explicit empty result when nothing matches.
  assert.equal(filterWhatsappConversations(conversations, 'inexistente-xyz').length, 0);
});

test('static contract check: send controls are disabled in index.html and dashboard.js calls zero WhatsApp write endpoints', () => {
  const html = fs.readFileSync(indexHtmlPath, 'utf8');
  const js = fs.readFileSync(dashboardPath, 'utf8');

  assert.match(html, /<label[^>]*for="whatsapp-shadow-search"/i);
  assert.match(html, /id="whatsapp-shadow-search"/i);
  assert.match(html, /id="whatsapp-shadow-no-results"/i);
  assert.match(html, /class="wa-conv-list"[^>]*id="whatsapp-shadow-list"/i);
  assert.match(html, /<input[^>]*id="whatsapp-send-toggle"[^>]*disabled/i);
  assert.match(html, /<button[^>]*id="btn-send-whatsapp-disabled"[^>]*disabled/i);

  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/outbox\/process/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/drafts\/[^'"]*\/enqueue/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/drafts\/[^'"]*\/decide/);
  assert.doesNotMatch(js, /\/api\/v1\/whatsapp\/conversations\/[^'"]*\/opt-in/);
});
