/*
[PT-BR]: Controlador vanilla JS da interface mínima de operador do Svitanok (sessão isolada, fila priorizada, entregas versionadas, garantias e comandos em lote idempotentes).
[EN-GB]: Vanilla JS controller for the minimal Svitanok operator UI (isolated session, prioritized queue, versioned deliveries, warranties, and idempotent batch commands).
[AI-CTX]:
@llm-context: Frontend controller at assets/js/svitanok.js loaded by svitanok.html.
@llm-invariant: Communicates strictly with same-origin /api/svitanok/* using isolated svitanok_session cookie and X-Requested-With header; zero innerHTML, zero window.location.href, zero AI calls, zero real PII.
@llm-ui: Renders accessible pt-BR job queue cards, delivery/warranty forms, and idempotent batch execution logs using safe DOM APIs only.
*/
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (root && typeof root.document !== 'undefined') {
    root.SvitanokOperatorUI = api;
    if (root.document.readyState === 'loading') {
      root.document.addEventListener('DOMContentLoaded', () => api.initSvitanokApp(root));
    } else {
      api.initSvitanokApp(root);
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  const STATE_LABELS = Object.freeze({
    scheduled: 'Agendado',
    photographed: 'Fotografado',
    selection_sent: 'Seleção enviada',
    client_chose: 'Cliente escolheu',
    delivered: 'Entregue',
    cancelled: 'Cancelado'
  });

  const DELIVERY_STATUS_LABELS = Object.freeze({
    pending: 'Pendente',
    preparing: 'Preparando',
    ready: 'Pronta',
    delivered: 'Entregue',
    reopened: 'Reaberta'
  });

  const WARRANTY_STATUS_LABELS = Object.freeze({
    none: 'Sem garantia',
    active: 'Garantia ativa',
    claim_open: 'Chamado aberto',
    resolved: 'Resolvida',
    expired: 'Expirada'
  });

  const NEXT_WORKFLOW_STATE = Object.freeze({
    scheduled: 'photographed',
    photographed: 'selection_sent',
    selection_sent: 'client_chose',
    client_chose: 'delivered'
  });

  function generateSyntheticBatchKey(prefix) {
    const cleanPrefix = String(prefix || 'syn-lote').replace(/[^a-zA-Z0-9_-]/g, '');
    const stamp = Date.now().toString(36);
    const rand = Math.floor(Math.random() * 100000).toString(36);
    return `${cleanPrefix}-${stamp}-${rand}`;
  }

  function buildBatchRequestPayload(input) {
    const action = String(input.action || '').trim();
    const jobIds = Array.isArray(input.jobIds) ? input.jobIds.filter(Boolean) : [];
    const idempotencyKey = String(input.idempotencyKey || '').trim();
    if (!idempotencyKey) {
      throw new Error('Informe uma chave de idempotência para o comando em lote.');
    }
    if (jobIds.length === 0) {
      throw new Error('Selecione ao menos um trabalho na fila antes de executar o lote.');
    }

    const payload = {
      idempotency_key: idempotencyKey,
      action,
      job_ids: jobIds
    };
    const note = String(input.note || '').trim();

    if (action === 'transition_state') {
      payload.target_state = String(input.targetState || '').trim();
      if (note) payload.notes = note;
    } else if (action === 'update_delivery') {
      payload.delivery_status = String(input.deliveryStatus || '').trim();
      if (note) payload.notes = note;
    } else if (action === 'open_warranty_claim') {
      if (!note) {
        throw new Error('Informe o motivo sintético para abrir o chamado de garantia em lote.');
      }
      payload.reason = note;
    } else if (action === 'resolve_warranty_claim') {
      if (!note) {
        throw new Error('Informe a resolução sintética para encerrar o chamado em lote.');
      }
      payload.resolution = note;
    } else if (action === 'activate_warranty' && note) {
      payload.reason = note;
    }

    return payload;
  }

  function formatBatchSummary(record) {
    if (!record) return '';
    const replayTag = record.idempotent_replay ? ' (replay idempotente)' : ' (nova execução)';
    return `Lote ${record.idempotency_key}${replayTag}: ${record.succeeded_count}/${record.total_count} aplicados, ${record.failed_count} com falha.`;
  }

  function createSvitanokClient(baseUrl, fetchImpl) {
    const origin = String(baseUrl || '').replace(/\/+$/, '');
    const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);

    async function request(path, options) {
      if (!doFetch) {
        throw new Error('Cliente HTTP indisponível neste ambiente.');
      }
      const opts = options || {};
      const method = opts.method || 'GET';
      const headers = Object.assign({}, opts.headers || {});
      if (method !== 'GET' && method !== 'HEAD') {
        headers['X-Requested-With'] = 'svitanok-ui';
      }
      if (opts.body !== undefined) {
        headers['Content-Type'] = 'application/json';
      }
      const response = await doFetch(`${origin}${path}`, {
        method,
        credentials: 'include',
        headers,
        body: opts.body !== undefined ? JSON.stringify(opts.body) : undefined
      });
      const text = await response.text();
      let data = null;
      if (text) {
        try {
          data = JSON.parse(text);
        } catch (_err) {
          data = { error: text };
        }
      }
      if (!response.ok) {
        const msg = (data && data.error) ? String(data.error) : `Erro HTTP ${response.status}`;
        const err = new Error(msg);
        err.status = response.status;
        throw err;
      }
      return { status: response.status, data };
    }

    return {
      login(username, password) {
        return request('/api/svitanok/auth/login', {
          method: 'POST',
          body: { username, password }
        });
      },
      me() {
        return request('/api/svitanok/auth/me', { method: 'GET' });
      },
      logout() {
        return request('/api/svitanok/auth/logout', { method: 'POST' });
      },
      getQueue() {
        return request('/api/svitanok/queue', { method: 'GET' });
      },
      listJobs(stateFilter) {
        const qs = stateFilter && stateFilter !== 'all'
          ? `?state=${encodeURIComponent(stateFilter)}`
          : '';
        return request(`/api/svitanok/jobs${qs}`, { method: 'GET' });
      },
      createJob(payload) {
        return request('/api/svitanok/jobs', { method: 'POST', body: payload });
      },
      transitionJob(jobId, targetState) {
        return request(`/api/svitanok/jobs/${encodeURIComponent(jobId)}/transition`, {
          method: 'POST',
          body: { target_state: targetState }
        });
      },
      recordDelivery(jobId, payload) {
        return request(`/api/svitanok/jobs/${encodeURIComponent(jobId)}/deliveries`, {
          method: 'POST',
          body: payload
        });
      },
      updateWarranty(jobId, payload) {
        return request(`/api/svitanok/jobs/${encodeURIComponent(jobId)}/warranties`, {
          method: 'POST',
          body: payload
        });
      },
      executeBatch(payload) {
        return request('/api/svitanok/batches', {
          method: 'POST',
          headers: { 'Idempotency-Key': payload.idempotency_key },
          body: payload
        });
      },
      listBatches() {
        return request('/api/svitanok/batches?limit=10', { method: 'GET' });
      }
    };
  }

  function clearNode(node) {
    while (node && node.firstChild) {
      node.removeChild(node.firstChild);
    }
  }

  function initSvitanokApp(win) {
    const doc = win.document;
    const authSection = doc.getElementById('svt-auth-section');
    const workspace = doc.getElementById('svt-workspace');
    const sessionBar = doc.getElementById('svt-session-bar');
    const sessionLabel = doc.getElementById('svt-session-label');
    const loginForm = doc.getElementById('svt-login-form');
    const loginError = doc.getElementById('svt-login-error');
    const loginErrorText = doc.getElementById('svt-login-error-text');
    const btnLogout = doc.getElementById('svt-btn-logout');

    if (!loginForm || !workspace) {
      return;
    }

    const baseUrl = (win.location && /^https?:/.test(win.location.origin || ''))
      ? win.location.origin
      : 'http://127.0.0.1:8080';
    const client = createSvitanokClient(baseUrl);

    const kpiActive = doc.getElementById('svt-kpi-active-value');
    const kpiOverdue = doc.getElementById('svt-kpi-overdue-value');
    const kpiReady = doc.getElementById('svt-kpi-ready-value');
    const kpiClaims = doc.getElementById('svt-kpi-claims-value');
    const filterState = doc.getElementById('svt-filter-state');
    const btnRefresh = doc.getElementById('svt-btn-refresh');
    const jobsList = doc.getElementById('svt-jobs-list');
    const batchesList = doc.getElementById('svt-batches-list');
    const statusSuccess = doc.getElementById('svt-status-success');
    const statusSuccessText = doc.getElementById('svt-status-success-text');
    const statusError = doc.getElementById('svt-status-error');
    const statusErrorText = doc.getElementById('svt-status-error-text');

    const createJobForm = doc.getElementById('svt-create-job-form');
    const deliveryForm = doc.getElementById('svt-delivery-form');
    const deliveryJobSelect = doc.getElementById('svt-delivery-job');
    const warrantyForm = doc.getElementById('svt-warranty-form');
    const warrantyJobSelect = doc.getElementById('svt-warranty-job');
    const batchForm = doc.getElementById('svt-batch-form');
    const batchKeyInput = doc.getElementById('svt-batch-key');
    const btnNewKey = doc.getElementById('svt-btn-new-key');

    const selectedJobIds = new Set();
    let currentJobs = [];

    if (batchKeyInput && !batchKeyInput.value) {
      batchKeyInput.value = generateSyntheticBatchKey('syn-lote');
    }

    function showFeedback(kind, message) {
      if (kind === 'success') {
        statusSuccess.hidden = false;
        statusSuccessText.textContent = message;
        statusError.hidden = true;
      } else {
        statusError.hidden = false;
        statusErrorText.textContent = message;
        statusSuccess.hidden = true;
      }
    }

    function setSignedIn(operator) {
      if (operator) {
        authSection.hidden = true;
        workspace.hidden = false;
        sessionBar.hidden = false;
        sessionLabel.textContent = `Operador: ${operator.username} (${operator.role}) · Escopo isolado Svitanok`;
        loginError.hidden = true;
      } else {
        authSection.hidden = false;
        workspace.hidden = true;
        sessionBar.hidden = true;
        sessionLabel.textContent = '';
      }
    }

    function populateJobSelect(selectEl, jobs) {
      if (!selectEl) return;
      const previous = selectEl.value;
      clearNode(selectEl);
      for (const job of jobs) {
        const opt = doc.createElement('option');
        opt.value = job.job_id;
        opt.textContent = `${job.job_code} — ${job.title} (${STATE_LABELS[job.state] || job.state})`;
        if (job.job_id === previous) {
          opt.selected = true;
        }
        selectEl.appendChild(opt);
      }
    }

    function renderJobs(jobs) {
      clearNode(jobsList);
      if (!jobs.length) {
        const empty = doc.createElement('p');
        empty.className = 'panel-meta';
        empty.textContent = 'Nenhum trabalho encontrado para o filtro selecionado.';
        jobsList.appendChild(empty);
        return;
      }

      for (const job of jobs) {
        const card = doc.createElement('article');
        card.className = 'overview-card';

        const headerRow = doc.createElement('div');
        const checkbox = doc.createElement('input');
        checkbox.type = 'checkbox';
        checkbox.id = `svt-select-${job.job_id}`;
        checkbox.checked = selectedJobIds.has(job.job_id);
        checkbox.addEventListener('change', () => {
          if (checkbox.checked) {
            selectedJobIds.add(job.job_id);
          } else {
            selectedJobIds.delete(job.job_id);
          }
        });

        const label = doc.createElement('label');
        label.htmlFor = checkbox.id;
        label.textContent = ` [P${job.priority}] ${job.job_code} — ${job.title}`;
        headerRow.appendChild(checkbox);
        headerRow.appendChild(label);
        card.appendChild(headerRow);

        const meta = doc.createElement('p');
        meta.className = 'panel-meta';
        const stateText = STATE_LABELS[job.state] || job.state;
        const deliveryText = DELIVERY_STATUS_LABELS[job.delivery_status] || job.delivery_status;
        const warrantyText = WARRANTY_STATUS_LABELS[job.warranty_status] || job.warranty_status;
        meta.textContent = `Estado: ${stateText} · Entrega: ${deliveryText} · Garantia: ${warrantyText}`;
        card.appendChild(meta);

        const nextState = NEXT_WORKFLOW_STATE[job.state];
        if (nextState) {
          const btnAdvance = doc.createElement('button');
          btnAdvance.type = 'button';
          btnAdvance.className = 'btn';
          btnAdvance.textContent = `Avançar para ${STATE_LABELS[nextState] || nextState}`;
          btnAdvance.addEventListener('click', async () => {
            try {
              await client.transitionJob(job.job_id, nextState);
              showFeedback('success', `Trabalho ${job.job_code} avançado para ${STATE_LABELS[nextState]}.`);
              await refreshAll();
            } catch (err) {
              showFeedback('error', err.message || 'Falha ao avançar estado do trabalho.');
            }
          });
          card.appendChild(btnAdvance);
        }

        jobsList.appendChild(card);
      }
    }

    function renderBatches(batches) {
      clearNode(batchesList);
      if (!batches.length) {
        const empty = doc.createElement('p');
        empty.className = 'panel-meta';
        empty.textContent = 'Nenhum comando em lote executado nesta sessão.';
        batchesList.appendChild(empty);
        return;
      }
      for (const batch of batches) {
        const item = doc.createElement('p');
        item.className = 'panel-meta';
        item.textContent = formatBatchSummary(batch);
        batchesList.appendChild(item);
      }
    }

    async function refreshAll() {
      const [queueRes, jobsRes, batchesRes] = await Promise.all([
        client.getQueue(),
        client.listJobs(filterState ? filterState.value : 'all'),
        client.listBatches()
      ]);
      const q = queueRes.data;
      kpiActive.textContent = String(q.total_active);
      kpiOverdue.textContent = String(q.overdue_count);
      kpiReady.textContent = String(q.ready_for_delivery_count);
      kpiClaims.textContent = String(q.open_warranty_claims_count);

      currentJobs = Array.isArray(jobsRes.data) ? jobsRes.data : [];
      renderJobs(currentJobs);
      populateJobSelect(deliveryJobSelect, currentJobs);
      populateJobSelect(warrantyJobSelect, currentJobs);
      renderBatches(Array.isArray(batchesRes.data) ? batchesRes.data : []);
    }

    loginForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      const username = doc.getElementById('svt-login-username').value.trim();
      const password = doc.getElementById('svt-login-password').value;
      try {
        const res = await client.login(username, password);
        setSignedIn(res.data.operator);
        await refreshAll();
      } catch (err) {
        loginError.hidden = false;
        loginErrorText.textContent = err.message || 'Falha na autenticação do Svitanok.';
      }
    });

    btnLogout.addEventListener('click', async () => {
      try {
        await client.logout();
      } catch (_err) {
        // Clear UI state even if session already expired.
      }
      selectedJobIds.clear();
      setSignedIn(null);
    });

    btnRefresh.addEventListener('click', () => {
      refreshAll().catch((err) => showFeedback('error', err.message));
    });

    filterState.addEventListener('change', () => {
      refreshAll().catch((err) => showFeedback('error', err.message));
    });

    createJobForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const payload = {
          job_code: doc.getElementById('svt-job-code').value.trim(),
          title: doc.getElementById('svt-job-title').value.trim(),
          priority: Number(doc.getElementById('svt-job-priority').value || 3),
          warranty_days: Number(doc.getElementById('svt-job-warranty-days').value || 30),
          scheduled_at: new Date().toISOString()
        };
        const res = await client.createJob(payload);
        showFeedback('success', `Trabalho ${res.data.job_code} criado na fila.`);
        createJobForm.reset();
        await refreshAll();
      } catch (err) {
        showFeedback('error', err.message || 'Falha ao criar trabalho.');
      }
    });

    deliveryForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const jobId = deliveryJobSelect.value;
        const payload = {
          channel: doc.getElementById('svt-delivery-channel').value,
          status: doc.getElementById('svt-delivery-status').value,
          asset_count: Number(doc.getElementById('svt-delivery-assets').value || 0),
          delivery_reference: doc.getElementById('svt-delivery-ref').value.trim()
        };
        const res = await client.recordDelivery(jobId, payload);
        showFeedback('success', `Entrega v${res.data.delivery.version} registrada (${DELIVERY_STATUS_LABELS[res.data.delivery.status]}).`);
        await refreshAll();
      } catch (err) {
        showFeedback('error', err.message || 'Falha ao registrar entrega.');
      }
    });

    warrantyForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const jobId = warrantyJobSelect.value;
        const action = doc.getElementById('svt-warranty-action').value;
        const payload = {
          action,
          reason: doc.getElementById('svt-warranty-reason').value.trim() || undefined,
          resolution: doc.getElementById('svt-warranty-resolution').value.trim() || undefined,
          extend_days: action === 'extend'
            ? Number(doc.getElementById('svt-warranty-extend-days').value || 15)
            : undefined
        };
        const res = await client.updateWarranty(jobId, payload);
        showFeedback('success', `Garantia atualizada: ${WARRANTY_STATUS_LABELS[res.data.job.warranty_status]}.`);
        await refreshAll();
      } catch (err) {
        showFeedback('error', err.message || 'Falha ao atualizar garantia.');
      }
    });

    btnNewKey.addEventListener('click', () => {
      batchKeyInput.value = generateSyntheticBatchKey('syn-lote');
    });

    batchForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      try {
        const payload = buildBatchRequestPayload({
          idempotencyKey: batchKeyInput.value,
          action: doc.getElementById('svt-batch-action').value,
          jobIds: Array.from(selectedJobIds),
          targetState: doc.getElementById('svt-batch-target-state').value,
          deliveryStatus: doc.getElementById('svt-batch-delivery-status').value,
          note: doc.getElementById('svt-batch-note').value
        });
        const res = await client.executeBatch(payload);
        showFeedback('success', formatBatchSummary(res.data));
        await refreshAll();
      } catch (err) {
        showFeedback('error', err.message || 'Falha ao executar comando em lote.');
      }
    });

    client.me()
      .then((res) => {
        setSignedIn(res.data.operator);
        return refreshAll();
      })
      .catch(() => {
        setSignedIn(null);
      });
  }

  return {
    STATE_LABELS,
    DELIVERY_STATUS_LABELS,
    WARRANTY_STATUS_LABELS,
    NEXT_WORKFLOW_STATE,
    generateSyntheticBatchKey,
    buildBatchRequestPayload,
    formatBatchSummary,
    createSvitanokClient,
    initSvitanokApp
  };
});
