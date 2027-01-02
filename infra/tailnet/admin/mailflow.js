/*
[PT-BR]: Lógica client-side da caixa Mailflow/Resend (pedro@tenorio.fot.br) no painel admin, compatível com CSP estrita e sem innerHTML.
[EN-GB]: Client-side logic for the Mailflow/Resend inbox (pedro@tenorio.fot.br) inside the admin panel, strict-CSP compatible with zero innerHTML.
[AI-CTX]:
@llm-context: Admin-only module at infra/tailnet/admin/mailflow.js with dual browser/CommonJS export for offline Node.js tests.
@llm-invariant: Zero innerHTML, zero window.location.href, zero secrets, send disabled when send_enabled=false, explicit human approval checkbox required.
@llm-security: Renders all email subjects, senders, bodies, and audit details strictly via textContent.
*/

(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    root.TenorioMailflow = api;
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', () => api.initMailflowPanel(document));
    } else {
      api.initMailflowPanel(document);
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  const AUDIT_STATE_LABELS = {
    received: 'Recebido',
    processed: 'Processado',
    duplicate: 'Duplicado',
    rejected: 'Rejeitado',
    approved: 'Aprovado',
    sent: 'Enviado',
    failed: 'Falhou',
    draft_created: 'Rascunho criado',
    updated: 'Atualizado'
  };

  const MESSAGE_STATUS_LABELS = {
    received: 'Recebido',
    processed: 'Processado',
    draft: 'Rascunho',
    approved: 'Aprovado',
    sent: 'Enviado',
    failed: 'Falhou'
  };

  const FOLDER_OPTIONS = [
    { key: 'inbox', label: 'Entrada' },
    { key: 'unread', label: 'Não lidos' },
    { key: 'starred', label: 'Favoritos' },
    { key: 'sent', label: 'Enviados' },
    { key: 'archive', label: 'Arquivo' },
    { key: 'spam', label: 'Spam' },
    { key: 'trash', label: 'Lixeira' },
    { key: 'audit', label: 'Auditoria' }
  ];

  function buildListQueryUrl(viewKey, searchText) {
    const params = new URLSearchParams();
    if (viewKey === 'unread') {
      params.set('unread', 'true');
    } else if (viewKey === 'starred') {
      params.set('starred', 'true');
    } else if (viewKey && viewKey !== 'audit') {
      params.set('folder', viewKey);
    }
    const q = String(searchText || '').trim();
    if (q) {
      params.set('q', q);
    }
    params.set('limit', '50');
    return '/api/v1/mailflow/messages?' + params.toString();
  }

  function formatSizeBytes(bytes) {
    const n = Number(bytes) || 0;
    if (n < 1024) return `${n} B`;
    if (n < 1024 * 1024) return `${(n / 1024).toFixed(1)} KB`;
    return `${(n / (1024 * 1024)).toFixed(2)} MB`;
  }

  function formatTimestamp(iso) {
    if (!iso) return '—';
    return String(iso).replace('T', ' ').replace(/\.\d+Z$/, ' UTC').replace(/Z$/, ' UTC');
  }

  function el(doc, tag, className, text) {
    const node = doc.createElement(tag);
    if (className) node.className = className;
    if (text !== undefined && text !== null) node.textContent = String(text);
    return node;
  }

  function clearNode(node) {
    while (node && node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  async function apiFetch(url, options) {
    const opts = Object.assign(
      {
        credentials: 'same-origin',
        headers: {
          'X-Requested-With': 'XMLHttpRequest'
        }
      },
      options || {}
    );
    if (opts.body && !opts.headers['Content-Type']) {
      opts.headers = Object.assign({}, opts.headers, {
        'Content-Type': 'application/json'
      });
    }
    const response = await fetch(url, opts);
    let data = null;
    try {
      data = await response.json();
    } catch (_) {
      data = null;
    }
    if (!response.ok) {
      const msg = (data && data.error) || `HTTP ${response.status}`;
      const err = new Error(msg);
      err.status = response.status;
      throw err;
    }
    return data;
  }

  function initMailflowPanel(doc) {
    const section = doc.getElementById('secao-mailflow');
    if (!section) return null;

    const state = {
      activeView: 'inbox',
      search: '',
      sendEnabled: false,
      mockMode: true,
      selectedMessageId: null,
      activeDraftId: null
    };

    const btnRefresh = doc.getElementById('btn-refresh-mailflow');
    const searchForm = doc.getElementById('mailflow-search-form');
    const searchInput = doc.getElementById('mailflow-search-input');
    const statusFlagBadge = doc.getElementById('mailflow-flag-badge');
    const statusModeBadge = doc.getElementById('mailflow-mode-badge');
    const statusWebhookBadge = doc.getElementById('mailflow-webhook-badge');
    const feedbackError = doc.getElementById('mailflow-error');
    const feedbackErrorText = doc.getElementById('mailflow-error-text');
    const feedbackEmpty = doc.getElementById('mailflow-empty');
    const listNode = doc.getElementById('mailflow-list');
    const auditPanel = doc.getElementById('mailflow-audit-panel');
    const auditList = doc.getElementById('mailflow-audit-list');
    const detailPanel = doc.getElementById('mailflow-detail-panel');
    const folderButtons = Array.from(doc.querySelectorAll('[data-mailflow-view]'));
    const replyForm = doc.getElementById('mailflow-reply-form');
    const replyBodyInput = doc.getElementById('mailflow-reply-body');
    const replyAttachmentInput = doc.getElementById('mailflow-reply-attachment');
    const approvalCheck = doc.getElementById('mailflow-approve-check');
    const btnApprove = doc.getElementById('btn-mailflow-approve');
    const btnSend = doc.getElementById('btn-mailflow-send');
    const composerStatus = doc.getElementById('mailflow-composer-status');

    function showError(msg) {
      if (feedbackErrorText) feedbackErrorText.textContent = msg;
      if (feedbackError) feedbackError.hidden = false;
    }

    function clearError() {
      if (feedbackError) feedbackError.hidden = true;
    }

    function setComposerStatus(msg) {
      if (!composerStatus) return;
      composerStatus.textContent = msg;
      composerStatus.hidden = !msg;
    }

    function updateStatusBadges(status) {
      state.sendEnabled = Boolean(status && status.send_enabled);
      state.mockMode = status ? Boolean(status.mock_mode) : true;
      if (statusFlagBadge) {
        statusFlagBadge.textContent = state.sendEnabled
          ? 'Envio: HABILITADO (aprovação exigida)'
          : 'Envio: DESLIGADO (fail-closed)';
        statusFlagBadge.classList.toggle('mf-badge-off', !state.sendEnabled);
      }
      if (statusModeBadge) {
        statusModeBadge.textContent = state.mockMode ? 'Modo: MOCK (sem envio real)' : 'Modo: LIVE';
      }
      if (statusWebhookBadge) {
        statusWebhookBadge.textContent = status && status.webhook_configured
          ? 'Webhook Svix: configurado'
          : 'Webhook Svix: pendente (1Password)';
      }
      if (btnSend) {
        btnSend.disabled = !state.sendEnabled || !state.activeDraftId;
        btnSend.textContent = state.sendEnabled
          ? 'Enviar mensagem aprovada'
          : 'Enviar (bloqueado — flag desligada)';
      }
    }

    function updateCounts(counts) {
      if (!counts) return;
      const map = {
        inbox: counts.inbox,
        unread: counts.unread,
        starred: counts.starred,
        sent: counts.sent,
        archive: counts.archive,
        spam: counts.spam,
        trash: counts.trash
      };
      for (const btn of folderButtons) {
        const key = btn.getAttribute('data-mailflow-view');
        const badge = btn.querySelector('.mf-count');
        if (badge && Object.prototype.hasOwnProperty.call(map, key)) {
          badge.textContent = String(map[key] || 0);
        }
      }
    }

    async function loadStatus() {
      const status = await apiFetch('/api/v1/mailflow/status');
      updateStatusBadges(status);
      updateCounts(status.counts);
    }

    async function loadAudit() {
      clearError();
      clearNode(auditList);
      if (detailPanel) detailPanel.hidden = true;
      if (listNode) listNode.hidden = true;
      if (feedbackEmpty) feedbackEmpty.hidden = true;
      if (auditPanel) auditPanel.hidden = false;

      try {
        const data = await apiFetch('/api/v1/mailflow/audit?limit=50');
        const entries = (data && data.entries) || [];
        if (entries.length === 0) {
          auditList.appendChild(el(doc, 'li', 'mf-audit-item', 'Nenhum evento de auditoria registrado.'));
          return;
        }
        for (const item of entries) {
          const li = el(doc, 'li', 'mf-audit-item');
          li.setAttribute('data-state', item.event_state || 'received');
          const label = AUDIT_STATE_LABELS[item.event_state] || item.event_state;
          const summary = [
            label,
            `ator: ${item.actor || '—'}`,
            item.reason_code ? `motivo: ${item.reason_code}` : null,
            item.svix_id ? `svix: ${item.svix_id}` : null,
            formatTimestamp(item.created_at)
          ].filter(Boolean).join(' · ');
          li.textContent = summary;
          auditList.appendChild(li);
        }
      } catch (err) {
        showError(`Não foi possível carregar a auditoria: ${err.message}`);
      }
    }

    async function loadMessages() {
      clearError();
      if (state.activeView === 'audit') {
        await loadAudit();
        return;
      }
      if (auditPanel) auditPanel.hidden = true;
      clearNode(listNode);

      try {
        const url = buildListQueryUrl(state.activeView, state.search);
        const data = await apiFetch(url);
        updateCounts(data.counts);
        const messages = (data && data.messages) || [];
        if (messages.length === 0) {
          if (listNode) listNode.hidden = true;
          if (feedbackEmpty) {
            feedbackEmpty.hidden = false;
            const p = feedbackEmpty.querySelector('p');
            if (p) p.textContent = 'Nenhuma mensagem encontrada nesta pasta.';
          }
          return;
        }
        if (feedbackEmpty) feedbackEmpty.hidden = true;
        if (listNode) listNode.hidden = false;

        for (const msg of messages) {
          const li = doc.createElement('li');
          const btn = el(doc, 'button', 'mf-list-item');
          btn.type = 'button';
          btn.setAttribute('data-unread', msg.is_read ? 'false' : 'true');
          btn.setAttribute('aria-current', state.selectedMessageId === msg.message_id ? 'true' : 'false');

          const top = el(doc, 'div', 'mf-item-top');
          top.appendChild(el(doc, 'span', '', msg.from_address || '—'));
          top.appendChild(el(doc, 'span', '', msg.is_starred ? '★' : '☆'));
          btn.appendChild(top);

          btn.appendChild(el(doc, 'div', 'mf-item-subject', msg.subject || '(sem assunto)'));

          const meta = el(doc, 'div', 'mf-item-meta');
          meta.appendChild(el(doc, 'span', '', MESSAGE_STATUS_LABELS[msg.status] || msg.status));
          if (msg.attachment_count > 0) {
            meta.appendChild(el(doc, 'span', '', `${msg.attachment_count} anexo(s)`));
          }
          meta.appendChild(el(doc, 'span', '', formatTimestamp(msg.created_at)));
          btn.appendChild(meta);

          btn.addEventListener('click', () => loadMessageDetail(msg.message_id));
          li.appendChild(btn);
          listNode.appendChild(li);
        }
      } catch (err) {
        showError(`Não foi possível carregar mensagens: ${err.message}`);
      }
    }

    async function patchMessage(messageId, payload) {
      try {
        await apiFetch(`/api/v1/mailflow/messages/${encodeURIComponent(messageId)}`, {
          method: 'PATCH',
          body: JSON.stringify(payload)
        });
        await loadMessages();
        await loadMessageDetail(messageId);
      } catch (err) {
        showError(`Falha ao atualizar mensagem: ${err.message}`);
      }
    }

    async function loadMessageDetail(messageId) {
      clearError();
      state.selectedMessageId = messageId;
      try {
        const detail = await apiFetch(`/api/v1/mailflow/messages/${encodeURIComponent(messageId)}`);
        if (!detail || !detail.message || !detailPanel) return;
        const msg = detail.message;

        detailPanel.hidden = false;
        doc.getElementById('mailflow-detail-subject').textContent = msg.subject || '(sem assunto)';
        doc.getElementById('mailflow-detail-from').textContent = `De: ${msg.from_address}`;
        doc.getElementById('mailflow-detail-to').textContent = `Para: ${(msg.to_addresses || []).join(', ')}`;
        doc.getElementById('mailflow-detail-status').textContent =
          `Estado: ${MESSAGE_STATUS_LABELS[msg.status] || msg.status} · Pasta: ${msg.folder} · ${formatTimestamp(msg.created_at)}`;
        doc.getElementById('mailflow-detail-body').textContent = msg.body_text || '(sem conteúdo em texto)';

        const actions = doc.getElementById('mailflow-detail-actions');
        clearNode(actions);
        const actionDefs = [
          { label: msg.is_read ? 'Marcar não lida' : 'Marcar lida', patch: { is_read: !msg.is_read } },
          { label: msg.is_starred ? 'Remover favorito' : 'Favoritar', patch: { is_starred: !msg.is_starred } },
          { label: 'Arquivar', patch: { folder: 'archive' } },
          { label: 'Spam', patch: { folder: 'spam' } },
          { label: 'Lixeira', patch: { folder: 'trash' } },
          { label: 'Mover p/ Entrada', patch: { folder: 'inbox' } }
        ];
        for (const a of actionDefs) {
          const b = el(doc, 'button', 'btn v4-btn-compact', a.label);
          b.type = 'button';
          b.addEventListener('click', () => patchMessage(msg.message_id, a.patch));
          actions.appendChild(b);
        }

        const attList = doc.getElementById('mailflow-detail-attachments');
        clearNode(attList);
        const attachments = detail.attachments || [];
        if (attachments.length === 0) {
          attList.appendChild(el(doc, 'li', 'mf-attachment-item', 'Sem anexos.'));
        } else {
          for (const att of attachments) {
            attList.appendChild(
              el(
                doc,
                'li',
                'mf-attachment-item',
                `${att.filename} (${att.content_type} · ${formatSizeBytes(att.size_bytes)})`
              )
            );
          }
        }

        const msgAudit = doc.getElementById('mailflow-detail-audit');
        clearNode(msgAudit);
        const trail = detail.audit_trail || [];
        if (trail.length === 0) {
          msgAudit.appendChild(el(doc, 'li', 'mf-audit-item', 'Sem eventos para esta mensagem.'));
        } else {
          for (const ev of trail) {
            const li = el(doc, 'li', 'mf-audit-item');
            li.setAttribute('data-state', ev.event_state || 'received');
            const label = AUDIT_STATE_LABELS[ev.event_state] || ev.event_state;
            li.textContent = `${label} · ator: ${ev.actor || '—'}${ev.reason_code ? ` · motivo: ${ev.reason_code}` : ''} · ${formatTimestamp(ev.created_at)}`;
            msgAudit.appendChild(li);
          }
        }

        if (msg.direction === 'outbound' && (msg.status === 'draft' || msg.status === 'approved')) {
          state.activeDraftId = msg.message_id;
          if (btnApprove) btnApprove.disabled = false;
          if (btnSend) btnSend.disabled = !state.sendEnabled || msg.status !== 'approved';
        }
      } catch (err) {
        showError(`Não foi possível abrir a mensagem: ${err.message}`);
      }
    }

    for (const btn of folderButtons) {
      btn.addEventListener('click', () => {
        const key = btn.getAttribute('data-mailflow-view');
        state.activeView = key;
        for (const other of folderButtons) {
          other.setAttribute('aria-pressed', other === btn ? 'true' : 'false');
        }
        loadMessages();
      });
    }

    if (btnRefresh) {
      btnRefresh.addEventListener('click', async () => {
        clearError();
        try {
          await loadStatus();
          await loadMessages();
        } catch (err) {
          showError(`Falha ao consultar caixa Mailflow: ${err.message}`);
        }
      });
    }

    if (searchForm) {
      searchForm.addEventListener('submit', (event) => {
        event.preventDefault();
        state.search = searchInput ? searchInput.value : '';
        if (state.activeView === 'audit') {
          state.activeView = 'inbox';
        }
        loadMessages();
      });
    }

    if (replyForm) {
      replyForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        clearError();
        if (!state.selectedMessageId) {
          showError('Selecione uma mensagem antes de preparar uma resposta.');
          return;
        }
        const bodyText = replyBodyInput ? replyBodyInput.value.trim() : '';
        if (!bodyText) {
          showError('Digite o texto da resposta antes de criar o rascunho.');
          return;
        }
        const attachments = [];
        const file = replyAttachmentInput && replyAttachmentInput.files && replyAttachmentInput.files[0];
        if (file) {
          if (file.size > 10 * 1024 * 1024) {
            showError('Anexo excede o limite de 10 MB.');
            return;
          }
          attachments.push({
            filename: file.name,
            content_type: file.type || 'application/octet-stream',
            size_bytes: file.size
          });
        }
        try {
          const draft = await apiFetch(
            `/api/v1/mailflow/messages/${encodeURIComponent(state.selectedMessageId)}/reply-draft`,
            {
              method: 'POST',
              body: JSON.stringify({ body_text: bodyText, attachments })
            }
          );
          state.activeDraftId = draft.message_id;
          if (btnApprove) btnApprove.disabled = false;
          setComposerStatus('Rascunho criado. Marque a confirmação humana para aprovar o envio.');
          await loadMessages();
        } catch (err) {
          showError(`Falha ao criar rascunho: ${err.message}`);
        }
      });
    }

    if (btnApprove) {
      btnApprove.addEventListener('click', async () => {
        clearError();
        if (!state.activeDraftId) {
          showError('Crie ou selecione um rascunho antes de aprovar.');
          return;
        }
        if (!approvalCheck || !approvalCheck.checked) {
          showError('Marque a caixa de aprovação humana explícita antes de aprovar.');
          return;
        }
        try {
          await apiFetch(`/api/v1/mailflow/messages/${encodeURIComponent(state.activeDraftId)}/approve`, {
            method: 'POST',
            body: JSON.stringify({ confirm_send: true })
          });
          setComposerStatus(
            state.sendEnabled
              ? 'Rascunho aprovado por humano. Pronto para envio.'
              : 'Rascunho aprovado e auditado, mas o envio segue BLOQUEADO (MAILFLOW_SEND_ENABLED=false).'
          );
          if (btnSend) btnSend.disabled = !state.sendEnabled;
          await loadMessages();
        } catch (err) {
          showError(`Falha ao aprovar envio: ${err.message}`);
        }
      });
    }

    if (btnSend) {
      btnSend.addEventListener('click', async () => {
        clearError();
        if (!state.sendEnabled) {
          showError('Envio bloqueado: MAILFLOW_SEND_ENABLED está desligada (fail-closed).');
          return;
        }
        if (!state.activeDraftId) {
          showError('Selecione um rascunho aprovado para enviar.');
          return;
        }
        try {
          const receipt = await apiFetch(
            `/api/v1/mailflow/messages/${encodeURIComponent(state.activeDraftId)}/send`,
            { method: 'POST', body: JSON.stringify({}) }
          );
          setComposerStatus(`Envio registrado (${receipt.mode}) — ID: ${receipt.provider_send_id}`);
          await loadMessages();
        } catch (err) {
          showError(`Envio recusado: ${err.message}`);
        }
      });
    }

    return { state, loadStatus, loadMessages };
  }

  return {
    AUDIT_STATE_LABELS,
    MESSAGE_STATUS_LABELS,
    FOLDER_OPTIONS,
    buildListQueryUrl,
    formatSizeBytes,
    formatTimestamp,
    initMailflowPanel
  };
});
