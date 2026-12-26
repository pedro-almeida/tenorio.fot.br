/*
[PT-BR]: Controlador cliente da fila local de entrada (inbound) e prontidão de piloto Tenório: validação anti-PII, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta, checklist de 6 etapas e plano de 14 dias.
[EN-GB]: Client controller for Tenório local inbound queue and pilot readiness: anti-PII guard, duplicate detection, novo->qualificado->piloto->proposta pipeline, 6-step checklist, and 14-day plan.
[AI-CTX]:
@llm-context: Vanilla ES6 browser/CommonJS module at assets/js/inbound-pilot.js powering piloto-inbound.html and tested by scripts/test-inbound-pilot.mjs.
@llm-invariant: Zero innerHTML, zero window.location.href, zero external trackers, zero email/WhatsApp sends, synthetic records only, unchecked consent by default.
@llm-security: Blocks literal email addresses, CPF/CNPJ, phone numbers, and external messaging URLs before local state or localhost API calls.
*/
(function (root, factory) {
  const exportsObj = factory();
  if (typeof module !== 'undefined' && module.exports) {
    module.exports = exportsObj;
  }
  if (typeof window !== 'undefined') {
    window.TenorioInboundPilot = exportsObj;
    if (typeof document !== 'undefined') {
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', () => exportsObj.initInboundPilotPage());
      } else {
        exportsObj.initInboundPilotPage();
      }
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  const DEFAULT_API_BASE_URL = 'http://127.0.0.1:8080';

  const LEAD_SOURCES = Object.freeze({
    site_direto: 'Site direto',
    instagram_organico: 'Instagram orgânico',
    indicacao_local: 'Indicação local',
    portfolio_qr: 'QR do portfólio',
    demo_local: 'Demonstração local'
  });

  const LEAD_INTERESTS = Object.freeze({
    ensaio_essencial: 'Ensaio Essencial',
    ensaio_completo: 'Ensaio Completo',
    ensaio_premium: 'Ensaio Premium',
    piloto_zorya: 'Piloto Zorya (Galeria)',
    piloto_svitanok: 'Piloto Svitanok (Operação)',
    piloto_combinado: 'Piloto Combinado (Local)'
  });

  const BUDGET_BANDS = Object.freeze({
    ate_350: 'Até R$ 350',
    entre_350_500: 'Entre R$ 350 e R$ 500',
    entre_500_800: 'Entre R$ 500 e R$ 800',
    acima_800: 'Acima de R$ 800',
    piloto_sob_consulta: 'Piloto sob consulta'
  });

  const LEAD_STATUSES = Object.freeze(['novo', 'qualificado', 'piloto', 'proposta']);

  const LEAD_STATUS_LABELS = Object.freeze({
    novo: 'Novo',
    qualificado: 'Qualificado',
    piloto: 'Piloto',
    proposta: 'Proposta'
  });

  const PILOT_CHECKLIST_KEYS = Object.freeze([
    'synthetic_scope_confirmed',
    'catalog_prices_reviewed',
    'local_demo_completed',
    'gallery_flow_validated',
    'success_criteria_agreed',
    'manual_handoff_ready'
  ]);

  const FOURTEEN_DAY_PLAN = Object.freeze([
    {
      days: 'Dias 1–2',
      title: 'Preparação local e higiene sintética',
      goal: 'Validar consentimento (check-consent), subir backend Rust + PostgreSQL local (sem Docker) e conferir que todos os portões externos permanecem desligados.'
    },
    {
      days: 'Dias 3–4',
      title: 'Captura e triagem na fila inbound',
      goal: 'Registrar leads sintéticos ou anônimos na fila local, rodar detecção de duplicidade e confirmar consentimento explícito antes de qualificar.'
    },
    {
      days: 'Dias 5–7',
      title: 'Demonstração local de 5 minutos e onboarding',
      goal: 'Executar o roteiro cronometrado (Tenório, Zorya, Svitanok, Hedla, Svitlo) e preencher os 6 critérios do checklist de onboarding do piloto.'
    },
    {
      days: 'Dias 8–10',
      title: 'Execução assistida do fluxo de galeria e trabalhos',
      goal: 'Validar seleção por token individual (Zorya), controle de etapas/garantia (Svitanok) e conciliação em centavos (Hedla) no fluxo diário.'
    },
    {
      days: 'Dias 11–12',
      title: 'Medição dos critérios objetivos de sucesso',
      goal: 'Revisar tempo economizado por entrega, zero erros de arredondamento, zero publicação automática indevida e clareza do catálogo Pix/cartão.'
    },
    {
      days: 'Dias 13–14',
      title: 'Decisão go/no-go e preparo manual da proposta',
      goal: 'Avançar leads elegíveis de piloto para proposta somente se os critérios de sucesso forem atingidos; decisão final e comunicação ficam 100% manuais com Pedro.'
    }
  ]);

  function defaultChecklist() {
    return {
      synthetic_scope_confirmed: false,
      catalog_prices_reviewed: false,
      local_demo_completed: false,
      gallery_flow_validated: false,
      success_criteria_agreed: false,
      manual_handoff_ready: false
    };
  }

  function countChecklistCompleted(checklist) {
    const safe = checklist || {};
    return PILOT_CHECKLIST_KEYS.filter((key) => safe[key] === true).length;
  }

  function rejectLiteralContactData(fieldName, value) {
    const text = String(value || '');
    if (text.includes('@') && text.includes('.')) {
      return `${fieldName} não pode conter endereço de e-mail literal.`;
    }
    const lower = text.toLowerCase();
    for (const forbidden of [
      'wa.me/',
      'api.whatsapp.com',
      'mailto:',
      'tel:',
      'http://',
      'https://',
      't.me/'
    ]) {
      if (lower.includes(forbidden)) {
        return `${fieldName} não pode conter links externos ou canais diretos de contato.`;
      }
    }
    const digitsOnly = text.replace(/\D/g, '');
    const onlyDigitsAndPunct = text.length > 0 && /^[\d.\-/\s]+$/.test(text);
    if (onlyDigitsAndPunct && (digitsOnly.length === 11 || digitsOnly.length === 14)) {
      return `${fieldName} não pode conter CPF/CNPJ literal.`;
    }
    const scrubbed = text.replace(/\b\d{4}-\d{2}-\d{2}\b/g, ' ');
    let digitRun = 0;
    let hasPhonePunct = false;
    for (const ch of scrubbed) {
      if (ch >= '0' && ch <= '9') {
        digitRun += 1;
      } else if (
        ch === '+' ||
        ch === '(' ||
        ch === ')' ||
        ch === '-' ||
        ch === ' ' ||
        ch === '.' ||
        ch === '/'
      ) {
        if (digitRun > 0 || ch === '+' || ch === '(') {
          hasPhonePunct = true;
        }
      } else {
        if (digitRun >= 10 || (digitRun >= 8 && hasPhonePunct)) {
          return `${fieldName} não pode conter número de telefone literal.`;
        }
        digitRun = 0;
        hasPhonePunct = false;
      }
    }
    if (digitRun >= 10 || (digitRun >= 8 && hasPhonePunct)) {
      return `${fieldName} não pode conter número de telefone literal.`;
    }
    return null;
  }

  function validateLeadInput(input) {
    const syntheticRef = String(input.synthetic_ref || '').trim();
    const dateWindow = String(input.date_window || '').trim();
    const notes = String(input.notes || '').trim();

    if (!syntheticRef || syntheticRef.length > 64) {
      return 'Informe uma referência sintética entre 1 e 64 caracteres (ex.: syn-lead-004).';
    }
    if (!/^[A-Za-z0-9_-]+$/.test(syntheticRef)) {
      return 'Referência sintética deve conter apenas letras ASCII, dígitos, hífen ou sublinhado.';
    }
    const refPii = rejectLiteralContactData('Referência sintética', syntheticRef);
    if (refPii) return refPii;

    if (!Object.prototype.hasOwnProperty.call(LEAD_SOURCES, input.source)) {
      return 'Origem inválida.';
    }
    if (!Object.prototype.hasOwnProperty.call(LEAD_INTERESTS, input.interest)) {
      return 'Interesse inválido.';
    }
    if (!Object.prototype.hasOwnProperty.call(BUDGET_BANDS, input.budget_band)) {
      return 'Faixa de orçamento inválida.';
    }
    if (!dateWindow || dateWindow.length > 64) {
      return 'Informe uma janela de datas entre 1 e 64 caracteres.';
    }
    const windowPii = rejectLiteralContactData('Janela de datas', dateWindow);
    if (windowPii) return windowPii;

    if (notes.length > 500) {
      return 'Observações devem ter no máximo 500 caracteres.';
    }
    if (notes) {
      const notesPii = rejectLiteralContactData('Observações', notes);
      if (notesPii) return notesPii;
    }
    return null;
  }

  function computeNormalizedDedupKey(syntheticRef, interest, dateWindow) {
    const cleanRef = String(syntheticRef || '').trim().toLowerCase();
    const cleanInterest = String(interest || '').trim().toLowerCase();
    const cleanWindow = String(dateWindow || '')
      .trim()
      .toLowerCase()
      .split(/\s+/)
      .join(' ');
    return `${cleanRef}|${cleanInterest}|${cleanWindow}`;
  }

  function nextAllowedStatus(currentStatus) {
    const idx = LEAD_STATUSES.indexOf(currentStatus);
    if (idx === -1 || idx >= LEAD_STATUSES.length - 1) {
      return null;
    }
    return LEAD_STATUSES[idx + 1];
  }

  function canTransitionStatus(currentStatus, targetStatus, consentFlag) {
    if (nextAllowedStatus(currentStatus) !== targetStatus) {
      return {
        ok: false,
        reason: `Transição inválida de "${currentStatus}" para "${targetStatus}" (pipeline obrigatória: novo -> qualificado -> piloto -> proposta).`
      };
    }
    if (!consentFlag) {
      return {
        ok: false,
        reason: 'Consentimento explícito (consent_flag=true) é obrigatório antes de avançar de "novo".'
      };
    }
    return { ok: true, reason: null };
  }

  function detectDuplicates(leads, candidate) {
    const dedupKey = computeNormalizedDedupKey(
      candidate.synthetic_ref,
      candidate.interest,
      candidate.date_window
    );
    const refLower = String(candidate.synthetic_ref || '').trim().toLowerCase();
    let exactMatchId = null;
    const possibleDuplicateIds = [];
    for (const lead of leads) {
      const leadKey =
        lead.dedup_key_norm ||
        computeNormalizedDedupKey(lead.synthetic_ref, lead.interest, lead.date_window);
      if (leadKey === dedupKey) {
        exactMatchId = lead.lead_id;
      } else if (
        lead.synthetic_ref.toLowerCase() === refLower &&
        lead.interest === candidate.interest
      ) {
        possibleDuplicateIds.push(lead.lead_id);
      }
    }
    return {
      dedup_key: dedupKey,
      is_exact_duplicate: exactMatchId !== null,
      exact_match_id: exactMatchId,
      possible_duplicate_ids: possibleDuplicateIds
    };
  }

  function buildInitialSyntheticLeads() {
    const now = '2026-12-26T12:00:00Z';
    return [
      {
        lead_id: 'syn-uuid-0001',
        synthetic_ref: 'syn-lead-001',
        source: 'demo_local',
        interest: 'piloto_combinado',
        budget_band: 'piloto_sob_consulta',
        date_window: '2027-01-05..2027-01-19',
        consent_flag: true,
        status: 'piloto',
        notes: 'Registro sintético para validação do piloto combinado de 14 dias.',
        pilot_checklist: {
          synthetic_scope_confirmed: true,
          catalog_prices_reviewed: true,
          local_demo_completed: true,
          gallery_flow_validated: false,
          success_criteria_agreed: false,
          manual_handoff_ready: false
        },
        created_at: now,
        updated_at: now
      },
      {
        lead_id: 'syn-uuid-0002',
        synthetic_ref: 'syn-lead-002',
        source: 'site_direto',
        interest: 'ensaio_completo',
        budget_band: 'entre_350_500',
        date_window: '2027-01-10..2027-01-20',
        consent_flag: true,
        status: 'qualificado',
        notes: 'Registro sintético qualificado aguardando janela de piloto.',
        pilot_checklist: defaultChecklist(),
        created_at: now,
        updated_at: now
      },
      {
        lead_id: 'syn-uuid-0003',
        synthetic_ref: 'syn-lead-003',
        source: 'instagram_organico',
        interest: 'piloto_zorya',
        budget_band: 'entre_500_800',
        date_window: '2027-01-15..2027-01-30',
        consent_flag: false,
        status: 'novo',
        notes: 'Aguardando registro explícito de consentimento antes de qualificar.',
        pilot_checklist: defaultChecklist(),
        created_at: now,
        updated_at: now
      }
    ];
  }

  function createInboundLeadStore(initialLeads) {
    let seq = 100;
    const rows = (initialLeads || buildInitialSyntheticLeads()).map((item) => ({
      ...item,
      dedup_key_norm: computeNormalizedDedupKey(
        item.synthetic_ref,
        item.interest,
        item.date_window
      ),
      pilot_checklist: { ...defaultChecklist(), ...(item.pilot_checklist || {}) }
    }));

    function hydrate(row) {
      const possible = rows
        .filter(
          (other) =>
            other.lead_id !== row.lead_id &&
            other.synthetic_ref.toLowerCase() === row.synthetic_ref.toLowerCase() &&
            other.interest === row.interest
        )
        .map((other) => other.lead_id);
      const completed = countChecklistCompleted(row.pilot_checklist);
      return {
        lead_id: row.lead_id,
        synthetic_ref: row.synthetic_ref,
        source: row.source,
        interest: row.interest,
        budget_band: row.budget_band,
        date_window: row.date_window,
        consent_flag: row.consent_flag,
        status: row.status,
        next_allowed_status: nextAllowedStatus(row.status),
        dedup_key: row.dedup_key_norm,
        possible_duplicate_ids: possible,
        notes: row.notes || '',
        pilot_checklist: { ...row.pilot_checklist },
        pilot_checklist_completed: completed,
        pilot_checklist_total: PILOT_CHECKLIST_KEYS.length,
        pilot_ready: completed === PILOT_CHECKLIST_KEYS.length,
        created_at: row.created_at,
        updated_at: row.updated_at
      };
    }

    function computeCounts(all) {
      const counts = {
        novo: 0,
        qualificado: 0,
        piloto: 0,
        proposta: 0,
        total: all.length,
        consented: 0,
        with_possible_duplicates: 0
      };
      for (const lead of all) {
        counts[lead.status] += 1;
        if (lead.consent_flag) counts.consented += 1;
        if (lead.possible_duplicate_ids.length > 0) counts.with_possible_duplicates += 1;
      }
      return counts;
    }

    return {
      listQueue(filters) {
        const f = filters || {};
        const all = rows.map(hydrate);
        const counts = computeCounts(all);
        const filtered = all.filter((lead) => {
          if (f.status && f.status !== 'all' && lead.status !== f.status) return false;
          if (f.source && f.source !== 'all' && lead.source !== f.source) return false;
          if (f.interest && f.interest !== 'all' && lead.interest !== f.interest) return false;
          return true;
        });
        return { counts, leads: filtered };
      },

      checkDuplicate(candidate) {
        const err = validateLeadInput({
          synthetic_ref: candidate.synthetic_ref,
          source: 'site_direto',
          interest: candidate.interest,
          budget_band: 'piloto_sob_consulta',
          date_window: candidate.date_window,
          notes: ''
        });
        if (err) {
          throw new Error(err);
        }
        return detectDuplicates(rows, candidate);
      },

      createLead(input) {
        const err = validateLeadInput(input);
        if (err) {
          throw new Error(err);
        }
        const dup = detectDuplicates(rows, input);
        if (dup.is_exact_duplicate) {
          throw new Error(`Lead sintético duplicado detectado (existente: ${dup.exact_match_id}).`);
        }
        seq += 1;
        const now = new Date().toISOString();
        const row = {
          lead_id: `syn-local-${seq}`,
          synthetic_ref: input.synthetic_ref.trim(),
          source: input.source,
          interest: input.interest,
          budget_band: input.budget_band,
          date_window: input.date_window.trim(),
          consent_flag: Boolean(input.consent_flag),
          status: 'novo',
          dedup_key_norm: dup.dedup_key,
          notes: String(input.notes || '').trim(),
          pilot_checklist: defaultChecklist(),
          created_at: now,
          updated_at: now
        };
        rows.unshift(row);
        return hydrate(row);
      },

      transitionStatus(leadId, targetStatus) {
        const row = rows.find((item) => item.lead_id === leadId);
        if (!row) {
          throw new Error('Lead sintético não encontrado.');
        }
        const check = canTransitionStatus(row.status, targetStatus, row.consent_flag);
        if (!check.ok) {
          throw new Error(check.reason);
        }
        row.status = targetStatus;
        row.updated_at = new Date().toISOString();
        return hydrate(row);
      },

      updateConsent(leadId, consentFlag) {
        const row = rows.find((item) => item.lead_id === leadId);
        if (!row) {
          throw new Error('Lead sintético não encontrado.');
        }
        if (!consentFlag && row.status !== 'novo') {
          throw new Error('Não é possível remover o consentimento após sair da etapa "novo".');
        }
        row.consent_flag = Boolean(consentFlag);
        row.updated_at = new Date().toISOString();
        return hydrate(row);
      },

      updatePilotChecklist(leadId, checklist) {
        const row = rows.find((item) => item.lead_id === leadId);
        if (!row) {
          throw new Error('Lead sintético não encontrado.');
        }
        const next = defaultChecklist();
        for (const key of PILOT_CHECKLIST_KEYS) {
          next[key] = Boolean(checklist && checklist[key]);
        }
        row.pilot_checklist = next;
        row.updated_at = new Date().toISOString();
        return hydrate(row);
      }
    };
  }

  function createInboundApiClient(baseUrl, fetchImpl) {
    const cleanBase = String(baseUrl || DEFAULT_API_BASE_URL).replace(/\/+$/, '');
    const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);

    async function request(method, path, body) {
      if (!doFetch) {
        throw new Error('Fetch indisponível neste ambiente.');
      }
      const headers = { 'X-Requested-With': 'tenorio-inbound-pilot' };
      const init = {
        method,
        credentials: 'include',
        headers
      };
      if (body !== undefined) {
        headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(body);
      }
      const res = await doFetch(`${cleanBase}${path}`, init);
      const data = await res.json().catch(() => ({}));
      if (!res.ok) {
        throw new Error(data.error || `Erro HTTP ${res.status}`);
      }
      return data;
    }

    return {
      listQueue(filters) {
        const params = new URLSearchParams();
        if (filters && filters.status && filters.status !== 'all') {
          params.set('status', filters.status);
        }
        if (filters && filters.source && filters.source !== 'all') {
          params.set('source', filters.source);
        }
        if (filters && filters.interest && filters.interest !== 'all') {
          params.set('interest', filters.interest);
        }
        const qs = params.toString();
        return request('GET', `/api/v1/inbound/leads${qs ? `?${qs}` : ''}`);
      },
      checkDuplicate(payload) {
        return request('POST', '/api/v1/inbound/leads/check-duplicate', payload);
      },
      createLead(payload) {
        return request('POST', '/api/v1/inbound/leads', payload);
      },
      transitionStatus(leadId, targetStatus) {
        return request('PATCH', `/api/v1/inbound/leads/${encodeURIComponent(leadId)}/status`, {
          target_status: targetStatus
        });
      },
      updateConsent(leadId, consentFlag) {
        return request('PATCH', `/api/v1/inbound/leads/${encodeURIComponent(leadId)}/consent`, {
          consent_flag: Boolean(consentFlag)
        });
      },
      updatePilotChecklist(leadId, checklist) {
        return request(
          'PATCH',
          `/api/v1/inbound/leads/${encodeURIComponent(leadId)}/pilot-checklist`,
          { checklist }
        );
      }
    };
  }

  function initInboundPilotPage() {
    if (typeof document === 'undefined') return;
    const form = document.getElementById('inbound-lead-form');
    if (!form) return;

    const modeSelect = document.getElementById('inbound-storage-mode');
    const modeStatus = document.getElementById('inbound-mode-status');
    const formStatusBox = document.getElementById('inbound-form-status');
    const formStatusText = document.getElementById('inbound-form-status-text');
    const formErrorBox = document.getElementById('inbound-form-error');
    const formErrorText = document.getElementById('inbound-form-error-text');
    const queueErrorBox = document.getElementById('inbound-queue-error');
    const queueErrorText = document.getElementById('inbound-queue-error-text');
    const queueEmptyBox = document.getElementById('inbound-queue-empty');
    const queueList = document.getElementById('inbound-queue-list');
    const statusFilter = document.getElementById('queue-filter-status');
    const sourceFilter = document.getElementById('queue-filter-source');
    const btnRefresh = document.getElementById('btn-refresh-queue');
    const btnCheckDup = document.getElementById('btn-check-duplicate');
    const btnSaveChecklist = document.getElementById('btn-save-checklist');
    const checklistTarget = document.getElementById('pilot-checklist-target');
    const checklistProgress = document.getElementById('pilot-checklist-progress');
    const planList = document.getElementById('pilot-14day-plan-list');

    const localStore = createInboundLeadStore();
    const apiClient = createInboundApiClient(DEFAULT_API_BASE_URL);
    let selectedLeadId = null;
    let currentLeads = [];

    function isApiMode() {
      return modeSelect && modeSelect.value === 'local_api';
    }

    function showFormStatus(msg) {
      if (formErrorBox) formErrorBox.hidden = true;
      if (formStatusText) formStatusText.textContent = msg;
      if (formStatusBox) formStatusBox.hidden = false;
    }

    function showFormError(msg) {
      if (formStatusBox) formStatusBox.hidden = true;
      if (formErrorText) formErrorText.textContent = msg;
      if (formErrorBox) formErrorBox.hidden = false;
    }

    function showQueueError(msg) {
      if (queueErrorText) queueErrorText.textContent = msg;
      if (queueErrorBox) queueErrorBox.hidden = false;
    }

    function clearQueueError() {
      if (queueErrorBox) queueErrorBox.hidden = true;
    }

    function renderPlan() {
      if (!planList) return;
      planList.textContent = '';
      for (const step of FOURTEEN_DAY_PLAN) {
        const li = document.createElement('li');
        li.className = 'social-queue-item';
        const strong = document.createElement('strong');
        strong.textContent = `${step.days} — ${step.title}`;
        const p = document.createElement('p');
        p.textContent = step.goal;
        li.appendChild(strong);
        li.appendChild(p);
        planList.appendChild(li);
      }
    }

    function updateSummary(counts) {
      const mapping = [
        ['[data-count-novo]', counts.novo],
        ['[data-count-qualificado]', counts.qualificado],
        ['[data-count-piloto]', counts.piloto],
        ['[data-count-proposta]', counts.proposta]
      ];
      for (const [selector, value] of mapping) {
        const el = document.querySelector(selector);
        if (el) el.textContent = String(value);
      }
    }

    function syncChecklistPanel(lead) {
      if (!lead) {
        if (checklistTarget) {
          checklistTarget.textContent =
            'Lead selecionado: nenhum (selecione um item na fila acima)';
        }
        if (checklistProgress) {
          checklistProgress.textContent = '0 de 6 critérios concluídos.';
        }
        return;
      }
      if (checklistTarget) {
        checklistTarget.textContent = `Lead selecionado: ${lead.synthetic_ref} (${LEAD_STATUS_LABELS[lead.status] || lead.status})`;
      }
      if (checklistProgress) {
        checklistProgress.textContent = `${lead.pilot_checklist_completed} de ${lead.pilot_checklist_total} critérios concluídos${lead.pilot_ready ? ' — Pronto para proposta manual.' : '.'}`;
      }
      for (const key of PILOT_CHECKLIST_KEYS) {
        const box = document.querySelector(`[data-checklist-key="${key}"]`);
        if (box) {
          box.checked = Boolean(lead.pilot_checklist && lead.pilot_checklist[key]);
        }
      }
    }

    function renderQueue(leads) {
      currentLeads = leads;
      if (!queueList) return;
      queueList.textContent = '';
      if (queueEmptyBox) {
        queueEmptyBox.hidden = leads.length > 0;
      }

      for (const lead of leads) {
        const li = document.createElement('li');
        li.className = 'social-queue-item';

        const header = document.createElement('strong');
        header.textContent = `${lead.synthetic_ref} · ${LEAD_STATUS_LABELS[lead.status] || lead.status}`;
        li.appendChild(header);

        const meta = document.createElement('p');
        meta.textContent =
          `Origem: ${LEAD_SOURCES[lead.source] || lead.source} · ` +
          `Interesse: ${LEAD_INTERESTS[lead.interest] || lead.interest} · ` +
          `Faixa: ${BUDGET_BANDS[lead.budget_band] || lead.budget_band} · ` +
          `Janela: ${lead.date_window}`;
        li.appendChild(meta);

        const consentInfo = document.createElement('p');
        consentInfo.textContent =
          `Consentimento explícito: ${lead.consent_flag ? 'Confirmado' : 'Pendente'} · ` +
          `Checklist piloto: ${lead.pilot_checklist_completed}/${lead.pilot_checklist_total}`;
        li.appendChild(consentInfo);

        if (lead.possible_duplicate_ids && lead.possible_duplicate_ids.length > 0) {
          const dupNote = document.createElement('p');
          dupNote.textContent = `Atenção: ${lead.possible_duplicate_ids.length} possível(is) registro(s) relacionado(s) com mesma referência e interesse.`;
          li.appendChild(dupNote);
        }

        if (lead.notes) {
          const notesEl = document.createElement('p');
          notesEl.textContent = `Notas: ${lead.notes}`;
          li.appendChild(notesEl);
        }

        const actions = document.createElement('div');
        actions.className = 'panel-form-actions';

        if (!lead.consent_flag && lead.status === 'novo') {
          const btnConsent = document.createElement('button');
          btnConsent.type = 'button';
          btnConsent.className = 'btn';
          btnConsent.textContent = 'Registrar consentimento';
          btnConsent.addEventListener('click', () => handleConsent(lead.lead_id, true));
          actions.appendChild(btnConsent);
        }

        if (lead.next_allowed_status) {
          const btnNext = document.createElement('button');
          btnNext.type = 'button';
          btnNext.className = 'btn btn-primary';
          btnNext.textContent = `Avançar para ${LEAD_STATUS_LABELS[lead.next_allowed_status] || lead.next_allowed_status}`;
          btnNext.addEventListener('click', () =>
            handleTransition(lead.lead_id, lead.next_allowed_status)
          );
          actions.appendChild(btnNext);
        }

        const btnChecklist = document.createElement('button');
        btnChecklist.type = 'button';
        btnChecklist.className = 'btn';
        btnChecklist.textContent = 'Abrir checklist piloto';
        btnChecklist.addEventListener('click', () => {
          selectedLeadId = lead.lead_id;
          syncChecklistPanel(lead);
        });
        actions.appendChild(btnChecklist);

        li.appendChild(actions);
        queueList.appendChild(li);
      }

      if (selectedLeadId) {
        const found = leads.find((item) => item.lead_id === selectedLeadId);
        if (found) syncChecklistPanel(found);
      } else if (leads.length > 0) {
        selectedLeadId = leads[0].lead_id;
        syncChecklistPanel(leads[0]);
      }
    }

    async function refreshQueue() {
      clearQueueError();
      const filters = {
        status: statusFilter ? statusFilter.value : 'all',
        source: sourceFilter ? sourceFilter.value : 'all'
      };
      try {
        const res = isApiMode()
          ? await apiClient.listQueue(filters)
          : localStore.listQueue(filters);
        updateSummary(res.counts);
        renderQueue(res.leads);
      } catch (err) {
        showQueueError(err.message || 'Falha ao carregar fila inbound.');
      }
    }

    async function handleTransition(leadId, targetStatus) {
      clearQueueError();
      try {
        if (isApiMode()) {
          await apiClient.transitionStatus(leadId, targetStatus);
        } else {
          localStore.transitionStatus(leadId, targetStatus);
        }
        await refreshQueue();
      } catch (err) {
        showQueueError(err.message || 'Falha ao avançar etapa do lead.');
      }
    }

    async function handleConsent(leadId, consentFlag) {
      clearQueueError();
      try {
        if (isApiMode()) {
          await apiClient.updateConsent(leadId, consentFlag);
        } else {
          localStore.updateConsent(leadId, consentFlag);
        }
        await refreshQueue();
      } catch (err) {
        showQueueError(err.message || 'Falha ao atualizar consentimento.');
      }
    }

    function readFormPayload() {
      return {
        synthetic_ref: document.getElementById('lead-synthetic-ref').value,
        source: document.getElementById('lead-source').value,
        interest: document.getElementById('lead-interest').value,
        budget_band: document.getElementById('lead-budget-band').value,
        date_window: document.getElementById('lead-date-window').value,
        consent_flag: document.getElementById('lead-consent-flag').checked,
        notes: document.getElementById('lead-notes').value
      };
    }

    if (btnCheckDup) {
      btnCheckDup.addEventListener('click', async () => {
        const payload = readFormPayload();
        try {
          const check = isApiMode()
            ? await apiClient.checkDuplicate({
                synthetic_ref: payload.synthetic_ref,
                interest: payload.interest,
                date_window: payload.date_window
              })
            : localStore.checkDuplicate(payload);
          if (check.is_exact_duplicate) {
            showFormError(
              `Duplicidade exata detectada (registro existente: ${check.exact_match_id}).`
            );
          } else if (check.possible_duplicate_ids.length > 0) {
            showFormStatus(
              `Nenhuma duplicidade exata, mas há ${check.possible_duplicate_ids.length} registro(s) relacionado(s) com a mesma referência e interesse.`
            );
          } else {
            showFormStatus('Nenhuma duplicidade encontrada para esta referência sintética.');
          }
        } catch (err) {
          showFormError(err.message || 'Erro ao verificar duplicidade.');
        }
      });
    }

    form.addEventListener('submit', async (ev) => {
      ev.preventDefault();
      const payload = readFormPayload();
      const err = validateLeadInput(payload);
      if (err) {
        showFormError(err);
        return;
      }
      try {
        const created = isApiMode()
          ? await apiClient.createLead(payload)
          : localStore.createLead(payload);
        selectedLeadId = created.lead_id;
        form.reset();
        showFormStatus(
          `Lead sintético ${created.synthetic_ref} registrado na etapa "Novo".`
        );
        await refreshQueue();
      } catch (submitErr) {
        showFormError(submitErr.message || 'Falha ao registrar lead sintético.');
      }
    });

    if (btnSaveChecklist) {
      btnSaveChecklist.addEventListener('click', async () => {
        if (!selectedLeadId) {
          showQueueError('Selecione um lead na fila antes de salvar o checklist.');
          return;
        }
        const checklist = defaultChecklist();
        for (const key of PILOT_CHECKLIST_KEYS) {
          const box = document.querySelector(`[data-checklist-key="${key}"]`);
          checklist[key] = Boolean(box && box.checked);
        }
        try {
          const updated = isApiMode()
            ? await apiClient.updatePilotChecklist(selectedLeadId, checklist)
            : localStore.updatePilotChecklist(selectedLeadId, checklist);
          syncChecklistPanel(updated);
          await refreshQueue();
        } catch (err) {
          showQueueError(err.message || 'Falha ao salvar checklist do piloto.');
        }
      });
    }

    if (modeSelect) {
      modeSelect.addEventListener('change', () => {
        if (modeStatus) {
          modeStatus.textContent = isApiMode()
            ? 'Modo API local ativo (127.0.0.1:8080, sessão autenticada Tenório).'
            : 'Modo local offline ativo com registros sintéticos. Nenhum envio externo será realizado.';
        }
        refreshQueue();
      });
    }

    if (statusFilter) statusFilter.addEventListener('change', refreshQueue);
    if (sourceFilter) sourceFilter.addEventListener('change', refreshQueue);
    if (btnRefresh) btnRefresh.addEventListener('click', refreshQueue);

    renderPlan();
    refreshQueue();
  }

  return {
    DEFAULT_API_BASE_URL,
    LEAD_SOURCES,
    LEAD_INTERESTS,
    BUDGET_BANDS,
    LEAD_STATUSES,
    LEAD_STATUS_LABELS,
    PILOT_CHECKLIST_KEYS,
    FOURTEEN_DAY_PLAN,
    defaultChecklist,
    countChecklistCompleted,
    rejectLiteralContactData,
    validateLeadInput,
    computeNormalizedDedupKey,
    nextAllowedStatus,
    canTransitionStatus,
    detectDuplicates,
    buildInitialSyntheticLeads,
    createInboundLeadStore,
    createInboundApiClient,
    initInboundPilotPage
  };
});
