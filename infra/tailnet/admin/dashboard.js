/*
[PT-BR]: Lógica client-side do painel administrativo exclusivo da tailnet em /admin/ (Svitanok, Mistse, Svitlo e Hedla) com estados explícitos, mapeamento puro, tratamento de erro 409 e zero chamadas de IA.
[EN-GB]: Client-side logic for the tailnet-only /admin/ dashboard (Svitanok, Mistse, Svitlo, and Hedla) with explicit states, pure mapping helpers, 409 error handling, and zero AI calls.
[AI-CTX]:
@llm-context: Admin-only dashboard module at infra/tailnet/admin/dashboard.js served at /admin/dashboard.js with dual browser/CommonJS export for Node.js acceptance tests.
@llm-invariant: Zero innerHTML, zero window.location.href mutation, zero AI calls, zero payments, and integer-cent formatting for Hedla monetary values.
@llm-workflow: Connects infra/tailnet/admin/index.html (/admin/) to existing local Rust + PostgreSQL endpoints (/health, /api/v1/jobs, /api/v1/booking/*, /api/v1/study/queue, /api/v1/study/cards/{card_id}/reviews, /api/v1/finance/accounts, /api/v1/finance/categories, /api/v1/finance/transactions, /api/v1/finance/reports/monthly).
*/

(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  }
  if (typeof window !== 'undefined' && typeof document !== 'undefined') {
    root.TenorioDashboard = api;
    if (document.readyState === 'loading') {
      document.addEventListener('DOMContentLoaded', () => api.initDashboardPage(document));
    } else {
      api.initDashboardPage(document);
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  const JOB_STATES = [
    'scheduled',
    'photographed',
    'selection_sent',
    'client_chose',
    'delivered',
    'cancelled'
  ];

  const JOB_STATE_LABELS = {
    scheduled: 'Agendado',
    photographed: 'Fotografado',
    selection_sent: 'Seleção enviada',
    client_chose: 'Cliente escolheu',
    delivered: 'Entregue',
    cancelled: 'Cancelado'
  };

  const NEXT_LINEAR_STATE = {
    scheduled: 'photographed',
    photographed: 'selection_sent',
    selection_sent: 'client_chose',
    client_chose: 'delivered'
  };

  function normalizeBaseUrl(baseUrl) {
    return String(baseUrl || '').trim().replace(/\/+$/, '');
  }

  function todayIsoDate() {
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    return `${y}-${m}-${d}`;
  }

  function currentIsoMonth() {
    return todayIsoDate().slice(0, 7);
  }

  function formatCentsBrl(cents) {
    const value = Math.trunc(Number(cents) || 0);
    const negative = value < 0;
    const abs = Math.abs(value);
    const reais = Math.floor(abs / 100);
    const centavos = String(abs % 100).padStart(2, '0');
    const reaisStr = String(reais).replace(/\B(?=(\d{3})+(?!\d))/g, '.');
    return `${negative ? '-R$' : 'R$'} ${reaisStr},${centavos}`;
  }

  function formatTimestamp(isoString) {
    if (!isoString) {
      return '—';
    }
    const text = String(isoString);
    return text.replace('T', ' ').replace(/:\d{2}(?:\.\d+)?Z$/, ' UTC').replace(/Z$/, ' UTC');
  }

  function filterJobsByState(jobs, selectedState) {
    const list = Array.isArray(jobs) ? jobs : [];
    const target = String(selectedState || 'all').trim();
    if (!target || target === 'all') {
      return list.slice();
    }
    return list.filter((job) => job && job.state === target);
  }

  function groupJobsByState(jobs) {
    const list = Array.isArray(jobs) ? jobs : [];
    const counts = {};
    const groups = {};
    for (const state of JOB_STATES) {
      counts[state] = 0;
      groups[state] = [];
    }
    for (const job of list) {
      if (!job || !Object.prototype.hasOwnProperty.call(groups, job.state)) {
        continue;
      }
      groups[job.state].push(job);
      counts[job.state] += 1;
    }
    return { counts, groups };
  }

  function mapReservationsWithResources(reservations, resources) {
    const resList = Array.isArray(reservations) ? reservations : [];
    const resourceMap = new Map();
    if (Array.isArray(resources)) {
      for (const r of resources) {
        if (r && r.resource_id) {
          resourceMap.set(r.resource_id, r);
        }
      }
    }
    return resList.map((reservation) => {
      const match = resourceMap.get(reservation.resource_id);
      return {
        ...reservation,
        resource_name: match ? match.name : reservation.resource_id,
        resource_kind: match ? match.resource_kind : 'unknown'
      };
    });
  }

  function isFinanceReportEmpty(report) {
    if (!report) {
      return true;
    }
    const totalsZero =
      (Number(report.total_income_cents) || 0) === 0 &&
      (Number(report.total_expense_cents) || 0) === 0 &&
      (Number(report.net_cents) || 0) === 0 &&
      (Number(report.total_budget_limit_cents) || 0) === 0 &&
      (Number(report.total_budget_spent_cents) || 0) === 0 &&
      (Number(report.total_budget_remaining_cents) || 0) === 0;
    const noCategories = !Array.isArray(report.by_category) || report.by_category.length === 0;
    const noAccounts = !Array.isArray(report.by_account) || report.by_account.length === 0;
    return totalsZero && noCategories && noAccounts;
  }

  function formatTransitionError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    const detail = err && err.message ? err.message : 'Erro desconhecido ao atualizar estado.';
    if (status === 409) {
      return `Transição inválida (HTTP 409): ${detail}`;
    }
    if (status !== null) {
      return `Erro ao atualizar trabalho (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  /*
  [PT-BR]: Helpers puros de conversão de data/hora, montagem de payloads e formatação de erros 404/409 para escrita no Svitanok e Mistse.
  [EN-GB]: Pure helpers for timestamp conversion, payload building, and 404/409 error formatting for Svitanok and Mistse writes.
  [AI-CTX]:
  @llm-context: Pure validation and error-formatting helpers in assets/js/dashboard.js.
  @llm-invariant: Uses synthetic identifiers only, validates start_at < end_at, and surfaces HTTP 404/409 clearly without hiding loaded data.
  @llm-workflow: Tested directly by scripts/test-dashboard.mjs via CommonJS export.
  */
  function toUtcIsoTimestamp(rawValue) {
    const text = String(rawValue || '').trim();
    if (!text) {
      return '';
    }
    const localMatch = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2})(?::(\d{2}))?$/.exec(text);
    const normalized = localMatch
      ? `${localMatch[1]}T${localMatch[2]}:${localMatch[3] || '00'}Z`
      : text;
    const parsed = new Date(normalized);
    if (Number.isNaN(parsed.getTime())) {
      return '';
    }
    return parsed.toISOString();
  }

  function buildDefaultFutureDateTimes(nowMs) {
    const refMs = typeof nowMs === 'number' && Number.isFinite(nowMs) ? nowMs : Date.now();
    const hourMs = 60 * 60 * 1000;
    const startMs = Math.ceil(refMs / hourMs) * hourMs + hourMs;
    const endMs = startMs + 2 * hourMs;
    const toLocalInputValue = (ms) => new Date(ms).toISOString().slice(0, 16);
    const start = toLocalInputValue(startMs);
    const end = toLocalInputValue(endMs);
    return {
      scheduledAt: start,
      startAt: start,
      endAt: end
    };
  }

  function buildCreateJobPayload(fields, nowMs) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const jobCode = String(src.job_code || '').trim();
    const title = String(src.title || '').trim();
    const scheduledAt = toUtcIsoTimestamp(src.scheduled_at);

    if (!jobCode) {
      return { error: 'Informe o código sintético do trabalho (ex.: syn-job-004).' };
    }
    if (!title) {
      return { error: 'Informe o título do trabalho sintético.' };
    }
    if (!scheduledAt) {
      return { error: 'Informe uma data e hora válidas para o agendamento.' };
    }
    const refMs = typeof nowMs === 'number' && Number.isFinite(nowMs) ? nowMs : Date.now();
    if (Date.parse(scheduledAt) <= refMs) {
      return { error: 'A data e hora agendada do trabalho deve estar no futuro.' };
    }

    const payload = {
      job_code: jobCode,
      title,
      scheduled_at: scheduledAt
    };
    const reservationId = String(src.reservation_id || '').trim();
    if (reservationId) {
      payload.reservation_id = reservationId;
    }
    const galleryId = String(src.gallery_id || '').trim();
    if (galleryId) {
      payload.gallery_id = galleryId;
    }
    const notes = String(src.notes || '').trim();
    if (notes) {
      payload.notes = notes;
    }
    return { payload };
  }

  function buildCreateReservationPayload(fields, nowMs) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const resourceId = String(src.resource_id || '').trim();
    const holderId = String(src.holder_id || '').trim();
    const title = String(src.title || '').trim();
    const startAt = toUtcIsoTimestamp(src.start_at);
    const endAt = toUtcIsoTimestamp(src.end_at);

    if (!resourceId) {
      return { error: 'Selecione um recurso disponível no Mistse.' };
    }
    if (!holderId) {
      return { error: 'Informe um identificador sintético (ex.: syn-holder-01).' };
    }
    if (!title) {
      return { error: 'Informe o título da reserva sintética.' };
    }
    if (!startAt || !endAt) {
      return { error: 'Informe datas e horas válidas para início e fim.' };
    }
    const refMs = typeof nowMs === 'number' && Number.isFinite(nowMs) ? nowMs : Date.now();
    if (Date.parse(startAt) <= refMs) {
      return { error: 'O horário de início da reserva deve estar no futuro.' };
    }
    if (Date.parse(startAt) >= Date.parse(endAt)) {
      return { error: 'O horário de início deve ser anterior ao horário de fim.' };
    }

    const payload = {
      resource_id: resourceId,
      holder_id: holderId,
      title,
      start_at: startAt,
      end_at: endAt
    };
    const notes = String(src.notes || '').trim();
    if (notes) {
      payload.notes = notes;
    }
    return { payload };
  }

  function formatJobActionError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    const detail = err && err.message ? err.message : 'Erro desconhecido ao criar trabalho.';
    if (status === 404) {
      return `Referência não encontrada (HTTP 404): ${detail}`;
    }
    if (status === 409) {
      return `Conflito ao criar trabalho (HTTP 409): ${detail}`;
    }
    if (status === 400) {
      return `Dados inválidos (HTTP 400): ${detail}`;
    }
    if (status !== null) {
      return `Erro ao criar trabalho (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  function formatBookingActionError(err, action) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    const isCancel = action === 'cancel';
    const fallback = isCancel
      ? 'Erro desconhecido ao cancelar reserva.'
      : 'Erro desconhecido ao criar reserva.';
    const detail = err && err.message ? err.message : fallback;

    if (status === 409) {
      return isCancel
        ? `Reserva já cancelada ou conflito de estado (HTTP 409): ${detail}`
        : `Conflito de horário na reserva (HTTP 409): ${detail}`;
    }
    if (status === 404) {
      return `Recurso ou reserva não encontrado (HTTP 404): ${detail}`;
    }
    if (status === 400) {
      return `Dados inválidos (HTTP 400): ${detail}`;
    }
    if (status !== null) {
      return isCancel
        ? `Erro ao cancelar reserva (HTTP ${status}): ${detail}`
        : `Erro ao criar reserva (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  /*
  [PT-BR]: Helpers puros de montagem de payload e formatação de sucesso/erro para registro de revisões de cartões no Svitlo.
  [EN-GB]: Pure helpers for building Svitlo study-card review payloads and formatting inline success/error feedback.
  [AI-CTX]:
  @llm-context: Svitlo review contract helpers in assets/js/dashboard.js matching backend/src/study/models.rs (correct/incorrect).
  @llm-invariant: Validates outcome and optional YYYY-MM-DD reviewed_on date; surfaces HTTP status errors inline without hiding loaded queue cards.
  @llm-workflow: Tested directly by scripts/test-dashboard.mjs via CommonJS export.
  */
  const STUDY_REVIEW_OUTCOMES = ['correct', 'incorrect'];

  const STUDY_REVIEW_OUTCOME_LABELS = {
    correct: 'Acertou',
    incorrect: 'Errou'
  };

  function buildStudyReviewPayload(fields) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const outcome = String(src.outcome || '').trim();
    if (!STUDY_REVIEW_OUTCOMES.includes(outcome)) {
      return { error: 'Avaliação inválida. Escolha Acertou ou Errou.' };
    }
    const payload = { outcome };
    const reviewedOn = String(src.reviewed_on || '').trim();
    if (reviewedOn) {
      if (!/^\d{4}-\d{2}-\d{2}$/.test(reviewedOn)) {
        return { error: 'Data de revisão inválida. Use o formato AAAA-MM-DD.' };
      }
      payload.reviewed_on = reviewedOn;
    }
    return { payload };
  }

  function formatPluralPtBr(count, singular, plural) {
    const n = Number(count) || 0;
    return `${n} ${n === 1 ? singular : plural}`;
  }

  function formatStudyReviewSuccess(response, cardFront) {
    const review = response && response.review ? response.review : null;
    const card = response && response.card ? response.card : null;
    const outcome = review && review.outcome ? String(review.outcome) : '';
    const outcomeLabel = STUDY_REVIEW_OUTCOME_LABELS[outcome] || outcome || 'Revisão';
    const nextIntervalDays =
      review && typeof review.next_interval_days === 'number'
        ? review.next_interval_days
        : card && typeof card.last_interval_days === 'number'
          ? card.last_interval_days
          : null;
    const nextDueOn =
      review && review.next_due_on
        ? String(review.next_due_on)
        : card && card.due_on
          ? String(card.due_on)
          : '';
    const front = String(cardFront || (card && card.front) || '').trim();
    const target = front ? ` para "${front}"` : '';
    const intervalText =
      nextIntervalDays !== null ? formatPluralPtBr(nextIntervalDays, 'dia', 'dias') : '—';
    const dueText = nextDueOn || '—';
    return `Revisão registrada (${outcomeLabel})${target}: próximo intervalo ${intervalText}, próximo vencimento ${dueText}.`;
  }

  function formatStudyReviewError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    const detail = err && err.message ? err.message : 'Erro desconhecido ao registrar revisão.';
    if (status === 404) {
      return `Cartão não encontrado (HTTP 404): ${detail}`;
    }
    if (status === 400) {
      return `Dados de revisão inválidos (HTTP 400): ${detail}`;
    }
    if (status === 409) {
      return `Conflito ao registrar revisão (HTTP 409): ${detail}`;
    }
    if (status !== null) {
      return `Erro ao registrar revisão (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  /*
  [PT-BR]: Constantes e helpers puros do Hedla (conversão BRL para centavos inteiros sem ponto flutuante, filtro de categorias e validação de transações sintéticas).
  [EN-GB]: Pure Hedla constants and helpers (BRL-to-integer-cent conversion without floating-point math, category filtering, and synthetic transaction validation).
  [AI-CTX]:
  @llm-context: Pure Hedla quick-transaction helpers in assets/js/dashboard.js.
  @llm-invariant: Uses strictly string parsing and integer arithmetic for money; never uses floating-point math and never submits real payments.
  @llm-workflow: Tested directly by scripts/test-dashboard.mjs via CommonJS export.
  */
  const FINANCE_CATEGORY_KINDS = ['expense', 'income'];

  const FINANCE_CATEGORY_KIND_LABELS = {
    expense: 'Despesa',
    income: 'Receita'
  };

  /*
  [PT-BR]: Auxiliares puros para criação mínima de contas e categorias sintéticas do Hedla (sem valores monetários e sem chamadas de IA).
  [EN-GB]: Pure helpers for minimal Hedla synthetic account and category creation (no monetary fields and zero AI calls).
  [AI-CTX]:
  @llm-context: Pure Hedla setup helpers in assets/js/dashboard.js matching backend AccountType and CategoryKind contracts.
  @llm-invariant: Synthetic local identifiers only; zero innerHTML, zero floating-point math, zero AI calls.
  @llm-workflow: Tested directly by scripts/test-dashboard.mjs via CommonJS export.
  */
  const FINANCE_ACCOUNT_TYPES = ['checking', 'savings', 'cash', 'credit', 'other'];

  const FINANCE_ACCOUNT_TYPE_LABELS = {
    checking: 'Conta corrente',
    savings: 'Poupança',
    cash: 'Dinheiro',
    credit: 'Crédito',
    other: 'Outra'
  };

  function buildCreateAccountPayload(fields) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const name = String(src.name || '').trim();
    const accountType = String(src.account_type || '').trim();

    if (!name) {
      return { error: 'Informe o nome sintético da conta.' };
    }
    if (!FINANCE_ACCOUNT_TYPES.includes(accountType)) {
      return { error: 'Selecione um tipo de conta válido.' };
    }
    return {
      payload: {
        name,
        account_type: accountType
      }
    };
  }

  function buildCreateCategoryPayload(fields) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const name = String(src.name || '').trim();
    const kind = String(src.kind || '').trim();

    if (!name) {
      return { error: 'Informe o nome sintético da categoria.' };
    }
    if (!FINANCE_CATEGORY_KINDS.includes(kind)) {
      return { error: 'Selecione um tipo de categoria válido (despesa ou receita).' };
    }
    return {
      payload: {
        name,
        kind
      }
    };
  }

  function formatFinanceAccountSuccess(createdAccount) {
    const acc = createdAccount && typeof createdAccount === 'object' ? createdAccount : {};
    const name = acc.name ? `"${acc.name}"` : 'sintética';
    const typeLabel = FINANCE_ACCOUNT_TYPE_LABELS[acc.account_type] || acc.account_type || '';
    const typePart = typeLabel ? ` (${typeLabel})` : '';
    return `Conta ${name}${typePart} criada com sucesso.`;
  }

  function formatFinanceCategorySuccess(createdCategory) {
    const cat = createdCategory && typeof createdCategory === 'object' ? createdCategory : {};
    const name = cat.name ? `"${cat.name}"` : 'sintética';
    const kindLabel = FINANCE_CATEGORY_KIND_LABELS[cat.kind] || cat.kind || '';
    const kindPart = kindLabel ? ` (${kindLabel})` : '';
    return `Categoria ${name}${kindPart} criada com sucesso.`;
  }

  const MAX_FINANCE_AMOUNT_CENTS = 100000000000;

  const FINANCE_RECONCILIATION_STATES = ['pending', 'cleared', 'reconciled'];

  const FINANCE_RECONCILIATION_LABELS = {
    pending: 'Pendente',
    cleared: 'Conferido',
    reconciled: 'Conciliado'
  };

  function verifyAccountLedgerConservation(summary) {
    if (!summary || typeof summary !== 'object') {
      return false;
    }
    const fields = [
      summary.month_income_cents,
      summary.month_expense_cents,
      summary.month_net_cents,
      summary.ending_balance_cents,
      summary.cleared_balance_cents,
      summary.pending_net_cents
    ];
    if (!fields.every((value) => Number.isSafeInteger(value))) {
      return false;
    }
    return (
      summary.month_income_cents - summary.month_expense_cents === summary.month_net_cents &&
      summary.cleared_balance_cents + summary.pending_net_cents === summary.ending_balance_cents
    );
  }

  function formatFinanceSetupError(err, entity) {
    const isCategory = entity === 'category';
    const label = isCategory ? 'categoria' : 'conta';
    const status = err && typeof err.status === 'number' ? err.status : null;
    const detail = err && err.message ? err.message : `Erro desconhecido ao criar ${label}.`;
    if (status === 401) {
      return `Sessão expirada ou não autenticada (HTTP 401): ${detail}`;
    }
    if (status === 403) {
      return `Permissão insuficiente para criar ${label} (HTTP 403): ${detail}`;
    }
    if (status === 400) {
      return `Dados da ${label} inválidos (HTTP 400): ${detail}`;
    }
    if (status === 409) {
      return `Conflito ao criar ${label} (HTTP 409): ${detail}`;
    }
    if (status !== null) {
      return `Erro ao criar ${label} (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  function parseBrlToCents(rawValue) {
    let text = String(rawValue === undefined || rawValue === null ? '' : rawValue).trim();
    if (!text) {
      return { error: 'Informe um valor em BRL (ex.: 125,50).' };
    }
    text = text.replace(/^R\$\s*/i, '').trim();
    if (!text) {
      return { error: 'Informe um valor em BRL (ex.: 125,50).' };
    }
    if (/^[+-]/.test(text)) {
      return { error: 'Informe um valor positivo sem sinal (ex.: 125,50).' };
    }
    if (/[eE]/.test(text)) {
      return { error: 'Valor inválido. Use formato decimal simples (ex.: 125,50).' };
    }

    let reaisDigits = '';
    let centsDigits = '00';
    const commaDecimalMatch = /^(?:(\d+)|(\d{1,3}(?:\.\d{3})+)),(\d{1,2})$/.exec(text);
    const dotDecimalMatch = /^(\d+)\.(\d{1,2})$/.exec(text);
    const thousandsIntMatch = /^(\d{1,3}(?:\.\d{3})+)$/.exec(text);
    const plainIntMatch = /^(\d+)$/.exec(text);

    if (commaDecimalMatch) {
      reaisDigits = (commaDecimalMatch[1] || commaDecimalMatch[2]).replace(/\./g, '');
      centsDigits = commaDecimalMatch[3].padEnd(2, '0');
    } else if (dotDecimalMatch) {
      reaisDigits = dotDecimalMatch[1];
      centsDigits = dotDecimalMatch[2].padEnd(2, '0');
    } else if (thousandsIntMatch) {
      reaisDigits = thousandsIntMatch[1].replace(/\./g, '');
    } else if (plainIntMatch) {
      reaisDigits = plainIntMatch[1];
    } else {
      return { error: 'Valor inválido. Use até 2 casas decimais (ex.: 125,50 ou 1.250,00).' };
    }

    const normalizedReais = reaisDigits.replace(/^0+/, '') || '0';
    const maxSafeStr = String(Number.MAX_SAFE_INTEGER);
    const combinedStr = normalizedReais === '0'
      ? String(parseInt(centsDigits, 10))
      : `${normalizedReais}${centsDigits}`;

    if (
      combinedStr.length > maxSafeStr.length ||
      (combinedStr.length === maxSafeStr.length && combinedStr > maxSafeStr)
    ) {
      return { error: 'Valor excede o limite máximo seguro em centavos inteiros.' };
    }

    const cents = parseInt(combinedStr, 10);
    if (!Number.isSafeInteger(cents) || cents <= 0) {
      return { error: 'O valor do lançamento deve ser maior que zero.' };
    }
    if (cents > MAX_FINANCE_AMOUNT_CENTS) {
      return { error: 'Valor excede o limite máximo permitido em centavos inteiros.' };
    }
    return { cents };
  }

  function isValidIsoDateString(rawDate) {
    const text = String(rawDate || '').trim();
    const match = /^(\d{4})-(\d{2})-(\d{2})$/.exec(text);
    if (!match) {
      return false;
    }
    const year = parseInt(match[1], 10);
    const month = parseInt(match[2], 10);
    const day = parseInt(match[3], 10);
    if (month < 1 || month > 12 || day < 1 || day > 31) {
      return false;
    }
    const probe = new Date(Date.UTC(year, month - 1, day));
    return (
      probe.getUTCFullYear() === year &&
      probe.getUTCMonth() === month - 1 &&
      probe.getUTCDate() === day
    );
  }

  function filterCategoriesByKind(categories, kind) {
    const list = Array.isArray(categories) ? categories : [];
    const target = String(kind || '').trim();
    if (!target) {
      return [];
    }
    return list.filter((cat) => cat && cat.kind === target);
  }

  function buildCreateTransactionPayload(fields) {
    const src = fields && typeof fields === 'object' ? fields : {};
    const accountId = String(src.account_id || '').trim();
    const categoryId = String(src.category_id || '').trim();
    const occurredOn = String(src.occurred_on || '').trim();
    const description = String(src.description || '').trim();

    if (!accountId) {
      return { error: 'Selecione uma conta do Hedla.' };
    }
    if (!categoryId) {
      return { error: 'Selecione uma categoria do Hedla.' };
    }
    const parsedAmount = parseBrlToCents(src.amount);
    if (parsedAmount.error) {
      return { error: parsedAmount.error };
    }
    if (!isValidIsoDateString(occurredOn)) {
      return { error: 'Informe uma data válida no formato AAAA-MM-DD.' };
    }

    const payload = {
      account_id: accountId,
      category_id: categoryId,
      amount_cents: parsedAmount.cents,
      occurred_on: occurredOn
    };
    if (description) {
      payload.description = description;
    }
    return { payload };
  }

  function formatFinanceActionSuccess(createdTx, accountName, categoryName) {
    const tx = createdTx && typeof createdTx === 'object' ? createdTx : {};
    const kind = tx.category_kind === 'income' ? 'income' : 'expense';
    const kindLabel = FINANCE_CATEGORY_KIND_LABELS[kind];
    const amountText = formatCentsBrl(tx.amount_cents || 0);
    const catPart = categoryName ? ` em "${categoryName}"` : '';
    const accPart = accountName ? ` (${accountName})` : '';
    const datePart = tx.occurred_on ? ` em ${tx.occurred_on}` : '';
    return `${kindLabel} de ${amountText} registrada${catPart}${accPart}${datePart}.`;
  }

  function formatFinanceActionError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    const detail = err && err.message ? err.message : 'Erro desconhecido ao registrar lançamento.';
    if (status === 401) {
      return `Sessão expirada ou não autenticada (HTTP 401): ${detail}`;
    }
    if (status === 403) {
      return `Permissão insuficiente para registrar lançamento (HTTP 403): ${detail}`;
    }
    if (status === 400) {
      return `Dados do lançamento inválidos (HTTP 400): ${detail}`;
    }
    if (status === 404) {
      return `Conta ou categoria não encontrada (HTTP 404): ${detail}`;
    }
    if (status === 409) {
      return `Conflito ao registrar lançamento (HTTP 409): ${detail}`;
    }
    if (status !== null) {
      return `Erro ao registrar lançamento (HTTP ${status}): ${detail}`;
    }
    return detail;
  }

  function createDashboardApiClient(baseUrl, fetchImpl) {
    const cleanBase = normalizeBaseUrl(baseUrl);
    const doFetch = fetchImpl || (typeof fetch === 'function' ? fetch.bind(globalThis) : null);

    async function requestJson(path, options) {
      if (!doFetch) {
        throw new Error('Cliente HTTP indisponível neste ambiente.');
      }
      if (!cleanBase) {
        throw new Error('Informe a URL da API local (ex.: http://127.0.0.1:8080).');
      }
      const method = String((options && options.method) || 'GET').toUpperCase();
      const baseHeaders = { 'content-type': 'application/json' };
      if (method !== 'GET' && method !== 'HEAD') {
        baseHeaders['X-Requested-With'] = 'tenorio-ui';
      }
      const headers = { ...baseHeaders, ...((options && options.headers) || {}) };

      let response;
      try {
        response = await doFetch(`${cleanBase}${path}`, {
          credentials: 'include',
          ...options,
          headers
        });
      } catch (_err) {
        throw new Error('Falha de conexão com o backend local. Verifique se a API está em execução e tente novamente.');
      }

      const text = await response.text();
      let payload = null;
      if (text) {
        try {
          payload = JSON.parse(text);
        } catch (_err) {
          payload = null;
        }
      }

      if (!response.ok) {
        const message = payload && payload.error ? payload.error : `Erro HTTP ${response.status}`;
        const error = new Error(message);
        error.status = response.status;
        throw error;
      }

      return payload;
    }

    function buildQueryString(params) {
      const search = new URLSearchParams();
      if (params && typeof params === 'object') {
        for (const [key, value] of Object.entries(params)) {
          if (value !== undefined && value !== null && String(value).trim() !== '') {
            search.set(key, String(value));
          }
        }
      }
      const qs = search.toString();
      return qs ? `?${qs}` : '';
    }

    return {
      baseUrl: cleanBase,
      checkHealth() {
        return requestJson('/health', { method: 'GET' });
      },
      getMe() {
        return requestJson('/api/v1/auth/me', { method: 'GET' });
      },
      login(username, password) {
        return requestJson('/api/v1/auth/login', {
          method: 'POST',
          body: JSON.stringify({ username: String(username || ''), password: String(password || '') })
        });
      },
      logout() {
        return requestJson('/api/v1/auth/logout', { method: 'POST' });
      },
      listJobs(params) {
        return requestJson(`/api/v1/jobs${buildQueryString(params)}`, { method: 'GET' });
      },
      createJob(payload) {
        return requestJson('/api/v1/jobs', {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      transitionJob(jobId, payload) {
        const encoded = encodeURIComponent(String(jobId || '').trim());
        return requestJson(`/api/v1/jobs/${encoded}/transition`, {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      listResources() {
        return requestJson('/api/v1/booking/resources', { method: 'GET' });
      },
      listReservations(params) {
        return requestJson(`/api/v1/booking/reservations${buildQueryString(params)}`, { method: 'GET' });
      },
      createReservation(payload) {
        return requestJson('/api/v1/booking/reservations', {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      cancelReservation(reservationId) {
        const encoded = encodeURIComponent(String(reservationId || '').trim());
        return requestJson(`/api/v1/booking/reservations/${encoded}/cancel`, {
          method: 'POST'
        });
      },
      getStudyQueue(params) {
        return requestJson(`/api/v1/study/queue${buildQueryString(params)}`, { method: 'GET' });
      },
      recordStudyReview(cardId, payload) {
        const encoded = encodeURIComponent(String(cardId || '').trim());
        return requestJson(`/api/v1/study/cards/${encoded}/reviews`, {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      listFinanceAccounts() {
        return requestJson('/api/v1/finance/accounts', { method: 'GET' });
      },
      createFinanceAccount(payload) {
        return requestJson('/api/v1/finance/accounts', {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      listFinanceCategories() {
        return requestJson('/api/v1/finance/categories', { method: 'GET' });
      },
      createFinanceCategory(payload) {
        return requestJson('/api/v1/finance/categories', {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      listFinanceTransactions(params) {
        return requestJson(`/api/v1/finance/transactions${buildQueryString(params)}`, { method: 'GET' });
      },
      createFinanceTransaction(payload) {
        return requestJson('/api/v1/finance/transactions', {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      updateFinanceTransactionReconciliation(transactionId, payload) {
        const encoded = encodeURIComponent(String(transactionId || '').trim());
        return requestJson(`/api/v1/finance/transactions/${encoded}/reconciliation`, {
          method: 'PATCH',
          body: JSON.stringify(payload)
        });
      },
      reconcileFinanceAccount(accountId, payload) {
        const encoded = encodeURIComponent(String(accountId || '').trim());
        return requestJson(`/api/v1/finance/accounts/${encoded}/reconciliations`, {
          method: 'POST',
          body: JSON.stringify(payload)
        });
      },
      listFinanceAccountReconciliations(accountId) {
        const encoded = encodeURIComponent(String(accountId || '').trim());
        return requestJson(`/api/v1/finance/accounts/${encoded}/reconciliations`, { method: 'GET' });
      },
      getMonthlyFinanceReport(month) {
        return requestJson(`/api/v1/finance/reports/monthly${buildQueryString({ month })}`, { method: 'GET' });
      },
      // Front 1: Read-only shadow endpoints (zero outbound send/write calls).
      getPublicCatalog() {
        return requestJson('/api/publico/catalogo', { method: 'GET' });
      },
      listCatalogAudit() {
        return requestJson('/api/v1/catalogo/auditoria', { method: 'GET' });
      },
      getGallery(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}`, { method: 'GET' });
      },
      listGalleryMedia(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/media`, { method: 'GET' });
      },
      listGalleryDownloads(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/downloads`, { method: 'GET' });
      },
      listGalleryPrintReleases(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/print-releases`, { method: 'GET' });
      },
      listGalleryPublicationApprovals(galleryId) {
        const encoded = encodeURIComponent(String(galleryId || '').trim());
        return requestJson(`/api/v1/galleries/${encoded}/publication-approvals`, { method: 'GET' });
      },
      // Front 2: Read-only WhatsApp shadow inbox endpoints (zero outbound send/write calls).
      listWhatsappConversations(params) {
        return requestJson(`/api/v1/whatsapp/conversations${buildQueryString(params)}`, { method: 'GET' });
      },
      getWhatsappConversation(conversationId) {
        const encoded = encodeURIComponent(String(conversationId || '').trim());
        return requestJson(`/api/v1/whatsapp/conversations/${encoded}`, { method: 'GET' });
      },
      // Front 4: Owner-only integrations vault (AEAD envelope encryption server-side; zero secret values returned).
      listVaultStatus() {
        return requestJson('/api/v1/admin/vault/status', { method: 'GET' });
      },
      upsertVaultSecret(payload, csrfToken) {
        return requestJson('/api/v1/admin/vault/entries', {
          method: 'PUT',
          headers: {
            'X-CSRF-Token': String(csrfToken || '')
          },
          body: JSON.stringify(payload)
        });
      },
      deleteVaultSecret(integration, fieldName, csrfToken) {
        const intEnc = encodeURIComponent(String(integration || '').trim());
        const fldEnc = encodeURIComponent(String(fieldName || '').trim());
        return requestJson(`/api/v1/admin/vault/entries/${intEnc}/${fldEnc}`, {
          method: 'DELETE',
          headers: {
            'X-CSRF-Token': String(csrfToken || '')
          }
        });
      },
      testVaultConnectionReadOnly(integration) {
        return requestJson('/api/v1/admin/vault/test-read-only', {
          method: 'POST',
          body: JSON.stringify({ integration: String(integration || '').trim(), mode: 'read_only' })
        });
      },
      listVaultAudit() {
        return requestJson('/api/v1/admin/vault/audit', { method: 'GET' });
      },
      createInfinitePayTestLink(csrfToken) {
        return requestJson('/api/v1/admin/vault/infinitepay/test-link', {
          method: 'POST',
          headers: {
            'X-CSRF-Token': String(csrfToken || '')
          }
        });
      }
    };
  }

  function createDashboardStore() {
    const state = {
      jobs: {
        status: 'empty',
        errorMessage: '',
        transitionError: '',
        createError: '',
        actionSuccess: '',
        filterState: 'all',
        items: []
      },
      booking: {
        status: 'empty',
        errorMessage: '',
        actionError: '',
        actionSuccess: '',
        date: '',
        resources: [],
        items: []
      },
      study: {
        status: 'empty',
        errorMessage: '',
        actionError: '',
        actionSuccess: '',
        inFlightCardIds: {},
        asOf: '',
        dueCount: 0,
        cards: []
      },
      finance: {
        status: 'empty',
        errorMessage: '',
        actionError: '',
        actionSuccess: '',
        txInFlight: false,
        accountInFlight: false,
        categoryInFlight: false,
        accounts: [],
        categories: [],
        month: '',
        report: null
      }
    };

    return {
      getState() {
        return state;
      },
      setJobsLoading(options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        state.jobs.status = 'loading';
        state.jobs.errorMessage = '';
        state.jobs.transitionError = '';
        state.jobs.createError = '';
        if (!preserveSuccess) {
          state.jobs.actionSuccess = '';
        }
      },
      setJobsError(message) {
        state.jobs.status = 'error';
        state.jobs.errorMessage = String(message || 'Erro ao carregar trabalhos.');
      },
      setJobs(items, options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        const list = Array.isArray(items) ? items : [];
        state.jobs.items = list;
        state.jobs.errorMessage = '';
        state.jobs.transitionError = '';
        state.jobs.createError = '';
        if (!preserveSuccess) {
          state.jobs.actionSuccess = '';
        }
        state.jobs.status = list.length === 0 ? 'empty' : 'ready';
      },
      setJobsFilter(filterState) {
        state.jobs.filterState = String(filterState || 'all');
      },
      setJobTransitionError(message) {
        state.jobs.transitionError = String(message || '');
        if (state.jobs.transitionError) {
          state.jobs.actionSuccess = '';
        }
      },
      setJobCreateError(message) {
        state.jobs.createError = String(message || '');
        if (state.jobs.createError) {
          state.jobs.actionSuccess = '';
        }
      },
      setJobActionSuccess(message) {
        state.jobs.actionSuccess = String(message || '');
        if (state.jobs.actionSuccess) {
          state.jobs.createError = '';
          state.jobs.transitionError = '';
        }
      },
      applyUpdatedJob(updatedJob) {
        if (!updatedJob || !updatedJob.job_id) {
          return;
        }
        state.jobs.items = state.jobs.items.map((item) =>
          item.job_id === updatedJob.job_id ? updatedJob : item
        );
        state.jobs.transitionError = '';
        if (state.jobs.items.length > 0) {
          state.jobs.status = 'ready';
        }
      },
      setBookingLoading(options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        state.booking.status = 'loading';
        state.booking.errorMessage = '';
        state.booking.actionError = '';
        if (!preserveSuccess) {
          state.booking.actionSuccess = '';
        }
      },
      setBookingError(message) {
        state.booking.status = 'error';
        state.booking.errorMessage = String(message || 'Erro ao carregar reservas.');
      },
      setBookingResources(resources) {
        state.booking.resources = Array.isArray(resources) ? resources : [];
      },
      setBooking(items, date, resources, options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        const list = Array.isArray(items) ? items : [];
        state.booking.items = list;
        state.booking.date = String(date || '');
        if (Array.isArray(resources)) {
          state.booking.resources = resources;
        }
        state.booking.errorMessage = '';
        state.booking.actionError = '';
        if (!preserveSuccess) {
          state.booking.actionSuccess = '';
        }
        state.booking.status = list.length === 0 ? 'empty' : 'ready';
      },
      setBookingActionError(message) {
        state.booking.actionError = String(message || '');
        if (state.booking.actionError) {
          state.booking.actionSuccess = '';
        }
      },
      setBookingActionSuccess(message) {
        state.booking.actionSuccess = String(message || '');
        if (state.booking.actionSuccess) {
          state.booking.actionError = '';
        }
      },
      setStudyLoading(options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        state.study.status = 'loading';
        state.study.errorMessage = '';
        state.study.actionError = '';
        if (!preserveSuccess) {
          state.study.actionSuccess = '';
        }
      },
      setStudyError(message) {
        state.study.status = 'error';
        state.study.errorMessage = String(message || 'Erro ao carregar fila de estudo.');
      },
      setStudyQueue(queue, options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        const cards = queue && Array.isArray(queue.cards) ? queue.cards : [];
        state.study.asOf = queue && queue.as_of ? String(queue.as_of) : '';
        state.study.dueCount = queue && typeof queue.due_count === 'number' ? queue.due_count : cards.length;
        state.study.cards = cards;
        state.study.errorMessage = '';
        state.study.actionError = '';
        if (!preserveSuccess) {
          state.study.actionSuccess = '';
        }
        state.study.status = cards.length === 0 ? 'empty' : 'ready';
      },
      setStudyActionError(message) {
        state.study.actionError = String(message || '');
        if (state.study.actionError) {
          state.study.actionSuccess = '';
        }
      },
      setStudyActionSuccess(message) {
        state.study.actionSuccess = String(message || '');
        if (state.study.actionSuccess) {
          state.study.actionError = '';
        }
      },
      setStudyCardInFlight(cardId, isInFlight) {
        const key = String(cardId || '').trim();
        if (!key) {
          return;
        }
        if (isInFlight) {
          state.study.inFlightCardIds[key] = true;
        } else {
          delete state.study.inFlightCardIds[key];
        }
      },
      setFinanceLoading(options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        state.finance.status = 'loading';
        state.finance.errorMessage = '';
        state.finance.actionError = '';
        if (!preserveSuccess) {
          state.finance.actionSuccess = '';
        }
      },
      setFinanceError(message) {
        state.finance.status = 'error';
        state.finance.errorMessage = String(message || 'Erro ao carregar resumo mensal.');
      },
      setFinanceMetadata(accounts, categories) {
        state.finance.accounts = Array.isArray(accounts) ? accounts : [];
        state.finance.categories = Array.isArray(categories) ? categories : [];
      },
      setFinanceReport(report, options) {
        const preserveSuccess = Boolean(options && options.preserveSuccess);
        state.finance.report = report || null;
        state.finance.month = report && report.month ? String(report.month) : '';
        state.finance.errorMessage = '';
        state.finance.actionError = '';
        if (!preserveSuccess) {
          state.finance.actionSuccess = '';
        }
        state.finance.status = isFinanceReportEmpty(report) ? 'empty' : 'ready';
      },
      setFinanceActionError(message) {
        state.finance.actionError = String(message || '');
        if (state.finance.actionError) {
          state.finance.actionSuccess = '';
        }
      },
      setFinanceActionSuccess(message) {
        state.finance.actionSuccess = String(message || '');
        if (state.finance.actionSuccess) {
          state.finance.actionError = '';
        }
      },
      setFinanceTxInFlight(isInFlight) {
        state.finance.txInFlight = Boolean(isInFlight);
      },
      setFinanceAccountInFlight(isInFlight) {
        state.finance.accountInFlight = Boolean(isInFlight);
      },
      setFinanceCategoryInFlight(isInFlight) {
        state.finance.categoryInFlight = Boolean(isInFlight);
      }
    };
  }

  function clearElement(el) {
    while (el.firstChild) {
      el.removeChild(el.firstChild);
    }
  }

  function createMetaRow(doc, label, value) {
    const row = doc.createElement('div');
    row.className = 'dash-meta-row';
    const dt = doc.createElement('dt');
    dt.textContent = label;
    const dd = doc.createElement('dd');
    dd.textContent = value;
    row.appendChild(dt);
    row.appendChild(dd);
    return row;
  }

  function initDashboardPage(doc) {
    const configForm = doc.getElementById('dashboard-config-form');
    if (!configForm) {
      return;
    }

    const store = createDashboardStore();
    const apiBaseInput = doc.getElementById('api-base-url');
    const dateInput = doc.getElementById('dashboard-date');
    const monthInput = doc.getElementById('dashboard-month');
    const healthStatus = doc.getElementById('health-status');

    function getSameOriginBaseUrl() {
      if (apiBaseInput && apiBaseInput.value && apiBaseInput.value.trim()) {
        return normalizeBaseUrl(apiBaseInput.value);
      }
      if (typeof window !== 'undefined' && window.location && window.location.origin && window.location.origin !== 'null') {
        return normalizeBaseUrl(window.location.origin);
      }
      return '';
    }

    const authSection = doc.getElementById('auth-section');
    const tailscaleGuardNotice = doc.getElementById('tailscale-guard-notice');
    const loginForm = doc.getElementById('login-form');
    const loginUsername = doc.getElementById('login-username');
    const loginPassword = doc.getElementById('login-password');
    const loginError = doc.getElementById('login-error');
    const loginErrorText = doc.getElementById('login-error-text');
    const sessionBar = doc.getElementById('session-bar');
    const sessionUserLabel = doc.getElementById('session-user-label');
    const btnLogout = doc.getElementById('btn-logout');
    const dashboardWorkspace = doc.getElementById('dashboard-workspace');
    const loginSection = doc.getElementById('secao-login');

    const sessionState = { authenticated: false, user: null };
    const sensitiveButtons = new Set();
    let clearVaultCsrfHook = null;
    let refreshVaultHook = null;
    let refreshWhatsappHook = null;
    let syncVaultButtonsHook = null;
    let syncActionButtonsHook = null;

    const SENSITIVE_BUTTON_IDS = [
      'btn-vault-test-readonly',
      'btn-create-account',
      'btn-create-category',
      'btn-create-transaction',
      'btn-save-whatsapp-draft'
    ];
    for (const id of SENSITIVE_BUTTON_IDS) {
      const btn = doc.getElementById(id);
      if (btn) sensitiveButtons.add(btn);
    }

    function registerSensitiveButton(btn) {
      if (!btn) return;
      sensitiveButtons.add(btn);
      btn.disabled = !sessionState.authenticated;
    }

    function syncSensitiveButtonsState(authenticated) {
      const disabled = !authenticated;
      sensitiveButtons.forEach((btn) => {
        if (btn) btn.disabled = disabled;
      });
      if (syncActionButtonsHook) syncActionButtonsHook();
      if (syncVaultButtonsHook) syncVaultButtonsHook();
    }

    syncSensitiveButtonsState(false);

    function setAuthUiState(user, message) {
      sessionState.authenticated = Boolean(user);
      sessionState.user = user || null;
      syncSensitiveButtonsState(sessionState.authenticated);
      if (user) {
        if (loginSection) loginSection.hidden = true;
        if (authSection) authSection.hidden = true;
        if (tailscaleGuardNotice) tailscaleGuardNotice.hidden = true;
        if (sessionBar) sessionBar.hidden = false;
        if (dashboardWorkspace) dashboardWorkspace.hidden = false;
        if (sessionUserLabel) {
          sessionUserLabel.textContent = `Sessão ativa: ${user.username} (${formatRoleLabelPtBr(user.role)})`;
        }
        if (btnLogout) btnLogout.hidden = false;
        if (loginError) loginError.hidden = true;
      } else {
        if (clearVaultCsrfHook) clearVaultCsrfHook();
        if (loginSection) loginSection.hidden = false;
        if (authSection) authSection.hidden = false;
        if (tailscaleGuardNotice) tailscaleGuardNotice.hidden = false;
        if (sessionBar) sessionBar.hidden = true;
        if (dashboardWorkspace) dashboardWorkspace.hidden = true;
        if (sessionUserLabel) sessionUserLabel.textContent = '';
        if (btnLogout) btnLogout.hidden = true;
        if (message && loginError && loginErrorText) {
          loginErrorText.textContent = message;
          loginError.hidden = false;
        } else if (loginError) {
          loginError.hidden = true;
        }
      }
    }

    if (loginForm) {
      loginForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const api = createDashboardApiClient(getSameOriginBaseUrl());
        const username = loginUsername ? loginUsername.value.trim() : '';
        const password = loginPassword ? loginPassword.value : '';
        try {
          const data = await api.login(username, password);
          if (loginPassword) loginPassword.value = '';
          const loggedInUser = data && data.user ? data.user : null;
          setAuthUiState(loggedInUser, '');
          if (loggedInUser) {
            await refreshAll();
          }
        } catch (err) {
          setAuthUiState(null, formatFriendlyErrorPtBr(err));
        }
      });
    }

    if (btnLogout) {
      btnLogout.addEventListener('click', async () => {
        const api = createDashboardApiClient(getSameOriginBaseUrl());
        try {
          await api.logout();
        } catch (_err) {
          // Always return UI to logged-out state even if session already expired.
        }
        setAuthUiState(null, '');
      });
    }

    // Check existing session on load and auto-load photography data when authenticated.
    (async () => {
      if (!authSection || !dashboardWorkspace) return;
      const api = createDashboardApiClient(getSameOriginBaseUrl());
      try {
        const data = await api.getMe();
        const activeUser = data && data.user ? data.user : null;
        setAuthUiState(activeUser, '');
        if (activeUser) {
          await refreshAll();
        }
      } catch (_err) {
        setAuthUiState(null, '');
      }
    })();

    const jobsMeta = doc.getElementById('jobs-meta');
    const jobsStateFilter = doc.getElementById('jobs-state-filter');
    const jobsStateCounts = doc.getElementById('jobs-state-counts');
    const jobCreateForm = doc.getElementById('job-create-form');
    const jobCreateCode = doc.getElementById('job-create-code');
    const jobCreateTitle = doc.getElementById('job-create-title');
    const jobCreateScheduledAt = doc.getElementById('job-create-scheduled-at');
    const jobCreateReservationId = doc.getElementById('job-create-reservation-id');
    const jobCreateGalleryId = doc.getElementById('job-create-gallery-id');
    const jobCreateNotes = doc.getElementById('job-create-notes');
    const btnCreateJob = doc.getElementById('btn-create-job');
    const jobsActionSuccess = doc.getElementById('jobs-action-success');
    const jobsActionSuccessText = doc.getElementById('jobs-action-success-text');
    const jobsCreateError = doc.getElementById('jobs-create-error');
    const jobsCreateErrorText = doc.getElementById('jobs-create-error-text');
    const jobsTransitionError = doc.getElementById('jobs-transition-error');
    const jobsTransitionErrorText = doc.getElementById('jobs-transition-error-text');
    const jobsLoading = doc.getElementById('jobs-loading');
    const jobsError = doc.getElementById('jobs-error');
    const jobsErrorText = doc.getElementById('jobs-error-text');
    const jobsEmpty = doc.getElementById('jobs-empty');
    const jobsGroups = doc.getElementById('jobs-groups');
    const btnRefreshJobs = doc.getElementById('btn-refresh-jobs');

    const bookingMeta = doc.getElementById('booking-meta');
    const bookingIncludeCancelled = doc.getElementById('booking-include-cancelled');
    const bookingCreateForm = doc.getElementById('booking-create-form');
    const bookingCreateResourceId = doc.getElementById('booking-create-resource-id');
    const bookingCreateHolderId = doc.getElementById('booking-create-holder-id');
    const bookingCreateTitle = doc.getElementById('booking-create-title');
    const bookingCreateStartAt = doc.getElementById('booking-create-start-at');
    const bookingCreateEndAt = doc.getElementById('booking-create-end-at');
    const bookingCreateNotes = doc.getElementById('booking-create-notes');
    const btnCreateReservation = doc.getElementById('btn-create-reservation');
    const bookingActionSuccess = doc.getElementById('booking-action-success');
    const bookingActionSuccessText = doc.getElementById('booking-action-success-text');
    const bookingActionError = doc.getElementById('booking-action-error');
    const bookingActionErrorText = doc.getElementById('booking-action-error-text');
    const bookingLoading = doc.getElementById('booking-loading');
    const bookingError = doc.getElementById('booking-error');
    const bookingErrorText = doc.getElementById('booking-error-text');
    const bookingEmpty = doc.getElementById('booking-empty');
    const bookingList = doc.getElementById('booking-list');
    const btnRefreshBooking = doc.getElementById('btn-refresh-booking');

    const studyMeta = doc.getElementById('study-meta');
    const studyActionSuccess = doc.getElementById('study-action-success');
    const studyActionSuccessText = doc.getElementById('study-action-success-text');
    const studyActionError = doc.getElementById('study-action-error');
    const studyActionErrorText = doc.getElementById('study-action-error-text');
    const studyLoading = doc.getElementById('study-loading');
    const studyError = doc.getElementById('study-error');
    const studyErrorText = doc.getElementById('study-error-text');
    const studyEmpty = doc.getElementById('study-empty');
    const studyList = doc.getElementById('study-list');
    const btnRefreshStudy = doc.getElementById('btn-refresh-study');

    const financeMeta = doc.getElementById('finance-meta');
    const financeAccountForm = doc.getElementById('finance-account-form');
    const financeAccountName = doc.getElementById('finance-account-name');
    const financeAccountType = doc.getElementById('finance-account-type');
    const btnCreateAccount = doc.getElementById('btn-create-account');
    const financeCategoryForm = doc.getElementById('finance-category-form');
    const financeCategoryName = doc.getElementById('finance-category-name');
    const financeCategoryKind = doc.getElementById('finance-category-kind');
    const btnCreateCategory = doc.getElementById('btn-create-category');
    const financeTxEmpty = doc.getElementById('finance-tx-empty');
    const financeTxForm = doc.getElementById('finance-tx-form');
    const financeTxType = doc.getElementById('finance-tx-type');
    const financeTxAccountId = doc.getElementById('finance-tx-account-id');
    const financeTxCategoryId = doc.getElementById('finance-tx-category-id');
    const financeTxAmount = doc.getElementById('finance-tx-amount');
    const financeTxDate = doc.getElementById('finance-tx-date');
    const financeTxDescription = doc.getElementById('finance-tx-description');
    const btnCreateTransaction = doc.getElementById('btn-create-transaction');
    const financeActionSuccess = doc.getElementById('finance-action-success');
    const financeActionSuccessText = doc.getElementById('finance-action-success-text');
    const financeActionError = doc.getElementById('finance-action-error');
    const financeActionErrorText = doc.getElementById('finance-action-error-text');
    const financeLoading = doc.getElementById('finance-loading');
    const financeError = doc.getElementById('finance-error');
    const financeErrorText = doc.getElementById('finance-error-text');
    const financeEmpty = doc.getElementById('finance-empty');
    const financeContent = doc.getElementById('finance-content');
    const btnRefreshFinance = doc.getElementById('btn-refresh-finance');

    const defaultDate = todayIsoDate();
    if (dateInput && !dateInput.value) {
      dateInput.value = defaultDate;
    }
    if (monthInput && !monthInput.value) {
      monthInput.value = currentIsoMonth();
    }
    const activeDate = (dateInput && dateInput.value) ? dateInput.value : defaultDate;
    if (financeTxDate && !financeTxDate.value) {
      financeTxDate.value = activeDate;
    }
    const defaultFuture = buildDefaultFutureDateTimes();
    if (jobCreateScheduledAt && !jobCreateScheduledAt.value) {
      jobCreateScheduledAt.value = defaultFuture.scheduledAt;
    }
    if (bookingCreateStartAt && !bookingCreateStartAt.value) {
      bookingCreateStartAt.value = defaultFuture.startAt;
    }
    if (bookingCreateEndAt && !bookingCreateEndAt.value) {
      bookingCreateEndAt.value = defaultFuture.endAt;
    }

    const galShadowInputForSync = doc.getElementById('gallery-shadow-id-input');
    const btnLoadGalleryShadowForSync = doc.getElementById('btn-load-gallery-shadow');
    const socialDraftTextForSync = doc.getElementById('social-draft-text');
    const btnSocialDraftAddForSync = doc.getElementById('btn-social-draft-add');
    const socialApproveForSync = [
      doc.getElementById('social-approve-image'),
      doc.getElementById('social-approve-text'),
      doc.getElementById('social-approve-account'),
      doc.getElementById('social-approve-schedule')
    ];

    function syncActionButtonsState() {
      const authed = Boolean(sessionState.authenticated);
      if (btnLoadGalleryShadowForSync) {
        const hasGalId = Boolean(galShadowInputForSync && String(galShadowInputForSync.value || '').trim());
        btnLoadGalleryShadowForSync.disabled = !authed || !hasGalId;
      }
      if (btnCreateJob) {
        const check = buildCreateJobPayload({
          job_code: jobCreateCode ? jobCreateCode.value : '',
          title: jobCreateTitle ? jobCreateTitle.value : '',
          scheduled_at: jobCreateScheduledAt ? jobCreateScheduledAt.value : ''
        });
        btnCreateJob.disabled = !authed || Boolean(check.error);
      }
      if (btnCreateReservation) {
        const check = buildCreateReservationPayload({
          resource_id: bookingCreateResourceId ? bookingCreateResourceId.value : '',
          holder_id: bookingCreateHolderId ? bookingCreateHolderId.value : '',
          title: bookingCreateTitle ? bookingCreateTitle.value : '',
          start_at: bookingCreateStartAt ? bookingCreateStartAt.value : '',
          end_at: bookingCreateEndAt ? bookingCreateEndAt.value : ''
        });
        btnCreateReservation.disabled = !authed || Boolean(check.error);
      }
      if (btnSocialDraftAddForSync) {
        const hasCaption = Boolean(socialDraftTextForSync && String(socialDraftTextForSync.value || '').trim());
        const allApproved = socialApproveForSync.every((el) => Boolean(el && el.checked));
        btnSocialDraftAddForSync.disabled = !authed || !hasCaption || !allApproved;
      }
    }
    syncActionButtonsHook = syncActionButtonsState;
    for (const el of [
      galShadowInputForSync,
      jobCreateCode,
      jobCreateTitle,
      jobCreateScheduledAt,
      bookingCreateResourceId,
      bookingCreateHolderId,
      bookingCreateTitle,
      bookingCreateStartAt,
      bookingCreateEndAt,
      socialDraftTextForSync,
      ...socialApproveForSync
    ]) {
      if (el) {
        el.addEventListener('input', syncActionButtonsState);
        el.addEventListener('change', syncActionButtonsState);
      }
    }
    syncActionButtonsState();

    function getClient() {
      return createDashboardApiClient(getSameOriginBaseUrl());
    }

    function syncResourceSelect() {
      if (!bookingCreateResourceId) {
        return;
      }
      const previous = bookingCreateResourceId.value;
      const resources = store.getState().booking.resources || [];
      clearElement(bookingCreateResourceId);

      const placeholder = doc.createElement('option');
      placeholder.value = '';
      placeholder.textContent = resources.length > 0
        ? 'Selecione um recurso'
        : 'Carregue os recursos locais';
      bookingCreateResourceId.appendChild(placeholder);

      for (const res of resources) {
        const opt = doc.createElement('option');
        opt.value = res.resource_id;
        opt.textContent = `${res.name} (${res.resource_kind})`;
        if (res.resource_id === previous) {
          opt.selected = true;
        }
        bookingCreateResourceId.appendChild(opt);
      }
      syncActionButtonsState();
    }

    function syncReservationSelect() {
      if (!jobCreateReservationId) {
        return;
      }
      const previous = jobCreateReservationId.value;
      const activeReservations = (store.getState().booking.items || [])
        .filter((item) => item && item.status === 'active');
      clearElement(jobCreateReservationId);

      const noneOpt = doc.createElement('option');
      noneOpt.value = '';
      noneOpt.textContent = 'Sem vínculo com reserva';
      jobCreateReservationId.appendChild(noneOpt);

      for (const item of activeReservations) {
        const opt = doc.createElement('option');
        opt.value = item.reservation_id;
        opt.textContent = `${item.title} · ${formatTimestamp(item.start_at)}`;
        if (item.reservation_id === previous) {
          opt.selected = true;
        }
        jobCreateReservationId.appendChild(opt);
      }
    }

    function syncFinanceFormOptions(options) {
      if (!financeTxForm || !financeTxEmpty || !financeTxAccountId || !financeTxCategoryId || !financeTxType) {
        return;
      }
      const userChangedType = Boolean(options && options.userChangedType);
      const finance = store.getState().finance;
      const accounts = Array.isArray(finance.accounts) ? finance.accounts : [];
      const categories = Array.isArray(finance.categories) ? finance.categories : [];
      const hasOptions = accounts.length > 0 && categories.length > 0;

      financeTxEmpty.hidden = hasOptions;
      financeTxForm.hidden = !hasOptions;

      if (btnCreateAccount) {
        btnCreateAccount.disabled = Boolean(finance.accountInFlight);
      }
      if (btnCreateCategory) {
        btnCreateCategory.disabled = Boolean(finance.categoryInFlight);
      }
      if (btnCreateTransaction) {
        btnCreateTransaction.disabled = Boolean(finance.txInFlight) || !hasOptions;
      }

      if (!hasOptions) {
        return;
      }

      const prevAccount = financeTxAccountId.value;
      clearElement(financeTxAccountId);
      const accPlaceholder = doc.createElement('option');
      accPlaceholder.value = '';
      accPlaceholder.textContent = 'Selecione uma conta';
      financeTxAccountId.appendChild(accPlaceholder);
      for (const acc of accounts) {
        if (!acc || !acc.account_id) continue;
        const opt = doc.createElement('option');
        opt.value = acc.account_id;
        opt.textContent = `${acc.name} (${acc.account_type})`;
        if (acc.account_id === prevAccount) {
          opt.selected = true;
        }
        financeTxAccountId.appendChild(opt);
      }

      let selectedKind = financeTxType.value || 'expense';
      let matchingCategories = filterCategoriesByKind(categories, selectedKind);
      if (!userChangedType && matchingCategories.length === 0) {
        const altKind = selectedKind === 'expense' ? 'income' : 'expense';
        const altCategories = filterCategoriesByKind(categories, altKind);
        if (altCategories.length > 0) {
          selectedKind = altKind;
          financeTxType.value = altKind;
          matchingCategories = altCategories;
        }
      }

      const prevCategory = financeTxCategoryId.value;
      clearElement(financeTxCategoryId);
      const catPlaceholder = doc.createElement('option');
      catPlaceholder.value = '';
      catPlaceholder.textContent = matchingCategories.length > 0
        ? 'Selecione uma categoria'
        : `Nenhuma categoria de ${FINANCE_CATEGORY_KIND_LABELS[selectedKind] || selectedKind}`;
      financeTxCategoryId.appendChild(catPlaceholder);
      for (const cat of matchingCategories) {
        if (!cat || !cat.category_id) continue;
        const opt = doc.createElement('option');
        opt.value = cat.category_id;
        opt.textContent = cat.name;
        if (cat.category_id === prevCategory) {
          opt.selected = true;
        }
        financeTxCategoryId.appendChild(opt);
      }
    }

    function setOverviewCardValue(cardId, text) {
      const card = doc.getElementById(cardId);
      if (!card) {
        return;
      }
      const valueEl = card.querySelector('[data-overview-value]');
      if (valueEl) {
        valueEl.textContent = text;
      }
    }

    function renderOverview() {
      const st = store.getState();
      if (st.jobs.status === 'loading') {
        setOverviewCardValue('overview-jobs', 'Carregando...');
      } else if (st.jobs.status === 'error') {
        setOverviewCardValue('overview-jobs', 'Erro');
      } else if (st.jobs.status === 'ready') {
        setOverviewCardValue('overview-jobs', String(st.jobs.items.length));
      } else {
        setOverviewCardValue('overview-jobs', '0');
      }

      if (st.booking.status === 'loading') {
        setOverviewCardValue('overview-booking', 'Carregando...');
      } else if (st.booking.status === 'error') {
        setOverviewCardValue('overview-booking', 'Erro');
      } else if (st.booking.status === 'ready') {
        setOverviewCardValue('overview-booking', String(st.booking.items.length));
      } else {
        setOverviewCardValue('overview-booking', '0');
      }

      if (st.study.status === 'loading') {
        setOverviewCardValue('overview-study', 'Carregando...');
      } else if (st.study.status === 'error') {
        setOverviewCardValue('overview-study', 'Erro');
      } else if (st.study.status === 'ready') {
        setOverviewCardValue('overview-study', String(st.study.cards.length));
      } else {
        setOverviewCardValue('overview-study', '0');
      }

      if (st.finance.status === 'loading') {
        setOverviewCardValue('overview-finance', 'Carregando...');
      } else if (st.finance.status === 'error') {
        setOverviewCardValue('overview-finance', 'Erro');
      } else if (st.finance.status === 'ready' && st.finance.report) {
        setOverviewCardValue('overview-finance', formatCentsBrl(st.finance.report.net_cents));
      } else {
        setOverviewCardValue('overview-finance', 'R$ 0,00');
      }
    }

    function renderJobs() {
      renderOverview();
      const jobsState = store.getState().jobs;
      jobsLoading.hidden = jobsState.status !== 'loading';
      jobsError.hidden = jobsState.status !== 'error';
      jobsEmpty.hidden = jobsState.status !== 'empty';
      jobsGroups.hidden = jobsState.status !== 'ready';

      if (jobsActionSuccess && jobsActionSuccessText) {
        if (jobsState.actionSuccess) {
          jobsActionSuccess.hidden = false;
          jobsActionSuccessText.textContent = jobsState.actionSuccess;
        } else {
          jobsActionSuccess.hidden = true;
          jobsActionSuccessText.textContent = '';
        }
      }

      if (jobsCreateError && jobsCreateErrorText) {
        if (jobsState.createError) {
          jobsCreateError.hidden = false;
          jobsCreateErrorText.textContent = jobsState.createError;
        } else {
          jobsCreateError.hidden = true;
          jobsCreateErrorText.textContent = '';
        }
      }

      if (jobsState.transitionError) {
        jobsTransitionError.hidden = false;
        jobsTransitionErrorText.textContent = jobsState.transitionError;
      } else {
        jobsTransitionError.hidden = true;
        jobsTransitionErrorText.textContent = '';
      }

      if (jobsState.status === 'error') {
        jobsErrorText.textContent = jobsState.errorMessage;
      }

      const allGrouped = groupJobsByState(jobsState.items);
      clearElement(jobsStateCounts);
      if (jobsState.items.length > 0) {
        jobsStateCounts.hidden = false;
        for (const st of JOB_STATES) {
          const chip = doc.createElement('span');
          chip.className = 'summary-chip';
          chip.textContent = `${JOB_STATE_LABELS[st]}: ${allGrouped.counts[st]}`;
          jobsStateCounts.appendChild(chip);
        }
      } else {
        jobsStateCounts.hidden = true;
      }

      if (jobsState.status !== 'ready') {
        return;
      }

      const filtered = filterJobsByState(jobsState.items, jobsState.filterState);
      jobsMeta.textContent = `${filtered.length} de ${jobsState.items.length} trabalho(s) exibido(s).`;

      clearElement(jobsGroups);
      if (filtered.length === 0) {
        const emptyFilter = doc.createElement('div');
        emptyFilter.className = 'state-box state-empty';
        const p = doc.createElement('p');
        p.textContent = 'Nenhum trabalho encontrado para o filtro selecionado.';
        emptyFilter.appendChild(p);
        jobsGroups.appendChild(emptyFilter);
        return;
      }

      const grouped = groupJobsByState(filtered);
      const statesToRender = jobsState.filterState === 'all'
        ? JOB_STATES.filter((st) => grouped.groups[st].length > 0)
        : [jobsState.filterState];

      for (const st of statesToRender) {
        const items = grouped.groups[st] || [];
        if (items.length === 0) {
          continue;
        }
        const section = doc.createElement('section');
        section.className = 'job-group';

        const header = doc.createElement('div');
        header.className = 'job-group-header';
        const h3 = doc.createElement('h3');
        h3.textContent = JOB_STATE_LABELS[st] || st;
        const countBadge = doc.createElement('span');
        countBadge.className = 'badge';
        countBadge.textContent = String(items.length);
        header.appendChild(h3);
        header.appendChild(countBadge);
        section.appendChild(header);

        const grid = doc.createElement('div');
        grid.className = 'panel-card-grid';

        for (const job of items) {
          const card = doc.createElement('article');
          card.className = 'dash-card';

          const cardHeader = doc.createElement('div');
          cardHeader.className = 'dash-card-header';
          const titleWrap = doc.createElement('div');
          const title = doc.createElement('h4');
          title.className = 'dash-card-title';
          title.textContent = job.title;
          const code = doc.createElement('p');
          code.className = 'dash-card-code';
          code.textContent = job.job_code;
          titleWrap.appendChild(title);
          titleWrap.appendChild(code);

          const badge = doc.createElement('span');
          badge.className = job.state === 'cancelled' ? 'badge badge-danger' : 'badge';
          badge.textContent = JOB_STATE_LABELS[job.state] || job.state;

          cardHeader.appendChild(titleWrap);
          cardHeader.appendChild(badge);
          card.appendChild(cardHeader);

          const dl = doc.createElement('dl');
          dl.className = 'dash-meta-list';
          dl.appendChild(createMetaRow(doc, 'Agendado', formatTimestamp(job.scheduled_at)));
          dl.appendChild(createMetaRow(doc, 'Reserva', job.reservation_id || 'Sem vínculo'));
          dl.appendChild(createMetaRow(doc, 'Galeria', job.gallery_id || 'Sem vínculo'));
          if (job.notes) {
            dl.appendChild(createMetaRow(doc, 'Notas', job.notes));
          }
          card.appendChild(dl);

          const form = doc.createElement('form');
          form.className = 'job-transition-form';
          form.noValidate = true;

          const selectId = `target-${job.job_id}`;
          const galleryInputId = `gallery-${job.job_id}`;

          const stateField = doc.createElement('div');
          stateField.className = 'form-field';
          const stateLabel = doc.createElement('label');
          stateLabel.setAttribute('for', selectId);
          stateLabel.textContent = 'Transicionar para';
          const select = doc.createElement('select');
          select.id = selectId;
          const defaultNext = NEXT_LINEAR_STATE[job.state] || job.state;
          for (const optionState of JOB_STATES) {
            const opt = doc.createElement('option');
            opt.value = optionState;
            opt.textContent = JOB_STATE_LABELS[optionState];
            if (optionState === defaultNext) {
              opt.selected = true;
            }
            select.appendChild(opt);
          }
          stateField.appendChild(stateLabel);
          stateField.appendChild(select);
          form.appendChild(stateField);

          const galleryField = doc.createElement('div');
          galleryField.className = 'form-field';
          const galleryLabel = doc.createElement('label');
          galleryLabel.setAttribute('for', galleryInputId);
          galleryLabel.textContent = 'Galeria vinculada (opcional)';
          const galleryInput = doc.createElement('input');
          galleryInput.id = galleryInputId;
          galleryInput.type = 'text';
          galleryInput.placeholder = 'syn-gallery-demo';
          galleryField.appendChild(galleryLabel);
          galleryField.appendChild(galleryInput);
          form.appendChild(galleryField);

          const submitBtn = doc.createElement('button');
          submitBtn.type = 'submit';
          submitBtn.className = 'btn';
          submitBtn.textContent = 'Aplicar transição';
          form.appendChild(submitBtn);

          form.addEventListener('submit', async (event) => {
            event.preventDefault();
            submitBtn.disabled = true;
            const payload = { target_state: select.value };
            const gid = String(galleryInput.value || '').trim();
            if (gid) {
              payload.gallery_id = gid;
            }
            try {
              const updated = await getClient().transitionJob(job.job_id, payload);
              store.applyUpdatedJob(updated);
              renderJobs();
            } catch (err) {
              store.setJobTransitionError(formatTransitionError(err));
              renderJobs();
            } finally {
              submitBtn.disabled = false;
            }
          });

          card.appendChild(form);
          grid.appendChild(card);
        }

        section.appendChild(grid);
        jobsGroups.appendChild(section);
      }
    }

    function renderBooking() {
      renderOverview();
      const booking = store.getState().booking;
      bookingLoading.hidden = booking.status !== 'loading';
      bookingError.hidden = booking.status !== 'error';
      bookingEmpty.hidden = booking.status !== 'empty';
      bookingList.hidden = booking.status !== 'ready';

      if (bookingActionSuccess && bookingActionSuccessText) {
        if (booking.actionSuccess) {
          bookingActionSuccess.hidden = false;
          bookingActionSuccessText.textContent = booking.actionSuccess;
        } else {
          bookingActionSuccess.hidden = true;
          bookingActionSuccessText.textContent = '';
        }
      }

      if (bookingActionError && bookingActionErrorText) {
        if (booking.actionError) {
          bookingActionError.hidden = false;
          bookingActionErrorText.textContent = booking.actionError;
        } else {
          bookingActionError.hidden = true;
          bookingActionErrorText.textContent = '';
        }
      }

      if (booking.status === 'error') {
        bookingErrorText.textContent = booking.errorMessage;
      }

      if (booking.date) {
        bookingMeta.textContent = `Data ${booking.date} · ${booking.items.length} reserva(s).`;
      }

      syncResourceSelect();
      syncReservationSelect();

      if (booking.status !== 'ready') {
        return;
      }

      clearElement(bookingList);
      for (const item of booking.items) {
        const card = doc.createElement('article');
        card.className = 'dash-card';

        const header = doc.createElement('div');
        header.className = 'dash-card-header';
        const titleWrap = doc.createElement('div');
        const title = doc.createElement('h3');
        title.className = 'dash-card-title';
        title.textContent = item.title;
        const subtitle = doc.createElement('p');
        subtitle.className = 'dash-card-code';
        subtitle.textContent = item.resource_name;
        titleWrap.appendChild(title);
        titleWrap.appendChild(subtitle);

        const badge = doc.createElement('span');
        badge.className = item.status === 'cancelled' ? 'badge badge-danger' : 'badge';
        badge.textContent = item.status === 'cancelled' ? 'Cancelada' : 'Ativa';
        header.appendChild(titleWrap);
        header.appendChild(badge);
        card.appendChild(header);

        const dl = doc.createElement('dl');
        dl.className = 'dash-meta-list';
        dl.appendChild(createMetaRow(doc, 'Início', formatTimestamp(item.start_at)));
        dl.appendChild(createMetaRow(doc, 'Fim', formatTimestamp(item.end_at)));
        dl.appendChild(createMetaRow(doc, 'Identificador', item.holder_id));
        if (item.notes) {
          dl.appendChild(createMetaRow(doc, 'Notas', item.notes));
        }
        card.appendChild(dl);

        if (item.status === 'active') {
          const actions = doc.createElement('div');
          actions.className = 'dash-card-actions';
          const cancelBtn = doc.createElement('button');
          cancelBtn.type = 'button';
          cancelBtn.className = 'btn btn-danger-outline';
          cancelBtn.textContent = 'Cancelar reserva';
          cancelBtn.addEventListener('click', async () => {
            cancelBtn.disabled = true;
            try {
              await getClient().cancelReservation(item.reservation_id);
              store.setBookingActionSuccess(`Reserva "${item.title}" cancelada com sucesso.`);
              await loadBooking({ preserveSuccess: true });
            } catch (err) {
              store.setBookingActionError(formatBookingActionError(err, 'cancel'));
              renderBooking();
            } finally {
              cancelBtn.disabled = false;
            }
          });
          actions.appendChild(cancelBtn);
          card.appendChild(actions);
        }

        bookingList.appendChild(card);
      }
    }

    function renderStudy() {
      renderOverview();
      const study = store.getState().study;
      studyLoading.hidden = study.status !== 'loading';
      studyError.hidden = study.status !== 'error';
      studyEmpty.hidden = study.status !== 'empty';
      studyList.hidden = study.status !== 'ready';

      if (studyActionSuccess && studyActionSuccessText) {
        if (study.actionSuccess) {
          studyActionSuccess.hidden = false;
          studyActionSuccessText.textContent = study.actionSuccess;
        } else {
          studyActionSuccess.hidden = true;
          studyActionSuccessText.textContent = '';
        }
      }

      if (studyActionError && studyActionErrorText) {
        if (study.actionError) {
          studyActionError.hidden = false;
          studyActionErrorText.textContent = study.actionError;
        } else {
          studyActionError.hidden = true;
          studyActionErrorText.textContent = '';
        }
      }

      if (study.status === 'error') {
        studyErrorText.textContent = study.errorMessage;
      }

      if (study.asOf) {
        studyMeta.textContent = `Referência ${study.asOf} · ${study.dueCount} cartão(ões) pendente(s).`;
      }

      if (study.status !== 'ready') {
        return;
      }

      clearElement(studyList);
      for (const cardData of study.cards) {
        const card = doc.createElement('article');
        card.className = 'dash-card';

        const header = doc.createElement('div');
        header.className = 'dash-card-header';
        const title = doc.createElement('h3');
        title.className = 'dash-card-title';
        title.textContent = cardData.front;
        const badge = doc.createElement('span');
        badge.className = 'badge badge-muted';
        badge.textContent = `Vence ${cardData.due_on}`;
        header.appendChild(title);
        header.appendChild(badge);
        card.appendChild(header);

        if (cardData.back) {
          const answerDetails = doc.createElement('details');
          answerDetails.className = 'study-card-answer';
          const summary = doc.createElement('summary');
          summary.textContent = 'Ver resposta';
          const answerText = doc.createElement('p');
          answerText.textContent = cardData.back;
          answerDetails.appendChild(summary);
          answerDetails.appendChild(answerText);
          card.appendChild(answerDetails);
        }

        const dl = doc.createElement('dl');
        dl.className = 'dash-meta-list';
        dl.appendChild(createMetaRow(doc, 'Repetições', String(cardData.reps)));
        dl.appendChild(createMetaRow(doc, 'Lapsos', String(cardData.lapses)));
        dl.appendChild(createMetaRow(doc, 'Intervalo', formatPluralPtBr(cardData.last_interval_days, 'dia', 'dias')));
        if (Array.isArray(cardData.tags) && cardData.tags.length > 0) {
          dl.appendChild(createMetaRow(doc, 'Tags', cardData.tags.join(', ')));
        }
        card.appendChild(dl);

        const actions = doc.createElement('div');
        actions.className = 'dash-card-actions';
        const isInFlight = Boolean(study.inFlightCardIds[cardData.card_id]);

        for (const outcome of STUDY_REVIEW_OUTCOMES) {
          const btn = doc.createElement('button');
          btn.type = 'button';
          btn.className = outcome === 'correct' ? 'btn btn-primary' : 'btn btn-danger-outline';
          btn.textContent = STUDY_REVIEW_OUTCOME_LABELS[outcome];
          btn.disabled = isInFlight;
          btn.addEventListener('click', async () => {
            if (store.getState().study.inFlightCardIds[cardData.card_id]) {
              return;
            }
            const { payload, error } = buildStudyReviewPayload({
              outcome,
              reviewed_on: (dateInput && dateInput.value) ? dateInput.value : todayIsoDate()
            });
            if (error) {
              store.setStudyActionError(error);
              renderStudy();
              return;
            }
            store.setStudyCardInFlight(cardData.card_id, true);
            renderStudy();
            try {
              const result = await getClient().recordStudyReview(cardData.card_id, payload);
              store.setStudyCardInFlight(cardData.card_id, false);
              store.setStudyActionSuccess(formatStudyReviewSuccess(result, cardData.front));
              await loadStudy({ preserveSuccess: true });
            } catch (err) {
              store.setStudyCardInFlight(cardData.card_id, false);
              store.setStudyActionError(formatStudyReviewError(err));
              renderStudy();
            }
          });
          actions.appendChild(btn);
        }

        card.appendChild(actions);
        studyList.appendChild(card);
      }
    }

    function renderFinance() {
      renderOverview();
      const finance = store.getState().finance;
      financeLoading.hidden = finance.status !== 'loading';
      financeError.hidden = finance.status !== 'error';
      financeEmpty.hidden = finance.status !== 'empty';
      financeContent.hidden = finance.status !== 'ready';

      if (financeActionSuccess && financeActionSuccessText) {
        if (finance.actionSuccess) {
          financeActionSuccess.hidden = false;
          financeActionSuccessText.textContent = finance.actionSuccess;
        } else {
          financeActionSuccess.hidden = true;
          financeActionSuccessText.textContent = '';
        }
      }

      if (financeActionError && financeActionErrorText) {
        if (finance.actionError) {
          financeActionError.hidden = false;
          financeActionErrorText.textContent = finance.actionError;
        } else {
          financeActionError.hidden = true;
          financeActionErrorText.textContent = '';
        }
      }

      if (finance.status === 'error') {
        financeErrorText.textContent = finance.errorMessage;
      }

      if (finance.month) {
        financeMeta.textContent = `Mês de referência: ${finance.month}. Valores em centavos inteiros (BRL).`;
      }

      syncFinanceFormOptions();

      if (finance.status !== 'ready' || !finance.report) {
        return;
      }

      const report = finance.report;
      clearElement(financeContent);

      const kpiGrid = doc.createElement('div');
      kpiGrid.className = 'kpi-grid';
      const kpis = [
        ['Receitas', formatCentsBrl(report.total_income_cents)],
        ['Despesas', formatCentsBrl(report.total_expense_cents)],
        ['Saldo líquido', formatCentsBrl(report.net_cents)],
        ['Orçamento total', formatCentsBrl(report.total_budget_limit_cents)],
        ['Orçamento gasto', formatCentsBrl(report.total_budget_spent_cents)],
        ['Orçamento restante', formatCentsBrl(report.total_budget_remaining_cents)]
      ];
      for (const [label, value] of kpis) {
        const card = doc.createElement('div');
        card.className = 'kpi-card';
        const pLabel = doc.createElement('p');
        pLabel.className = 'kpi-label';
        pLabel.textContent = label;
        const pVal = doc.createElement('p');
        pVal.className = 'kpi-value';
        pVal.textContent = value;
        card.appendChild(pLabel);
        card.appendChild(pVal);
        kpiGrid.appendChild(card);
      }
      financeContent.appendChild(kpiGrid);

      if (Array.isArray(report.by_category) && report.by_category.length > 0) {
        const block = doc.createElement('div');
        const h3 = doc.createElement('h3');
        h3.className = 'finance-subhead';
        h3.textContent = 'Por categoria';
        block.appendChild(h3);

        const wrap = doc.createElement('div');
        wrap.className = 'table-wrap';
        const table = doc.createElement('table');
        table.className = 'data-table';
        const thead = doc.createElement('thead');
        const headRow = doc.createElement('tr');
        for (const [text, isNum] of [['Categoria', false], ['Tipo', false], ['Total', true], ['Limite', true], ['Situação', false]]) {
          const th = doc.createElement('th');
          th.scope = 'col';
          if (isNum) th.className = 'num';
          th.textContent = text;
          headRow.appendChild(th);
        }
        thead.appendChild(headRow);
        table.appendChild(thead);

        const tbody = doc.createElement('tbody');
        for (const cat of report.by_category) {
          const tr = doc.createElement('tr');
          const tdName = doc.createElement('td');
          tdName.textContent = cat.category_name;
          const tdKind = doc.createElement('td');
          tdKind.textContent = cat.kind === 'income' ? 'Receita' : 'Despesa';
          const tdTotal = doc.createElement('td');
          tdTotal.className = 'num';
          tdTotal.textContent = formatCentsBrl(cat.total_cents);
          const tdLimit = doc.createElement('td');
          tdLimit.className = 'num';
          tdLimit.textContent = cat.budget_limit_cents !== null && cat.budget_limit_cents !== undefined
            ? formatCentsBrl(cat.budget_limit_cents)
            : '—';
          const tdStatus = doc.createElement('td');
          const badge = doc.createElement('span');
          badge.className = cat.over_budget ? 'badge badge-danger' : 'badge badge-muted';
          badge.textContent = cat.over_budget ? 'Acima' : 'OK';
          tdStatus.appendChild(badge);
          tr.appendChild(tdName);
          tr.appendChild(tdKind);
          tr.appendChild(tdTotal);
          tr.appendChild(tdLimit);
          tr.appendChild(tdStatus);
          tbody.appendChild(tr);
        }
        table.appendChild(tbody);
        wrap.appendChild(table);
        block.appendChild(wrap);
        financeContent.appendChild(block);
      }

      if (Array.isArray(report.by_account) && report.by_account.length > 0) {
        const block = doc.createElement('div');
        const h3 = doc.createElement('h3');
        h3.className = 'finance-subhead';
        h3.textContent = 'Por conta';
        block.appendChild(h3);

        const wrap = doc.createElement('div');
        wrap.className = 'table-wrap';
        const table = doc.createElement('table');
        table.className = 'data-table';
        const thead = doc.createElement('thead');
        const headRow = doc.createElement('tr');
        for (const [text, isNum] of [['Conta', false], ['Entradas', true], ['Saídas', true], ['Saldo final', true]]) {
          const th = doc.createElement('th');
          th.scope = 'col';
          if (isNum) th.className = 'num';
          th.textContent = text;
          headRow.appendChild(th);
        }
        thead.appendChild(headRow);
        table.appendChild(thead);

        const tbody = doc.createElement('tbody');
        for (const acc of report.by_account) {
          const tr = doc.createElement('tr');
          const tdName = doc.createElement('td');
          tdName.textContent = acc.account_name;
          const tdIn = doc.createElement('td');
          tdIn.className = 'num';
          tdIn.textContent = formatCentsBrl(acc.month_income_cents);
          const tdOut = doc.createElement('td');
          tdOut.className = 'num';
          tdOut.textContent = formatCentsBrl(acc.month_expense_cents);
          const tdEnd = doc.createElement('td');
          tdEnd.className = 'num';
          tdEnd.textContent = formatCentsBrl(acc.ending_balance_cents);
          tr.appendChild(tdName);
          tr.appendChild(tdIn);
          tr.appendChild(tdOut);
          tr.appendChild(tdEnd);
          tbody.appendChild(tr);
        }
        table.appendChild(tbody);
        wrap.appendChild(table);
        block.appendChild(wrap);
        financeContent.appendChild(block);
      }
    }

    async function loadHealth() {
      healthStatus.className = 'health-indicator';
      healthStatus.textContent = 'Verificando backend local...';
      try {
        const res = await getClient().checkHealth();
        healthStatus.className = 'health-indicator is-ok';
        healthStatus.textContent = `Backend online (${res && res.status ? res.status : 'ok'})`;
      } catch (err) {
        healthStatus.className = 'health-indicator is-error';
        healthStatus.textContent = err.message;
      }
    }

    async function loadJobs(options) {
      store.setJobsLoading(options);
      renderJobs();
      try {
        const items = await getClient().listJobs();
        store.setJobs(items, options);
      } catch (err) {
        store.setJobsError(err.message);
      }
      renderJobs();
    }

    async function loadBooking(options) {
      const selectedDate = (dateInput && dateInput.value) ? dateInput.value : todayIsoDate();
      store.setBookingLoading(options);
      renderBooking();
      try {
        const client = getClient();
        const [reservations, resources] = await Promise.all([
          client.listReservations({
            date: selectedDate,
            include_cancelled: bookingIncludeCancelled.checked ? 'true' : 'false'
          }),
          client.listResources().catch(() => [])
        ]);
        const mapped = mapReservationsWithResources(reservations, resources);
        store.setBooking(mapped, selectedDate, resources, options);
      } catch (err) {
        store.setBookingError(err.message);
      }
      renderBooking();
    }

    async function loadStudy(options) {
      const selectedDate = (dateInput && dateInput.value) ? dateInput.value : todayIsoDate();
      store.setStudyLoading(options);
      renderStudy();
      try {
        const queue = await getClient().getStudyQueue({ date: selectedDate });
        store.setStudyQueue(queue, options);
      } catch (err) {
        store.setStudyError(err.message);
      }
      renderStudy();
    }

    async function loadFinance(options) {
      const selectedMonth = (monthInput && monthInput.value) ? monthInput.value : currentIsoMonth();
      store.setFinanceLoading(options);
      renderFinance();
      try {
        const client = getClient();
        const [report, accounts, categories] = await Promise.all([
          client.getMonthlyFinanceReport(selectedMonth),
          client.listFinanceAccounts().catch(() => []),
          client.listFinanceCategories().catch(() => [])
        ]);
        store.setFinanceMetadata(accounts, categories);
        store.setFinanceReport(report, options);
      } catch (err) {
        store.setFinanceError(err.message);
      }
      renderFinance();
    }

    async function refreshAll() {
      const tasks = [
        loadHealth(),
        loadJobs(),
        loadBooking()
      ];
      if (refreshVaultHook) {
        tasks.push(refreshVaultHook());
      }
      if (refreshWhatsappHook) {
        tasks.push(refreshWhatsappHook());
      }
      await Promise.allSettled(tasks);
    }

    configForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      await refreshAll();
    });

    if (jobCreateForm) {
      jobCreateForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const { payload, error } = buildCreateJobPayload({
          job_code: jobCreateCode ? jobCreateCode.value : '',
          title: jobCreateTitle ? jobCreateTitle.value : '',
          scheduled_at: jobCreateScheduledAt ? jobCreateScheduledAt.value : '',
          reservation_id: jobCreateReservationId ? jobCreateReservationId.value : '',
          gallery_id: jobCreateGalleryId ? jobCreateGalleryId.value : '',
          notes: jobCreateNotes ? jobCreateNotes.value : ''
        });
        if (error) {
          store.setJobCreateError(error);
          renderJobs();
          return;
        }
        if (btnCreateJob) btnCreateJob.disabled = true;
        try {
          const created = await getClient().createJob(payload);
          const createdCode = created && created.job_code ? created.job_code : payload.job_code;
          store.setJobActionSuccess(`Trabalho "${createdCode}" criado com sucesso.`);
          if (jobCreateCode) jobCreateCode.value = '';
          if (jobCreateTitle) jobCreateTitle.value = '';
          if (jobCreateGalleryId) jobCreateGalleryId.value = '';
          if (jobCreateNotes) jobCreateNotes.value = '';
          if (jobCreateReservationId) jobCreateReservationId.value = '';
          await loadJobs({ preserveSuccess: true });
        } catch (err) {
          store.setJobCreateError(formatJobActionError(err));
          renderJobs();
        } finally {
          syncActionButtonsState();
        }
      });
    }

    if (bookingCreateForm) {
      bookingCreateForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        const { payload, error } = buildCreateReservationPayload({
          resource_id: bookingCreateResourceId ? bookingCreateResourceId.value : '',
          holder_id: bookingCreateHolderId ? bookingCreateHolderId.value : '',
          title: bookingCreateTitle ? bookingCreateTitle.value : '',
          start_at: bookingCreateStartAt ? bookingCreateStartAt.value : '',
          end_at: bookingCreateEndAt ? bookingCreateEndAt.value : '',
          notes: bookingCreateNotes ? bookingCreateNotes.value : ''
        });
        if (error) {
          store.setBookingActionError(error);
          renderBooking();
          return;
        }
        if (btnCreateReservation) btnCreateReservation.disabled = true;
        try {
          const created = await getClient().createReservation(payload);
          const createdTitle = created && created.title ? created.title : payload.title;
          store.setBookingActionSuccess(`Reserva "${createdTitle}" criada com sucesso.`);
          if (bookingCreateTitle) bookingCreateTitle.value = '';
          if (bookingCreateNotes) bookingCreateNotes.value = '';
          await loadBooking({ preserveSuccess: true });
        } catch (err) {
          store.setBookingActionError(formatBookingActionError(err, 'create'));
          renderBooking();
        } finally {
          syncActionButtonsState();
        }
      });
    }

    async function refreshFinanceMetadata(fallbackAccount, fallbackCategory) {
      const finance = store.getState().finance;
      try {
        const client = getClient();
        const [accounts, categories] = await Promise.all([
          client.listFinanceAccounts(),
          client.listFinanceCategories()
        ]);
        store.setFinanceMetadata(accounts, categories);
      } catch (_err) {
        const nextAccounts = Array.isArray(finance.accounts) ? finance.accounts.slice() : [];
        const nextCategories = Array.isArray(finance.categories) ? finance.categories.slice() : [];
        if (fallbackAccount && fallbackAccount.account_id && !nextAccounts.some((a) => a && a.account_id === fallbackAccount.account_id)) {
          nextAccounts.push(fallbackAccount);
        }
        if (fallbackCategory && fallbackCategory.category_id && !nextCategories.some((c) => c && c.category_id === fallbackCategory.category_id)) {
          nextCategories.push(fallbackCategory);
        }
        store.setFinanceMetadata(nextAccounts, nextCategories);
      }
    }

    if (financeAccountForm) {
      financeAccountForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (store.getState().finance.accountInFlight) {
          return;
        }
        const { payload, error } = buildCreateAccountPayload({
          name: financeAccountName ? financeAccountName.value : '',
          account_type: financeAccountType ? financeAccountType.value : ''
        });
        if (error) {
          store.setFinanceActionError(error);
          renderFinance();
          return;
        }
        store.setFinanceAccountInFlight(true);
        renderFinance();
        try {
          const created = await getClient().createFinanceAccount(payload);
          if (financeAccountName) financeAccountName.value = '';
          await refreshFinanceMetadata(created, null);
          store.setFinanceActionSuccess(formatFinanceAccountSuccess(created || payload));
          store.setFinanceAccountInFlight(false);
          renderFinance();
          if (created && created.account_id && financeTxAccountId) {
            financeTxAccountId.value = created.account_id;
          }
        } catch (err) {
          store.setFinanceAccountInFlight(false);
          store.setFinanceActionError(formatFinanceSetupError(err, 'account'));
          renderFinance();
        }
      });
    }

    if (financeCategoryForm) {
      financeCategoryForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (store.getState().finance.categoryInFlight) {
          return;
        }
        const { payload, error } = buildCreateCategoryPayload({
          name: financeCategoryName ? financeCategoryName.value : '',
          kind: financeCategoryKind ? financeCategoryKind.value : ''
        });
        if (error) {
          store.setFinanceActionError(error);
          renderFinance();
          return;
        }
        store.setFinanceCategoryInFlight(true);
        renderFinance();
        try {
          const created = await getClient().createFinanceCategory(payload);
          if (financeCategoryName) financeCategoryName.value = '';
          await refreshFinanceMetadata(null, created);
          store.setFinanceActionSuccess(formatFinanceCategorySuccess(created || payload));
          store.setFinanceCategoryInFlight(false);
          if (created && created.kind && financeTxType) {
            financeTxType.value = created.kind;
          }
          renderFinance();
          if (created && created.category_id && financeTxCategoryId) {
            financeTxCategoryId.value = created.category_id;
          }
        } catch (err) {
          store.setFinanceCategoryInFlight(false);
          store.setFinanceActionError(formatFinanceSetupError(err, 'category'));
          renderFinance();
        }
      });
    }

    if (financeTxType) {
      financeTxType.addEventListener('change', () => {
        syncFinanceFormOptions({ userChangedType: true });
      });
    }

    if (financeTxForm) {
      financeTxForm.addEventListener('submit', async (event) => {
        event.preventDefault();
        if (store.getState().finance.txInFlight) {
          return;
        }
        const finance = store.getState().finance;
        const selectedKind = financeTxType ? financeTxType.value : 'expense';
        const accountId = financeTxAccountId ? financeTxAccountId.value : '';
        const categoryId = financeTxCategoryId ? financeTxCategoryId.value : '';
        const { payload, error } = buildCreateTransactionPayload({
          account_id: accountId,
          category_id: categoryId,
          amount: financeTxAmount ? financeTxAmount.value : '',
          occurred_on: financeTxDate ? financeTxDate.value : '',
          description: financeTxDescription ? financeTxDescription.value : ''
        });
        if (error) {
          store.setFinanceActionError(error);
          renderFinance();
          return;
        }
        const matchedAccount = (finance.accounts || []).find((a) => a && a.account_id === payload.account_id);
        const matchedCategory = (finance.categories || []).find((c) => c && c.category_id === payload.category_id);
        if (matchedCategory && matchedCategory.kind !== selectedKind) {
          store.setFinanceActionError('A categoria selecionada não corresponde ao tipo informado.');
          renderFinance();
          return;
        }

        store.setFinanceTxInFlight(true);
        renderFinance();
        try {
          const created = await getClient().createFinanceTransaction(payload);
          store.setFinanceTxInFlight(false);
          store.setFinanceActionSuccess(
            formatFinanceActionSuccess(
              created || { ...payload, category_kind: selectedKind },
              matchedAccount ? matchedAccount.name : '',
              matchedCategory ? matchedCategory.name : ''
            )
          );
          if (financeTxAmount) financeTxAmount.value = '';
          if (financeTxDescription) financeTxDescription.value = '';
          await loadFinance({ preserveSuccess: true });
        } catch (err) {
          store.setFinanceTxInFlight(false);
          store.setFinanceActionError(formatFinanceActionError(err));
          renderFinance();
        }
      });
    }

    jobsStateFilter.addEventListener('change', () => {
      store.setJobsFilter(jobsStateFilter.value);
      renderJobs();
    });

    btnRefreshJobs.addEventListener('click', () => loadJobs());
    btnRefreshBooking.addEventListener('click', () => loadBooking());
    bookingIncludeCancelled.addEventListener('change', () => loadBooking());
    btnRefreshStudy.addEventListener('click', () => loadStudy());
    btnRefreshFinance.addEventListener('click', () => loadFinance());

    renderJobs();
    renderBooking();
    renderStudy();
    renderFinance();

    // Consolidate manual-assisted social draft queue (isolated accounts, strict approval order, no auto-publish).
    const socialDraftForm = doc.getElementById('social-draft-form');
    if (socialDraftForm) {
      const accountEl = doc.getElementById('social-draft-account');
      const textEl = doc.getElementById('social-draft-text');
      const scheduleEl = doc.getElementById('social-draft-schedule');
      if (scheduleEl) {
        const now = new Date();
        const pad = (n) => String(n).padStart(2, '0');
        scheduleEl.min = `${now.getFullYear()}-${pad(now.getMonth() + 1)}-${pad(now.getDate())}T${pad(now.getHours())}:${pad(now.getMinutes())}`;
      }
      const approveEls = {
        image: doc.getElementById('social-approve-image'),
        text: doc.getElementById('social-approve-text'),
        account: doc.getElementById('social-approve-account'),
        schedule: doc.getElementById('social-approve-schedule')
      };
      const statusBox = doc.getElementById('social-draft-status');
      const statusText = doc.getElementById('social-draft-status-text');
      const errorBox = doc.getElementById('social-draft-error');
      const errorText = doc.getElementById('social-draft-error-text');
      const queueList = doc.getElementById('social-draft-queue');
      const manualQueue = [];

      function showSocialStatus(msg) {
        if (errorBox) errorBox.hidden = true;
        if (statusText) statusText.textContent = msg;
        if (statusBox) statusBox.hidden = !msg;
      }

      function showSocialError(msg) {
        if (statusBox) statusBox.hidden = true;
        if (errorText) errorText.textContent = msg;
        if (errorBox) errorBox.hidden = !msg;
      }

      function readApprovals() {
        return {
          image: Boolean(approveEls.image && approveEls.image.checked),
          text: Boolean(approveEls.text && approveEls.text.checked),
          account: Boolean(approveEls.account && approveEls.account.checked),
          schedule: Boolean(approveEls.schedule && approveEls.schedule.checked)
        };
      }

      function renderSocialQueue() {
        if (!queueList) return;
        clearElement(queueList);
        for (const item of manualQueue) {
          const li = doc.createElement('li');
          li.className = 'social-queue-item';
          const title = doc.createElement('strong');
          title.textContent = item.inboundOnly
            ? `${item.account} · Somente entrada`
            : item.account;
          const body = doc.createElement('p');
          body.textContent = item.text;
          const meta = doc.createElement('p');
          meta.className = 'panel-meta';
          const schedLabel = item.schedule ? ` · Agenda: ${item.schedule}` : '';
          meta.textContent = `Fila manual assistida · Publicação automática desativada${schedLabel}`;
          li.appendChild(title);
          li.appendChild(body);
          li.appendChild(meta);
          queueList.appendChild(li);
        }
      }

      POSTPONE_APPROVAL_ORDER.forEach((step, idx) => {
        const el = approveEls[step];
        if (!el) return;
        el.addEventListener('change', () => {
          if (!el.checked) {
            for (let j = idx + 1; j < POSTPONE_APPROVAL_ORDER.length; j += 1) {
              const nextEl = approveEls[POSTPONE_APPROVAL_ORDER[j]];
              if (nextEl) nextEl.checked = false;
            }
            syncActionButtonsState();
            return;
          }
          const check = validateSocialDraftStepOrder(readApprovals());
          if (!check.valid) {
            el.checked = false;
            showSocialError(check.error);
          } else if (errorBox) {
            errorBox.hidden = true;
          }
          syncActionButtonsState();
        });
      });

      socialDraftForm.addEventListener('submit', (event) => {
        event.preventDefault();
        const draft = createPostponeFallbackDraft({
          account: accountEl ? accountEl.value : '',
          autoPublish: false
        });
        if (!draft.validAccount) {
          showSocialError('Selecione uma conta válida e isolada.');
          return;
        }
        const text = textEl ? textEl.value.trim() : '';
        if (!text) {
          showSocialError('Escreva o texto ou legenda do rascunho.');
          return;
        }
        const check = validateSocialDraftStepOrder(readApprovals());
        if (!check.valid) {
          showSocialError(check.error);
          return;
        }
        const scheduleVal = scheduleEl ? scheduleEl.value.trim() : '';
        const scheduleCheck = validateFutureScheduleDate(scheduleVal);
        if (!scheduleCheck.valid) {
          showSocialError(scheduleCheck.error);
          return;
        }
        manualQueue.push({
          account: draft.account,
          inboundOnly: draft.inboundOnly,
          text,
          schedule: scheduleVal,
          publishMode: draft.publishMode,
          autoPublish: false
        });
        renderSocialQueue();
        if (textEl) textEl.value = '';
        if (scheduleEl) scheduleEl.value = '';
        for (const step of POSTPONE_APPROVAL_ORDER) {
          if (approveEls[step]) approveEls[step].checked = false;
        }
        syncActionButtonsState();
        showSocialStatus('Rascunho adicionado à fila manual assistida (sem envio automático).');
      });
    }

    // Front 1: Read-only shadow loaders for catalog and galleries (zero outbound send/write calls).
    const btnRefreshCatalog = doc.getElementById('btn-refresh-catalog');
    if (btnRefreshCatalog) {
      const catStatus = doc.getElementById('catalog-shadow-status');
      const catLoading = doc.getElementById('catalog-shadow-loading');
      const catError = doc.getElementById('catalog-shadow-error');
      const catErrorText = doc.getElementById('catalog-shadow-error-text');
      const catEmpty = doc.getElementById('catalog-shadow-empty');
      const catList = doc.getElementById('catalog-shadow-list');

      btnRefreshCatalog.addEventListener('click', async () => {
        if (catLoading) catLoading.hidden = false;
        if (catError) catError.hidden = true;
        if (catEmpty) catEmpty.hidden = true;
        if (catList) catList.hidden = true;
        try {
          const client = typeof getClient === 'function' ? getClient() : apiClient;
          const payload = await client.getPublicCatalog();
          const snapshot = normalizeCatalogSnapshot(payload);
          if (catList) {
            catList.textContent = '';
            snapshot.items.forEach((item) => {
              const card = doc.createElement('article');
              card.className = 'panel-card';
              const title = doc.createElement('h3');
              title.textContent = item.title;
              const meta = doc.createElement('p');
              meta.className = 'panel-meta';
              meta.textContent = `${item.category} · ${item.active ? 'ativo' : 'inativo'} · somente leitura`;
              card.appendChild(title);
              card.appendChild(meta);
              if (item.pixCents !== null || item.cardCents !== null) {
                const price = doc.createElement('p');
                const pixTxt = item.pixCents !== null ? formatCentsBrl(item.pixCents) : '—';
                const cardTxt = item.cardCents !== null ? formatCentsBrl(item.cardCents) : '—';
                price.textContent = `Pix: ${pixTxt} · Cartão: ${cardTxt}`;
                card.appendChild(price);
              }
              catList.appendChild(card);
            });
            catList.hidden = snapshot.items.length === 0;
          }
          if (catEmpty) catEmpty.hidden = snapshot.items.length > 0;
          if (catStatus) {
            catStatus.textContent = `Modo sombra (somente leitura): ${snapshot.count} item(ns) carregado(s). Portões de envio desligados.`;
          }
        } catch (err) {
          if (catErrorText) catErrorText.textContent = formatFriendlyErrorPtBr(err);
          if (catError) catError.hidden = false;
        } finally {
          if (catLoading) catLoading.hidden = true;
        }
      });
    }

    const btnLoadGalleryShadow = doc.getElementById('btn-load-gallery-shadow');
    if (btnLoadGalleryShadow) {
      const galInput = doc.getElementById('gallery-shadow-id-input');
      const galStatus = doc.getElementById('gallery-shadow-status');
      const galLoading = doc.getElementById('gallery-shadow-loading');
      const galError = doc.getElementById('gallery-shadow-error');
      const galErrorText = doc.getElementById('gallery-shadow-error-text');
      const galEmpty = doc.getElementById('gallery-shadow-empty');
      const galSummary = doc.getElementById('gallery-shadow-summary');

      btnLoadGalleryShadow.addEventListener('click', async () => {
        const galleryId = galInput ? galInput.value.trim() : '';
        if (!galleryId) {
          if (galErrorText) galErrorText.textContent = 'Informe o ID da galeria para consulta em modo sombra.';
          if (galError) galError.hidden = false;
          if (galEmpty) galEmpty.hidden = true;
          if (galSummary) galSummary.hidden = true;
          return;
        }
        if (galLoading) galLoading.hidden = false;
        if (galError) galError.hidden = true;
        if (galEmpty) galEmpty.hidden = true;
        if (galSummary) galSummary.hidden = true;
        try {
          const client = typeof getClient === 'function' ? getClient() : apiClient;
          const [galRes, mediaRes, dlRes, prRes, paRes] = await Promise.allSettled([
            client.getGallery(galleryId),
            client.listGalleryMedia(galleryId),
            client.listGalleryDownloads(galleryId),
            client.listGalleryPrintReleases(galleryId),
            client.listGalleryPublicationApprovals(galleryId)
          ]);
          if (galRes.status !== 'fulfilled') {
            throw galRes.reason;
          }
          const toList = (res) => {
            if (res.status !== 'fulfilled' || !res.value) return [];
            if (Array.isArray(res.value)) return res.value;
            if (Array.isArray(res.value.items)) return res.value.items;
            return [];
          };
          const snapshot = normalizeGalleryShadowSnapshot({
            gallery: galRes.value,
            media: toList(mediaRes),
            downloads: toList(dlRes),
            printReleases: toList(prRes),
            publicationApprovals: toList(paRes)
          });
          if (galSummary) {
            galSummary.textContent = '';
            const card = doc.createElement('article');
            card.className = 'panel-card';
            const title = doc.createElement('h3');
            title.textContent = `${snapshot.title} (${snapshot.galleryId})`;
            const counts = doc.createElement('p');
            counts.className = 'panel-meta';
            counts.textContent = `Status: ${snapshot.status} · Mídias: ${snapshot.mediaCount} · Downloads: ${snapshot.downloadsCount} · Impressão: ${snapshot.printReleasesCount} · Aprovações: ${snapshot.publicationApprovalsCount}`;
            card.appendChild(title);
            card.appendChild(counts);
            galSummary.appendChild(card);
            galSummary.hidden = false;
          }
          if (galStatus) {
            galStatus.textContent = `Modo sombra (somente leitura): galeria ${snapshot.galleryId} consultada. Portões de envio desligados.`;
          }
        } catch (err) {
          if (galErrorText) galErrorText.textContent = formatFriendlyErrorPtBr(err);
          if (galError) galError.hidden = false;
        } finally {
          if (galLoading) galLoading.hidden = true;
        }
      });
    }

    // Front 2: Read-only WhatsApp shadow inbox loader (zero outbound sends, human approval mandatory).
    const btnRefreshWhatsappShadow = doc.getElementById('btn-refresh-whatsapp-shadow');
    if (btnRefreshWhatsappShadow) {
      const waStatus = doc.getElementById('whatsapp-shadow-status');
      const waLoading = doc.getElementById('whatsapp-shadow-loading');
      const waError = doc.getElementById('whatsapp-shadow-error');
      const waErrorText = doc.getElementById('whatsapp-shadow-error-text');
      const waEmpty = doc.getElementById('whatsapp-shadow-empty');
      const waList = doc.getElementById('whatsapp-shadow-list');

      const waSearchInput = doc.getElementById('whatsapp-shadow-search');
      const waNoResults = doc.getElementById('whatsapp-shadow-no-results');
      const waHistoryPanel = doc.getElementById('whatsapp-history-panel');
      const waHistoryTitle = doc.getElementById('whatsapp-history-title');
      const waHistoryMeta = doc.getElementById('whatsapp-history-meta');
      const waHistoryLoading = doc.getElementById('whatsapp-history-loading');
      const waHistoryError = doc.getElementById('whatsapp-history-error');
      const waHistoryErrorText = doc.getElementById('whatsapp-history-error-text');
      const waHistoryEmpty = doc.getElementById('whatsapp-history-empty');
      const waHistoryList = doc.getElementById('whatsapp-history-list');
      const waCloseHistoryBtn = doc.getElementById('btn-close-whatsapp-history');
      const waDraftForm = doc.getElementById('whatsapp-draft-form');
      const waDraftInput = doc.getElementById('whatsapp-draft-input');
      const waDraftStatus = doc.getElementById('whatsapp-draft-status');
      const waSendToggle = doc.getElementById('whatsapp-send-toggle');
      const waSendDisabledBtn = doc.getElementById('btn-send-whatsapp-disabled');
      const waLocalDrafts = createWhatsappLocalDraftStore();
      let activeConversationId = '';
      let loadedConversations = [];
      let hasLoadedInbox = false;

      if (waSendToggle) {
        waSendToggle.checked = false;
        waSendToggle.disabled = true;
        waSendToggle.addEventListener('change', () => {
          waSendToggle.checked = false;
          waSendToggle.disabled = true;
          if (waDraftStatus) {
            waDraftStatus.textContent = attemptWhatsappOutboundSend({
              conversationId: activeConversationId,
              text: waDraftInput ? waDraftInput.value : ''
            }).reason;
            waDraftStatus.hidden = false;
          }
        });
      }

      if (waSendDisabledBtn) {
        waSendDisabledBtn.disabled = true;
        waSendDisabledBtn.addEventListener('click', (event) => {
          event.preventDefault();
          const result = attemptWhatsappOutboundSend({
            conversationId: activeConversationId,
            text: waDraftInput ? waDraftInput.value : ''
          });
          if (waDraftStatus) {
            waDraftStatus.textContent = result.reason;
            waDraftStatus.hidden = false;
          }
        });
      }

      const syncSelectedConversationState = () => {
        if (!waList) return;
        const buttons = waList.querySelectorAll('.wa-conv-item');
        buttons.forEach((btn) => {
          const isSelected = btn.getAttribute('data-conversation-id') === activeConversationId && activeConversationId !== '';
          btn.classList.toggle('is-selected', isSelected);
          btn.setAttribute('aria-pressed', isSelected ? 'true' : 'false');
        });
      };

      const renderConversationList = () => {
        const query = waSearchInput ? waSearchInput.value : '';
        const filtered = filterWhatsappConversations(loadedConversations, query);
        const hasQuery = String(query || '').trim().length > 0;

        if (waList) {
          waList.textContent = '';
          filtered.forEach((conv) => {
            const itemBtn = doc.createElement('button');
            itemBtn.type = 'button';
            itemBtn.className = 'wa-conv-item';
            itemBtn.setAttribute('data-conversation-id', conv.id);
            const isSelected = conv.id === activeConversationId && activeConversationId !== '';
            if (isSelected) itemBtn.classList.add('is-selected');
            itemBtn.setAttribute('aria-pressed', isSelected ? 'true' : 'false');

            const avatar = doc.createElement('span');
            avatar.className = 'wa-conv-avatar';
            avatar.setAttribute('aria-hidden', 'true');
            avatar.textContent = conv.avatarInitials || getWhatsappContactInitials(conv.displayLabel);

            const main = doc.createElement('span');
            main.className = 'wa-conv-main';

            const header = doc.createElement('span');
            header.className = 'wa-conv-header';

            const title = doc.createElement('span');
            title.className = 'wa-conv-title';
            title.textContent = conv.displayLabel;

            const timeInfo = formatWhatsappConversationTime(conv.lastInboundAt, conv.updatedAt);
            const timeEl = doc.createElement('time');
            timeEl.className = 'wa-conv-time';
            if (timeInfo.iso) timeEl.setAttribute('datetime', timeInfo.iso);
            timeEl.setAttribute('title', timeInfo.title);
            timeEl.setAttribute('aria-label', timeInfo.title);
            timeEl.textContent = timeInfo.label;

            header.appendChild(title);
            header.appendChild(timeEl);

            const code = doc.createElement('span');
            code.className = 'wa-conv-code';
            code.textContent = conv.maskedCode;

            const meta = doc.createElement('span');
            meta.className = 'wa-conv-meta';
            meta.textContent = `Status: ${conv.status} · Rascunhos pendentes: ${conv.pendingDraftCount} · Somente leitura`;

            main.appendChild(header);
            main.appendChild(code);
            main.appendChild(meta);

            itemBtn.appendChild(avatar);
            itemBtn.appendChild(main);
            itemBtn.addEventListener('click', () => loadConversationHistory(conv));
            waList.appendChild(itemBtn);
          });
          waList.hidden = filtered.length === 0;
        }

        if (waNoResults) {
          waNoResults.hidden = !(hasLoadedInbox && loadedConversations.length > 0 && hasQuery && filtered.length === 0);
        }

        if (waEmpty) {
          const emptyP = waEmpty.querySelector('p');
          if (hasLoadedInbox && emptyP) {
            emptyP.textContent = 'Nenhuma conversa recebida no momento.';
          }
          waEmpty.hidden = loadedConversations.length > 0;
        }
      };

      const loadConversationHistory = async (conv) => {
        if (!waHistoryPanel) return;
        activeConversationId = conv.id;
        syncSelectedConversationState();
        waHistoryPanel.hidden = false;
        if (waHistoryTitle) waHistoryTitle.textContent = `Histórico — ${conv.displayLabel} (${conv.maskedCode})`;
        if (waHistoryMeta) waHistoryMeta.textContent = `Status: ${conv.status} · Ordem cronológica · Envio bloqueado.`;
        if (waHistoryLoading) waHistoryLoading.hidden = false;
        if (waHistoryError) waHistoryError.hidden = true;
        if (waHistoryEmpty) waHistoryEmpty.hidden = true;
        if (waHistoryList) waHistoryList.textContent = '';
        if (waDraftInput) waDraftInput.value = waLocalDrafts.get(conv.id);
        if (waDraftStatus) waDraftStatus.hidden = true;

        try {
          const client = typeof getClient === 'function' ? getClient() : apiClient;
          const detail = await client.getWhatsappConversation(conv.id);
          const normalized = normalizeWhatsappConversationDetail(detail);
          if (waHistoryList) {
            const draftsByTrigger = new Map();
            (Array.isArray(normalized.drafts) ? normalized.drafts : []).forEach((draft) => {
              if (draft.triggerMessageId) draftsByTrigger.set(draft.triggerMessageId, draft);
            });
            normalized.messages.forEach((msg) => {
              const li = doc.createElement('li');
              li.className = `wa-message-item ${msg.direction === 'outbound' ? 'is-outbound' : 'is-inbound'}`;
              const header = doc.createElement('div');
              header.className = 'wa-message-meta';
              const dir = msg.direction === 'outbound' ? 'Saída' : 'Entrada';
              header.textContent = `${dir} · ${msg.timestamp || 'horário indisponível'}`;
              const body = doc.createElement('p');
              body.className = 'wa-message-body';
              body.textContent = msg.body;
              li.appendChild(header);
              li.appendChild(body);
              const linkedDraft = msg.messageId ? draftsByTrigger.get(msg.messageId) : null;
              if (linkedDraft) {
                const draftBox = doc.createElement('div');
                draftBox.className = 'wa-message-draft';
                draftBox.setAttribute('data-draft-id', linkedDraft.draftId);
                const draftMeta = doc.createElement('div');
                draftMeta.className = 'wa-message-meta';
                draftMeta.textContent = `Rascunho vinculado (assistente automatizado · ${linkedDraft.status} · ${linkedDraft.intent || 'geral'} · somente leitura)`;
                const draftText = doc.createElement('p');
                draftText.className = 'wa-message-body';
                draftText.textContent = linkedDraft.draftText;
                draftBox.appendChild(draftMeta);
                draftBox.appendChild(draftText);
                li.appendChild(draftBox);
              }
              waHistoryList.appendChild(li);
            });
          }
          if (waHistoryEmpty) waHistoryEmpty.hidden = normalized.messages.length > 0;
        } catch (err) {
          if (waHistoryErrorText) waHistoryErrorText.textContent = formatFriendlyErrorPtBr(err);
          if (waHistoryError) waHistoryError.hidden = false;
        } finally {
          if (waHistoryLoading) waHistoryLoading.hidden = true;
        }
      };

      if (waCloseHistoryBtn && waHistoryPanel) {
        waCloseHistoryBtn.addEventListener('click', () => {
          waHistoryPanel.hidden = true;
          activeConversationId = '';
          syncSelectedConversationState();
        });
      }

      if (waSearchInput) {
        waSearchInput.addEventListener('input', () => {
          if (!hasLoadedInbox) return;
          renderConversationList();
        });
      }

      if (waDraftForm && waDraftInput) {
        waDraftForm.addEventListener('submit', (event) => {
          event.preventDefault();
          const text = waDraftInput.value.trim();
          if (activeConversationId) {
            if (text) {
              waLocalDrafts.set(activeConversationId, text);
            } else {
              waLocalDrafts.clear(activeConversationId);
            }
          }
          if (waDraftStatus) {
            waDraftStatus.textContent = text
              ? 'Rascunho salvo localmente para revisão humana. Nenhuma mensagem foi enviada.'
              : 'Rascunho local limpo. Nenhuma mensagem foi enviada.';
            waDraftStatus.hidden = false;
          }
        });
      }

      const loadWhatsappShadow = async () => {
        if (waLoading) waLoading.hidden = false;
        if (waError) waError.hidden = true;
        if (waEmpty) waEmpty.hidden = true;
        if (waNoResults) waNoResults.hidden = true;
        if (waList) waList.hidden = true;
        try {
          const client = typeof getClient === 'function' ? getClient() : apiClient;
          const payload = await client.listWhatsappConversations({});
          const snapshot = normalizeWhatsappShadowInbox(payload);
          loadedConversations = snapshot.conversations;
          hasLoadedInbox = true;
          renderConversationList();
          if (waStatus) {
            waStatus.textContent = `Modo sombra (somente leitura): ${snapshot.count} conversa(s) recebida(s). Envio WhatsApp desligado.`;
          }
        } catch (err) {
          loadedConversations = [];
          hasLoadedInbox = false;
          if (waErrorText) waErrorText.textContent = formatFriendlyErrorPtBr(err);
          if (waError) waError.hidden = false;
        } finally {
          if (waLoading) waLoading.hidden = true;
        }
      };

      btnRefreshWhatsappShadow.addEventListener('click', loadWhatsappShadow);
      refreshWhatsappHook = loadWhatsappShadow;
    }

    // Front 4 (V4): Owner-only integrations vault — 12 fixed fields (AGORA / DEPOIS), write-only, no step-up, Svitlo modal.
    const VAULT_FIXED_FIELDS = [
      // AGORA — WhatsApp (2x2 grid)
      { group: 'agora', integration: 'whatsapp_meta', integrationTitle: 'WhatsApp', fieldName: 'verify_token', label: 'Token de verificação', whereToGet: 'Meta for Developers → App → WhatsApp → Configuração → Webhook → Token de verificação.' },
      { group: 'agora', integration: 'whatsapp_meta', integrationTitle: 'WhatsApp', fieldName: 'app_secret', label: 'Segredo do app', whereToGet: 'Meta for Developers → App → Configurações básicas → Chave secreta do aplicativo.' },
      { group: 'agora', integration: 'whatsapp_meta', integrationTitle: 'WhatsApp', fieldName: 'access_token', label: 'Token de acesso', whereToGet: 'Meta Business Suite → Usuários do sistema → Gerar token permanente para WhatsApp Business.' },
      { group: 'agora', integration: 'whatsapp_meta', integrationTitle: 'WhatsApp', fieldName: 'phone_number_id', label: 'ID do número', whereToGet: 'Meta for Developers → App → WhatsApp → Configuração da API → ID do número de telefone.' },
      // DEPOIS — Demais integrações
      { group: 'depois', integration: 'infinitepay', integrationTitle: 'InfinitePay', fieldName: 'handle', label: 'InfinitePay Handle', whereToGet: 'InfinitePay → App ou painel web → Seu identificador público (handle/InfiniteTag).' },
      { group: 'depois', integration: 'infinitepay', integrationTitle: 'InfinitePay', fieldName: 'api_key', label: 'Chave da API InfinitePay', whereToGet: 'InfinitePay → Conta Web ou App → Configurações do Checkout → ligar "Habilitar checkout integrado" → criar API Key na mesma conta CNPJ do handle pedroluisalmeida. A chave começa com inchk_, aparece uma vez só — cole direto aqui e nunca mande pelo chat. Somente escrita (nunca exibida após salvar).' },
      { group: 'depois', integration: 'autentique', integrationTitle: 'Autentique', fieldName: 'api_token', label: 'Autentique Token', whereToGet: 'Autentique → Configurações → API → Gerar token de acesso. Checklist documental do webhook: campos reais Nome, URL (POST /api/booking/webhooks/autentique), formato JSON, escopo Documento e evento document.finished (sem campo "inativo"). Autenticação Pro desativada e sem segredo por enquanto. No backend, a rota POST /api/booking/webhooks/autentique mantém TODO de header HMAC e gate AUTENTIQUE_ENABLED=false (zero alteração de backend).' },
      { group: 'depois', integration: 'google_calendar', integrationTitle: 'Google Calendar', fieldName: 'client_id', label: 'Calendar ID', whereToGet: 'Google Cloud Console → APIs e serviços → Credenciais → OAuth 2.0 Client ID.' },
      { group: 'depois', integration: 'google_calendar', integrationTitle: 'Google Calendar', fieldName: 'client_secret', label: 'Calendar Segredo', whereToGet: 'Google Cloud Console → APIs e serviços → Credenciais → Chave secreta do cliente OAuth.' },
      { group: 'depois', integration: 'google_calendar', integrationTitle: 'Google Calendar', fieldName: 'refresh_token', label: 'Calendar Refresh', whereToGet: 'OAuth 2.0 Playground ou fluxo de consentimento com escopo Google Calendar (offline).' },
      { group: 'depois', integration: 'postpone', integrationTitle: 'Postpone', fieldName: 'api_token', label: 'Postpone Token', whereToGet: 'Postpone → Configurações da conta → API → Token de acesso.' },
      { group: 'depois', integration: 'ai', integrationTitle: 'IA', fieldName: 'api_key', label: 'IA Chave', whereToGet: 'Painel do provedor de IA configurado → API Keys → Criar nova chave.' }
    ];

    const vaultAgoraContainer = doc.getElementById('vault-group-agora');
    const vaultDepoisContainer = doc.getElementById('vault-group-depois');
    const btnVaultTest = doc.getElementById('btn-vault-test-readonly');
    const vaultModal = doc.getElementById('vault-modal');
    const vaultModalTitle = doc.getElementById('vault-modal-title');
    const vaultModalBody = doc.getElementById('vault-modal-body');
    const vaultModalActions = doc.getElementById('vault-modal-actions');
    const vaultModalClose = doc.getElementById('vault-modal-close');

    if (vaultAgoraContainer || vaultDepoisContainer || btnVaultTest) {
      const vaultSuccess = doc.getElementById('vault-action-success');
      const vaultSuccessText = doc.getElementById('vault-action-success-text');
      const vaultError = doc.getElementById('vault-action-error');
      const vaultErrorText = doc.getElementById('vault-action-error-text');
      const badgeMap = new Map();
      let modalDestructive = false;
      let lastFocusedBeforeModal = null;

      const showVaultSuccess = (msg) => {
        if (vaultError) vaultError.hidden = true;
        if (vaultSuccessText) vaultSuccessText.textContent = msg;
        if (vaultSuccess) vaultSuccess.hidden = false;
      };

      const showVaultError = (msg) => {
        if (vaultSuccess) vaultSuccess.hidden = true;
        if (vaultErrorText) vaultErrorText.textContent = msg;
        if (vaultError) vaultError.hidden = false;
      };

      const getModalFocusableElements = () => {
        if (!vaultModal) return [];
        const selector = 'button:not([disabled]), [href], input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';
        return Array.from(vaultModal.querySelectorAll(selector));
      };

      const restoreModalFocus = () => {
        if (
          lastFocusedBeforeModal &&
          lastFocusedBeforeModal.isConnected !== false &&
          typeof lastFocusedBeforeModal.focus === 'function'
        ) {
          lastFocusedBeforeModal.focus();
        }
        lastFocusedBeforeModal = null;
      };

      const closeVaultModal = () => {
        if (!vaultModal) return;
        modalDestructive = false;
        if (typeof vaultModal.close === 'function' && vaultModal.open) {
          vaultModal.close();
        } else {
          vaultModal.removeAttribute('open');
        }
        restoreModalFocus();
      };

      const openVaultModal = ({ title, bodyText, destructive = false, actions = [] }) => {
        if (!vaultModal || !vaultModalTitle || !vaultModalBody || !vaultModalActions) return;
        const alreadyOpen = Boolean(vaultModal.open || vaultModal.hasAttribute('open'));
        if (!alreadyOpen) {
          lastFocusedBeforeModal = doc.activeElement;
        }
        modalDestructive = destructive;
        vaultModalTitle.textContent = title;
        vaultModalBody.textContent = bodyText;
        vaultModalActions.textContent = '';
        actions.forEach((act) => {
          const btn = doc.createElement('button');
          btn.type = 'button';
          btn.className = act.className || 'btn';
          btn.textContent = act.label;
          btn.addEventListener('click', act.onClick);
          vaultModalActions.appendChild(btn);
        });
        if (!alreadyOpen) {
          if (typeof vaultModal.showModal === 'function') {
            try {
              vaultModal.showModal();
            } catch (_err) {
              vaultModal.setAttribute('open', '');
            }
          } else {
            vaultModal.setAttribute('open', '');
          }
        }
        if (vaultModalClose && typeof vaultModalClose.focus === 'function') {
          vaultModalClose.focus();
        } else {
          const focusables = getModalFocusableElements();
          if (focusables.length > 0 && typeof focusables[0].focus === 'function') {
            focusables[0].focus();
          }
        }
      };

      if (vaultModalClose) {
        vaultModalClose.addEventListener('click', closeVaultModal);
      }
      if (vaultModal) {
        vaultModal.addEventListener('click', (event) => {
          if (event.target === vaultModal && !modalDestructive) {
            closeVaultModal();
          }
        });
        vaultModal.addEventListener('keydown', (event) => {
          if (event.key === 'Escape') {
            event.preventDefault();
            closeVaultModal();
            return;
          }
          if (event.key === 'Tab') {
            const focusables = getModalFocusableElements();
            if (focusables.length === 0) {
              event.preventDefault();
              return;
            }
            const first = focusables[0];
            const last = focusables[focusables.length - 1];
            const active = doc.activeElement;
            if (event.shiftKey) {
              if (active === first || !vaultModal.contains(active)) {
                event.preventDefault();
                last.focus();
              }
            } else if (active === last || !vaultModal.contains(active)) {
              event.preventDefault();
              first.focus();
            }
          }
        });
        vaultModal.addEventListener('cancel', (event) => {
          event.preventDefault();
          closeVaultModal();
        });
        vaultModal.addEventListener('close', () => {
          modalDestructive = false;
          restoreModalFocus();
        });
      }

      const vaultStatusMeta = doc.getElementById('vault-status-meta');
      const cardControlMap = new Map();
      let vaultLoaded = false;

      const updateVaultCounts = (statusErrorLabel = '') => {
        if (!vaultStatusMeta) return;
        const total = VAULT_FIXED_FIELDS.length;
        let configuredCount = 0;
        cardControlMap.forEach((ctrl) => {
          if (ctrl.state === 'CONFIGURED') configuredCount += 1;
        });
        if (!vaultLoaded && !statusErrorLabel) {
          vaultStatusMeta.textContent = `${total} campos fixos somente escrita (carregando status…). A API exibe apenas CONFIGURADO, FALTANDO ou erro explícito de consulta. Todos os portões de envio, cobrança e publicação permanecem desligados.`;
          return;
        }
        if (!vaultLoaded && statusErrorLabel) {
          vaultStatusMeta.textContent = `${total} campos fixos somente escrita (status não confirmado · ${statusErrorLabel}). Não foi possível confirmar os campos no cofre.`;
          return;
        }
        const configuredText = `${configuredCount}/${total} ${configuredCount === 1 ? 'configurado' : 'configurados'}`;
        if (statusErrorLabel) {
          vaultStatusMeta.textContent = `${total} campos fixos somente escrita (${configuredText} · ${statusErrorLabel}). Os campos já confirmados foram preservados; não foi possível confirmar o restante.`;
        } else {
          vaultStatusMeta.textContent = `${total} campos fixos somente escrita (${configuredText}). A API exibe apenas CONFIGURADO, FALTANDO ou erro explícito de consulta. Todos os portões de envio, cobrança e publicação permanecem desligados.`;
        }
      };

      const syncSaveButtonState = (ctrl) => {
        if (!ctrl || !ctrl.saveBtn) return;
        const hasValue = Boolean(ctrl.input && String(ctrl.input.value || '').trim());
        ctrl.saveBtn.disabled = !sessionState.authenticated || !hasValue;
      };

      const applyCardState = (ctrl, nextState, badgeText) => {
        ctrl.state = nextState;
        const isConfigured = nextState === 'CONFIGURED';
        const isLoading = nextState === 'LOADING';
        const isError = nextState === 'ERROR';
        const isUnauth = nextState === 'UNAUTHENTICATED';
        ctrl.badge.textContent = badgeText;
        ctrl.badge.classList.toggle('is-loading', isLoading);
        ctrl.badge.classList.toggle('is-configured', isConfigured);
        ctrl.badge.classList.toggle('is-missing', nextState === 'MISSING');
        ctrl.badge.classList.toggle('is-error', isError);
        ctrl.badge.classList.toggle('is-unauthenticated', isUnauth);
        ctrl.card.classList.toggle('is-collapsed', isConfigured && !ctrl.editing);
        if (ctrl.editorWrap) {
          ctrl.editorWrap.hidden = !ctrl.editing;
        }
        if (ctrl.editBtn) {
          ctrl.editBtn.hidden = ctrl.editing;
          ctrl.editBtn.textContent = isConfigured ? 'Editar' : 'Configurar';
        }
        if (ctrl.cancelEditBtn) {
          ctrl.cancelEditBtn.hidden = !ctrl.editing;
        }
        if (ctrl.removeBtn) {
          ctrl.removeBtn.hidden = !isConfigured;
          ctrl.removeBtn.disabled = !sessionState.authenticated || !isConfigured;
        }
        syncSaveButtonState(ctrl);
      };

      const updateBadgeStatus = (integration, fieldName, statusRaw) => {
        const key = `${integration}:${fieldName}`;
        const badge = badgeMap.get(key);
        const ctrl = cardControlMap.get(key);
        const upper = String(statusRaw || '').toUpperCase();
        const isConfigured = upper === 'CONFIGURED';
        if (ctrl) {
          if (isConfigured) {
            ctrl.editing = false;
            if (ctrl.input) ctrl.input.value = '';
            applyCardState(ctrl, 'CONFIGURED', 'CONFIGURADO');
          } else {
            applyCardState(ctrl, 'MISSING', 'FALTANDO');
          }
        } else if (badge) {
          badge.textContent = isConfigured ? 'CONFIGURADO' : 'FALTANDO';
          badge.classList.toggle('is-configured', isConfigured);
          badge.classList.toggle('is-missing', !isConfigured);
        }
        updateVaultCounts();
      };

      let vaultCsrfToken = '';
      const clearVaultCsrfToken = () => {
        vaultCsrfToken = '';
      };
      clearVaultCsrfHook = clearVaultCsrfToken;
      const logoutBtnForVault = doc.getElementById('btn-logout');
      if (logoutBtnForVault) {
        logoutBtnForVault.addEventListener('click', clearVaultCsrfToken);
      }

      const classifyVaultError = (err) => {
        const status = Number(err?.status || 0);
        if (status === 401 || status === 403) {
          return {
            state: 'UNAUTHENTICATED',
            badge: `SEM SESSÃO (${status})`,
            summary: `SEM SESSÃO (HTTP ${status})`,
            message: `Sessão ausente ou expirada ao consultar o cofre (HTTP ${status}). Faça login novamente antes de concluir que os campos estão faltando.`
          };
        }
        if (status > 0) {
          return {
            state: 'ERROR',
            badge: `FALHA AO CONSULTAR (${status})`,
            summary: `FALHA AO CONSULTAR (HTTP ${status})`,
            message: `Falha ao consultar o cofre (HTTP ${status}). Os campos não foram marcados como FALTANDO porque a consulta não respondeu com sucesso.`
          };
        }
        return {
          state: 'ERROR',
          badge: 'FALHA AO CONSULTAR',
          summary: 'FALHA AO CONSULTAR (rede/URL base)',
          message: 'Falha de rede ou URL base indisponível ao consultar o cofre. Os campos não foram marcados como FALTANDO.'
        };
      };

      const refreshVaultStatuses = async () => {
        try {
          const client = typeof getClient === 'function' ? getClient() : apiClient;
          const payload = await client.listVaultStatus();
          if (payload && typeof payload.csrf_token === 'string' && payload.csrf_token.trim()) {
            vaultCsrfToken = payload.csrf_token.trim();
          }
          const entries = Array.isArray(payload?.entries) ? payload.entries : [];
          const seenKeys = new Set();
          entries.forEach((raw) => {
            const item = maskVaultStatus(raw);
            const key = `${item.integration}:${item.fieldName}`;
            if (cardControlMap.has(key)) {
              seenKeys.add(key);
              updateBadgeStatus(item.integration, item.fieldName, item.status);
            }
          });
          cardControlMap.forEach((ctrl, key) => {
            if (!seenKeys.has(key)) {
              applyCardState(ctrl, 'MISSING', 'FALTANDO');
            }
          });
          vaultLoaded = true;
          updateVaultCounts();
        } catch (err) {
          if (err && (err.status === 401 || err.status === 403)) {
            clearVaultCsrfToken();
            sessionState.authenticated = false;
            sessionState.user = null;
            syncSensitiveButtonsState(false);
          }
          const classified = classifyVaultError(err);
          cardControlMap.forEach((ctrl) => {
            if (ctrl.state === 'CONFIGURED') {
              return;
            }
            applyCardState(ctrl, classified.state, classified.badge);
          });
          updateVaultCounts(classified.summary);
          showVaultError(classified.message);
        }
      };

      const resolveVaultCsrfToken = async () => {
        const meta = (doc.querySelector('meta[name="csrf-token"]')?.getAttribute('content') || '').trim();
        if (meta) return meta;
        if (vaultCsrfToken) return vaultCsrfToken;
        await refreshVaultStatuses();
        return vaultCsrfToken;
      };

      const createVaultFieldCard = (def) => {
        const card = doc.createElement('article');
        card.className = 'vault-field-card';
        card.dataset.integration = def.integration;
        card.dataset.fieldName = def.fieldName;

        const integrationHeading = doc.createElement('p');
        integrationHeading.className = 'vault-integration-title';
        integrationHeading.textContent = def.integrationTitle || def.integration;

        const header = doc.createElement('div');
        header.className = 'vault-field-header';
        const labelWrap = doc.createElement('div');
        labelWrap.className = 'vault-field-label-wrap';
        const label = doc.createElement('label');
        label.className = 'vault-field-label';
        const inputId = `vault-input-${def.integration}-${def.fieldName}`;
        label.setAttribute('for', inputId);
        label.textContent = def.label;
        const code = doc.createElement('code');
        code.className = 'vault-field-code';
        code.textContent = def.fieldName;
        labelWrap.appendChild(label);
        labelWrap.appendChild(code);
        header.appendChild(labelWrap);

        const metaRow = doc.createElement('div');
        metaRow.className = 'vault-field-meta-row';
        const whereBtn = doc.createElement('button');
        whereBtn.type = 'button';
        whereBtn.className = 'vault-where-btn';
        whereBtn.textContent = 'Onde pegar';
        whereBtn.addEventListener('click', () => {
          openVaultModal({
            title: `Onde pegar: ${def.label}`,
            bodyText: def.whereToGet,
            destructive: false,
            actions: [
              { label: 'Fechar', className: 'btn btn-primary', onClick: closeVaultModal }
            ]
          });
        });

        const badge = doc.createElement('span');
        badge.className = 'vault-status-badge is-loading';
        badge.textContent = 'CARREGANDO';
        badgeMap.set(`${def.integration}:${def.fieldName}`, badge);

        metaRow.appendChild(whereBtn);
        metaRow.appendChild(badge);

        const editorWrap = doc.createElement('div');
        editorWrap.className = 'vault-field-editor';
        editorWrap.hidden = true;

        const input = doc.createElement('input');
        input.id = inputId;
        input.type = 'password';
        input.className = 'vault-field-input';
        input.autocomplete = 'new-password';
        input.placeholder = 'Somente escrita (nunca exibido)';

        const actions = doc.createElement('div');
        actions.className = 'vault-field-actions';

        const editBtn = doc.createElement('button');
        editBtn.type = 'button';
        editBtn.className = 'btn btn-vault-edit';
        editBtn.textContent = 'Configurar';
        editBtn.hidden = false;
        registerSensitiveButton(editBtn);

        const cancelEditBtn = doc.createElement('button');
        cancelEditBtn.type = 'button';
        cancelEditBtn.className = 'btn btn-vault-cancel';
        cancelEditBtn.textContent = 'Fechar edição';
        cancelEditBtn.hidden = true;

        const saveBtn = doc.createElement('button');
        saveBtn.type = 'button';
        saveBtn.className = 'btn btn-primary';
        saveBtn.textContent = 'Salvar';
        saveBtn.title = 'Requer valor preenchido e sessão ativa';
        saveBtn.disabled = true;
        const executeSave = async (secretValue) => {
          try {
            const client = typeof getClient === 'function' ? getClient() : apiClient;
            const csrfToken = await resolveVaultCsrfToken();
            if (!csrfToken) {
              showVaultError('Não foi possível obter o token CSRF da sessão. Recarregue o painel.');
              return;
            }
            await client.upsertVaultSecret(
              buildVaultWritePayload(def.integration, def.fieldName, secretValue),
              csrfToken
            );
            updateBadgeStatus(def.integration, def.fieldName, 'CONFIGURED');
            showVaultSuccess(`${def.label} (${def.fieldName}) salvo com criptografia AEAD. Campo limpo.`);
          } catch (err) {
            showVaultError(formatFriendlyErrorPtBr(err));
          }
        };

        saveBtn.addEventListener('click', async () => {
          const secretValue = input.value;
          input.value = '';
          syncSaveButtonState(ctrl);
          if (!secretValue || !secretValue.trim()) {
            showVaultError(`Informe um valor para ${def.label} (${def.fieldName}) antes de salvar.`);
            return;
          }
          if (badge.textContent === 'CONFIGURADO') {
            openVaultModal({
              title: `Substituir ${def.label}?`,
              bodyText: `Este campo já está CONFIGURADO. Confirmar a substituição gravará o novo valor criptografado de ${def.integration} · ${def.fieldName} e registrará a auditoria sem valores secretos.`,
              destructive: true,
              actions: [
                { label: 'Cancelar', className: 'btn', onClick: closeVaultModal },
                {
                  label: 'Confirmar substituição',
                  className: 'btn btn-primary',
                  onClick: async () => {
                    closeVaultModal();
                    await executeSave(secretValue);
                  }
                }
              ]
            });
            return;
          }
          await executeSave(secretValue);
        });

        const removeBtn = doc.createElement('button');
        removeBtn.type = 'button';
        removeBtn.className = 'btn btn-danger-outline btn-vault-remove';
        removeBtn.textContent = 'Remover';
        removeBtn.title = 'Disponível apenas para campos configurados';
        removeBtn.hidden = true;
        removeBtn.disabled = true;
        removeBtn.addEventListener('click', () => {
          openVaultModal({
            title: `Remover ${def.label}?`,
            bodyText: `Esta ação removerá o valor salvo de ${def.integration} · ${def.fieldName}. A auditoria será registrada sem valores secretos.`,
            destructive: true,
            actions: [
              { label: 'Cancelar', className: 'btn', onClick: closeVaultModal },
              {
                label: 'Confirmar remoção',
                className: 'btn btn-danger-outline',
                onClick: async () => {
                  closeVaultModal();
                  input.value = '';
                  syncSaveButtonState(ctrl);
                  try {
                    const client = typeof getClient === 'function' ? getClient() : apiClient;
                    const csrfToken = await resolveVaultCsrfToken();
                    if (!csrfToken) {
                      showVaultError('Não foi possível obter o token CSRF da sessão. Recarregue o painel.');
                      return;
                    }
                    await client.deleteVaultSecret(def.integration, def.fieldName, csrfToken);
                    updateBadgeStatus(def.integration, def.fieldName, 'MISSING');
                    showVaultSuccess(`${def.label} (${def.fieldName}) removido do cofre.`);
                  } catch (err) {
                    showVaultError(formatFriendlyErrorPtBr(err));
                  }
                }
              }
            ]
          });
        });

        actions.appendChild(saveBtn);
        actions.appendChild(removeBtn);
        actions.appendChild(cancelEditBtn);

        editorWrap.appendChild(input);
        editorWrap.appendChild(actions);

        const ctrl = {
          card,
          badge,
          editorWrap,
          input,
          editBtn,
          cancelEditBtn,
          saveBtn,
          removeBtn,
          state: 'LOADING',
          editing: false
        };
        cardControlMap.set(`${def.integration}:${def.fieldName}`, ctrl);

        input.addEventListener('input', () => {
          syncSaveButtonState(ctrl);
        });

        editBtn.addEventListener('click', () => {
          cardControlMap.forEach((other) => {
            if (other !== ctrl && other.editing) {
              other.editing = false;
              if (other.input) other.input.value = '';
              applyCardState(other, other.state, other.badge.textContent);
            }
          });
          ctrl.editing = true;
          applyCardState(ctrl, ctrl.state, ctrl.badge.textContent);
          input.focus();
        });

        cancelEditBtn.addEventListener('click', () => {
          ctrl.editing = false;
          input.value = '';
          applyCardState(ctrl, ctrl.state, ctrl.badge.textContent);
        });

        card.appendChild(integrationHeading);
        card.appendChild(header);
        card.appendChild(metaRow);
        card.appendChild(editBtn);
        card.appendChild(editorWrap);

        if (def.integration === 'infinitepay' && def.fieldName === 'api_key') {
          const testLinkBtn = doc.createElement('button');
          testLinkBtn.type = 'button';
          testLinkBtn.id = 'btn-vault-infinitepay-test-link';
          testLinkBtn.className = 'btn btn-vault-test-link';
          testLinkBtn.textContent = 'Gerar link de teste R$ 1,00 (requer portões ligados)';
          testLinkBtn.title = 'Bloqueado enquanto os portões de cobrança estiverem desligados.';
          testLinkBtn.disabled = true;
          testLinkBtn.setAttribute('aria-disabled', 'true');

          const resultBox = doc.createElement('div');
          resultBox.className = 'vault-test-link-result';
          resultBox.hidden = true;

          const urlCode = doc.createElement('code');
          urlCode.className = 'vault-test-link-url';
          urlCode.textContent = '';

          const resultActions = doc.createElement('div');
          resultActions.className = 'vault-field-actions';

          let currentTestLinkUrl = '';

          const copyBtn = doc.createElement('button');
          copyBtn.type = 'button';
          copyBtn.className = 'btn';
          copyBtn.textContent = 'Copiar link';
          copyBtn.hidden = true;
          copyBtn.disabled = true;
          copyBtn.addEventListener('click', async () => {
            if (!currentTestLinkUrl || !isValidHttpsUrl(currentTestLinkUrl)) {
              return;
            }
            if (typeof navigator !== 'undefined' && navigator.clipboard && typeof navigator.clipboard.writeText === 'function') {
              try {
                await navigator.clipboard.writeText(currentTestLinkUrl);
                showVaultSuccess('Link de teste R$ 1,00 copiado para a área de transferência.');
              } catch (_err) {
                showVaultError('Não foi possível copiar o link automaticamente. Copie o endereço exibido.');
              }
            } else {
              showVaultError('Cópia automática indisponível neste navegador. Copie o endereço exibido.');
            }
          });

          const openLink = doc.createElement('a');
          openLink.className = 'btn';
          openLink.target = '_blank';
          openLink.rel = 'noopener noreferrer';
          openLink.textContent = 'Abrir link';
          openLink.hidden = true;

          resultActions.appendChild(copyBtn);
          resultActions.appendChild(openLink);
          resultBox.appendChild(urlCode);
          resultBox.appendChild(resultActions);

          let inFlight = false;
          const executeTestLink = async () => {
            if (inFlight) {
              return;
            }
            inFlight = true;
            testLinkBtn.disabled = true;
            testLinkBtn.textContent = 'Gerando link...';
            try {
              const client = typeof getClient === 'function' ? getClient() : apiClient;
              const csrfToken = await resolveVaultCsrfToken();
              if (!csrfToken) {
                showVaultError('Não foi possível obter o token CSRF da sessão. Recarregue o painel.');
                return;
              }
              const res = await client.createInfinitePayTestLink(csrfToken);
              if (!res || !isValidHttpsUrl(res.url)) {
                currentTestLinkUrl = '';
                urlCode.textContent = '';
                urlCode.removeAttribute('title');
                openLink.removeAttribute('href');
                copyBtn.hidden = true;
                copyBtn.disabled = true;
                openLink.hidden = true;
                resultBox.hidden = true;
                showVaultError('Resposta inválida ao gerar link de teste R$ 1,00.');
                return;
              }
              currentTestLinkUrl = String(res.url).trim();
              urlCode.textContent = currentTestLinkUrl;
              urlCode.title = currentTestLinkUrl;
              openLink.href = currentTestLinkUrl;
              copyBtn.hidden = false;
              copyBtn.disabled = false;
              openLink.hidden = false;
              resultBox.hidden = false;
              showVaultSuccess('Link de teste R$ 1,00 gerado. Nenhum envio automático foi feito.');
            } catch (err) {
              showVaultError(formatInfinitePayTestLinkError(err));
            } finally {
              inFlight = false;
              testLinkBtn.disabled = true;
              testLinkBtn.setAttribute('aria-disabled', 'true');
              testLinkBtn.textContent = 'Gerar link de teste R$ 1,00 (requer portões ligados)';
            }
          };

          testLinkBtn.addEventListener('click', () => {
            if (testLinkBtn.disabled || inFlight) {
              return;
            }
            openVaultModal({
              title: 'Gerar link de teste R$ 1,00?',
              bodyText: 'Esta ação gera um link real de R$ 1,00 na InfinitePay para validação do proprietário. Nenhum envio automático será feito a clientes e os gates gerais permanecem desligados.',
              destructive: true,
              actions: [
                { label: 'Cancelar', className: 'btn', onClick: closeVaultModal },
                {
                  label: 'Confirmar link R$ 1,00',
                  className: 'btn btn-primary',
                  onClick: async () => {
                    closeVaultModal();
                    await executeTestLink();
                  }
                }
              ]
            });
          });

          card.appendChild(testLinkBtn);
          card.appendChild(resultBox);
        }

        return card;
      };

      VAULT_FIXED_FIELDS.forEach((def) => {
        const container = def.group === 'agora' ? vaultAgoraContainer : vaultDepoisContainer;
        if (container) {
          container.appendChild(createVaultFieldCard(def));
        }
      });
      syncVaultButtonsHook = () => {
        cardControlMap.forEach((ctrl) => {
          const isConfigured = ctrl.state === 'CONFIGURED';
          if (ctrl.removeBtn) {
            ctrl.removeBtn.hidden = !isConfigured;
            ctrl.removeBtn.disabled = !sessionState.authenticated || !isConfigured;
          }
          syncSaveButtonState(ctrl);
        });
      };
      syncVaultButtonsHook();
      updateVaultCounts();

      if (btnVaultTest) {
        btnVaultTest.addEventListener('click', () => {
          openVaultModal({
            title: 'Testar presença no cofre?',
            bodyText: 'Este teste verifica apenas se os registros existem no banco local. Não valida no provedor externo, não envia mensagens e não gera cobranças.',
            destructive: false,
            actions: [
              { label: 'Cancelar', className: 'btn', onClick: closeVaultModal },
              {
                label: 'Confirmar teste',
                className: 'btn btn-primary',
                onClick: async () => {
                  closeVaultModal();
                  try {
                    const client = typeof getClient === 'function' ? getClient() : apiClient;
                    await client.testVaultConnectionReadOnly('whatsapp_meta');
                    showVaultSuccess('Teste de presença concluído (não valida no provedor, zero envio, zero cobrança).');
                  } catch (err) {
                    showVaultError(formatFriendlyErrorPtBr(err));
                  }
                }
              }
            ]
          });
        });
      }

      refreshVaultHook = refreshVaultStatuses;
      if (sessionState.authenticated) {
        refreshVaultStatuses();
      }
    }
  }

  /*
  [PT-BR]: Helpers puros de guarda Tailscale/sessão (defesa em profundidade no navegador apenas; a aplicação real do Tailscale deve ocorrer no proxy reverso/firewall).
  [EN-GB]: Pure Tailscale/session guard helpers (browser defense-in-depth only; real Tailscale enforcement must sit at the reverse proxy/firewall).
  [AI-CTX]:
  @llm-context: Non-breaking access guard helpers in assets/js/dashboard.js.
  @llm-invariant: Browser checks are defense-in-depth only and never replace reverse proxy/firewall or server-side HttpOnly session/RBAC enforcement.
  @llm-security: Recognizes loopback, *.ts.net MagicDNS, and 100.64.0.0/10 CGNAT Tailscale hosts without embedding secrets.
  */
  function isLocalOrTailscaleHost(hostname) {
    const raw = String(hostname || '').trim().toLowerCase();
    if (!raw) {
      return false;
    }
    const clean = raw.replace(/^\[|\]$/g, '');
    if (clean === 'localhost' || clean === '127.0.0.1' || clean === '::1') {
      return true;
    }
    if (clean.endsWith('.ts.net')) {
      return true;
    }
    const ipv4 = /^(\d{1,3})\.(\d{1,3})\.(\d{1,3})\.(\d{1,3})$/.exec(clean);
    if (ipv4) {
      const a = Number(ipv4[1]);
      const b = Number(ipv4[2]);
      const c = Number(ipv4[3]);
      const d = Number(ipv4[4]);
      if (a <= 255 && b <= 255 && c <= 255 && d <= 255) {
        return a === 100 && b >= 64 && b <= 127;
      }
    }
    return false;
  }

  function evaluateAdminAccessGuard(options) {
    const opts = options && typeof options === 'object' ? options : {};
    const hostAllowed = isLocalOrTailscaleHost(opts.hostname);
    const hasSession = Boolean(opts.user && opts.user.username);
    const enforcementNote = 'Defense-in-depth only; real Tailscale enforcement must sit at reverse proxy/firewall.';
    if (!hostAllowed) {
      return {
        allowed: false,
        reason: 'non_tailscale_host',
        hostAllowed: false,
        hasSession,
        enforcementNote
      };
    }
    if (!hasSession) {
      return {
        allowed: false,
        reason: 'missing_session',
        hostAllowed: true,
        hasSession: false,
        enforcementNote
      };
    }
    return {
      allowed: true,
      reason: 'ok',
      hostAllowed: true,
      hasSession: true,
      enforcementNote
    };
  }

  const ROLE_LABELS_PT_BR = {
    owner: 'Proprietário',
    member: 'Membro',
    viewer: 'Visualizador'
  };

  function formatRoleLabelPtBr(role) {
    const key = String(role || '').trim().toLowerCase();
    return ROLE_LABELS_PT_BR[key] || 'Não identificado';
  }

  function canPerformAdminAction(role, scope, action) {
    const r = String(role || '').trim().toLowerCase();
    const s = String(scope || '').trim().toLowerCase();
    const a = String(action || 'read').trim().toLowerCase();
    if (r !== 'owner' && r !== 'member' && r !== 'viewer') {
      return false;
    }
    if (s === 'users' || s === 'catalog' || s === 'audit') {
      return r === 'owner';
    }
    if (s === 'jobs' || s === 'booking' || s === 'finance' || s === 'study') {
      if (a === 'read') {
        return true;
      }
      return r === 'owner' || r === 'member';
    }
    return false;
  }

  /*
  [PT-BR]: Fila manual assistida de fallback para o Postpone (auto-publicação desativada; contas isoladas; ordem de aprovação fixa).
  [EN-GB]: Manual-assisted Postpone fallback draft queue helper (auto-publish hard-disabled; isolated accounts; fixed approval order).
  [AI-CTX]:
  @llm-context: Postpone fallback draft helper in assets/js/dashboard.js (zero API tokens in frontend).
  @llm-invariant: @tenorio.fot.br is excluded from draft destination inputs; approval order is always image -> text -> account -> schedule; autoPublish is always false.
  */
  const POSTPONE_ACCOUNTS = Object.freeze([
    '@espectroipe',
    '@loading.psi',
    '@inhain_pedro'
  ]);
  const POSTPONE_APPROVAL_ORDER = Object.freeze(['image', 'text', 'account', 'schedule']);

  function createPostponeFallbackDraft(input) {
    const src = input && typeof input === 'object' ? input : {};
    const account = String(src.account || '').trim().toLowerCase();
    const allowed = POSTPONE_ACCOUNTS.includes(account);
    const inboundOnly = account === '@tenorio.fot.br';
    return {
      account: allowed ? account : '',
      inboundOnly,
      approvedOrder: POSTPONE_APPROVAL_ORDER.slice(),
      publishMode: 'MANUAL_ASSISTED_QUEUE',
      autoPublish: false,
      apiFallback: true,
      validAccount: allowed
    };
  }

  function validateFutureScheduleDate(rawSchedule, nowMs) {
    const text = String(rawSchedule || '').trim();
    if (!text) {
      return { valid: true, error: '' };
    }
    const localMatch = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?$/.exec(text);
    const parsedMs = localMatch
      ? new Date(
          Number(localMatch[1]),
          Number(localMatch[2]) - 1,
          Number(localMatch[3]),
          Number(localMatch[4]),
          Number(localMatch[5]),
          Number(localMatch[6] || 0)
        ).getTime()
      : Date.parse(text);
    if (!Number.isFinite(parsedMs)) {
      return { valid: false, error: 'Informe uma data/hora válida para a previsão de agenda.' };
    }
    const refMs = typeof nowMs === 'number' && Number.isFinite(nowMs) ? nowMs : Date.now();
    if (parsedMs <= refMs) {
      return { valid: false, error: 'A previsão de agenda deve ser uma data futura.' };
    }
    return { valid: true, error: '' };
  }

  function validateSocialDraftStepOrder(approvals) {
    const src = approvals && typeof approvals === 'object' ? approvals : {};
    let blocked = false;
    for (const step of POSTPONE_APPROVAL_ORDER) {
      const checked = Boolean(src[step]);
      if (checked && blocked) {
        return {
          valid: false,
          missingBefore: step,
          error: 'Siga a ordem obrigatória de aprovação: 1) imagem, 2) texto, 3) conta, 4) agenda.'
        };
      }
      if (!checked) {
        blocked = true;
      }
    }
    return { valid: true, missingBefore: null, error: '' };
  }

  function formatFriendlyErrorPtBr(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    if (status === 401) {
      return 'Usuário ou senha inválidos, ou sessão expirada. Entre novamente.';
    }
    if (status === 403) {
      return 'Você não tem permissão para realizar esta ação.';
    }
    if (status === 404) {
      return 'O recurso solicitado não foi encontrado.';
    }
    if (status === 409) {
      return 'Não foi possível concluir a ação porque há um conflito com os dados atuais.';
    }
    if (status === 429) {
      return 'Muitas tentativas em sequência. Aguarde alguns minutos e tente novamente.';
    }
    return 'Não foi possível concluir a operação agora. Tente novamente em instantes.';
  }

  // Front 1: Read-only shadow mode gates — all outbound sends and writes stay OFF.
  const SHADOW_MODE_GATES = Object.freeze({
    enabled: true,
    readOnly: true,
    outboundSendEnabled: false,
    whatsappSendEnabled: false,
    chargeSendEnabled: false,
    socialPublishEnabled: false,
    humanApprovalRequired: true
  });

  function isOutboundSendAllowed(gates) {
    const g = gates && typeof gates === 'object' ? gates : SHADOW_MODE_GATES;
    if (g.readOnly !== false) return false;
    if (g.humanApprovalRequired !== false) return false;
    return Boolean(
      g.outboundSendEnabled === true ||
      g.whatsappSendEnabled === true ||
      g.chargeSendEnabled === true ||
      g.socialPublishEnabled === true
    );
  }

  function normalizeCatalogSnapshot(payload) {
    const data = payload && typeof payload === 'object' ? payload : {};
    const rawItems = Array.isArray(data.items)
      ? data.items
      : Array.isArray(data.itens)
        ? data.itens
        : Array.isArray(data.packages)
          ? data.packages
          : [];
    const items = rawItems.map((item, idx) => {
      const row = item && typeof item === 'object' ? item : {};
      return {
        id: String(row.id || row.slug || `item-${idx + 1}`),
        title: String(row.title || row.titulo || row.name || row.nome || 'Sem título'),
        category: String(row.category || row.categoria || 'catalogo'),
        pixCents: Number.isFinite(Number(row.pix_cents)) ? Number(row.pix_cents) : null,
        cardCents: Number.isFinite(Number(row.card_cents)) ? Number(row.card_cents) : null,
        active: row.active !== false && row.ativo !== false
      };
    });
    return {
      source: 'shadow-read-only',
      readOnly: true,
      outboundSendAllowed: false,
      count: items.length,
      items
    };
  }

  function normalizeGalleryShadowSnapshot(payload) {
    const data = payload && typeof payload === 'object' ? payload : {};
    const gallery = data.gallery && typeof data.gallery === 'object' ? data.gallery : data;
    const media = Array.isArray(data.media) ? data.media : [];
    const downloads = Array.isArray(data.downloads) ? data.downloads : [];
    const printReleases = Array.isArray(data.printReleases)
      ? data.printReleases
      : Array.isArray(data.print_releases)
        ? data.print_releases
        : [];
    const publicationApprovals = Array.isArray(data.publicationApprovals)
      ? data.publicationApprovals
      : Array.isArray(data.publication_approvals)
        ? data.publication_approvals
        : [];
    return {
      source: 'shadow-read-only',
      readOnly: true,
      outboundSendAllowed: false,
      galleryId: String(gallery.gallery_id || gallery.id || ''),
      title: String(gallery.title || gallery.titulo || 'Galeria sem título'),
      status: String(gallery.status || 'shadow'),
      mediaCount: media.length,
      downloadsCount: downloads.length,
      printReleasesCount: printReleases.length,
      publicationApprovalsCount: publicationApprovals.length
    };
  }

  function maskWhatsappIdentifier(raw) {
    const text = String(raw || '').trim();
    if (!text) return 'contato-oculto';
    if (/^[•*]{4,}\d{0,4}$/.test(text)) {
      return text;
    }
    const digits = text.replace(/\D+/g, '');
    if (!digits) return 'contato-oculto';
    if (digits.length <= 4) return '••••';
    return `••••${digits.slice(-4)}`;
  }

  function getWhatsappContactInitials(title) {
    const text = String(title || '').trim();
    const words = text.match(/\p{L}+/gu) || [];
    if (words.length >= 2) {
      return `${words[0][0]}${words[1][0]}`.toLocaleUpperCase('pt-BR');
    }
    if (words.length === 1) {
      return words[0].slice(0, 2).toLocaleUpperCase('pt-BR');
    }
    return 'WA';
  }

  function formatWhatsappConversationTime(lastInboundAt, updatedAt, options) {
    const opts = options && typeof options === 'object' ? options : {};
    const inboundRaw = lastInboundAt ? String(lastInboundAt).trim() : '';
    const updatedRaw = updatedAt ? String(updatedAt).trim() : '';
    const chosenRaw = inboundRaw || updatedRaw;
    const source = inboundRaw ? 'last_inbound_at' : updatedRaw ? 'updated_at' : '';
    if (!chosenRaw) {
      return {
        label: '—',
        title: 'Sem horário registrado',
        iso: '',
        source: ''
      };
    }

    const parsedMs = Date.parse(chosenRaw);
    if (!Number.isFinite(parsedMs)) {
      return {
        label: '—',
        title: 'Sem horário registrado',
        iso: '',
        source: ''
      };
    }

    const date = new Date(parsedMs);
    const nowInput = opts.now ? new Date(opts.now) : new Date();
    const now = Number.isFinite(nowInput.getTime()) ? nowInput : new Date();
    const timeZone = typeof opts.timeZone === 'string' && opts.timeZone.trim() ? opts.timeZone.trim() : undefined;

    const getParts = (target) => {
      const formatter = new Intl.DateTimeFormat('pt-BR', {
        day: '2-digit',
        month: '2-digit',
        year: 'numeric',
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
        ...(timeZone ? { timeZone } : {})
      });
      const map = {};
      formatter.formatToParts(target).forEach((part) => {
        if (part.type !== 'literal') map[part.type] = part.value;
      });
      return map;
    };

    const parts = getParts(date);
    const nowParts = getParts(now);
    const sameDay = parts.year === nowParts.year && parts.month === nowParts.month && parts.day === nowParts.day;
    const sameYear = parts.year === nowParts.year;

    const label = sameDay
      ? `${parts.hour}:${parts.minute}`
      : sameYear
        ? `${parts.day}/${parts.month}`
        : `${parts.day}/${parts.month}/${parts.year}`;

    const fullDate = `${parts.day}/${parts.month}/${parts.year} ${parts.hour}:${parts.minute}`;
    const prefix = source === 'last_inbound_at' ? 'Última mensagem recebida em' : 'Atualizada em';

    return {
      label,
      title: `${prefix} ${fullDate}`,
      iso: date.toISOString(),
      source
    };
  }

  function normalizeSearchText(value) {
    return String(value || '')
      .normalize('NFD')
      .replace(/[\u0300-\u036f]/g, '')
      .toLowerCase()
      .trim();
  }

  function filterWhatsappConversations(conversations, query) {
    const list = Array.isArray(conversations) ? conversations : [];
    const normalizedQuery = normalizeSearchText(query);
    if (!normalizedQuery) return list.slice();
    return list.filter((conv) => {
      if (!conv || typeof conv !== 'object') return false;
      const haystack = normalizeSearchText(
        [conv.displayLabel, conv.maskedCode, conv.status].filter(Boolean).join(' ')
      );
      return haystack.includes(normalizedQuery);
    });
  }

  function normalizeWhatsappShadowInbox(payload) {
    const data = payload && typeof payload === 'object' ? payload : {};
    const rawList = Array.isArray(payload)
      ? payload
      : Array.isArray(data.conversations)
        ? data.conversations
        : Array.isArray(data.items)
          ? data.items
          : [];
    const conversations = rawList.map((row, idx) => {
      const item = row && typeof row === 'object' ? row : {};
      const id = String(item.conversation_id || item.id || `wa-shadow-${idx + 1}`);
      const maskedRaw = typeof item.wa_id_masked === 'string' ? item.wa_id_masked.trim() : '';
      const rawPhone = item.wa_id || item.phone || item.from || '';
      const maskedCode = maskWhatsappIdentifier(maskedRaw || rawPhone);
      const rawContactName = String(item.contact_name || item.display_name || item.profile_name || '').trim();
      const safeContactName = rawContactName && !/\d{6,}/.test(rawContactName) ? rawContactName : '';
      const displayLabel = safeContactName || `Conversa ${maskedCode}`;
      const avatarInitials = getWhatsappContactInitials(displayLabel);
      const lastInboundAt = item.last_inbound_at ? String(item.last_inbound_at).trim() : '';
      const updatedAt = item.updated_at ? String(item.updated_at).trim() : '';
      const pendingDraftCount = Number.isFinite(Number(item.pending_draft_count))
        ? Number(item.pending_draft_count)
        : Array.isArray(item.drafts)
          ? item.drafts.length
          : 0;
      return {
        id,
        displayLabel,
        maskedCode,
        avatarInitials,
        lastInboundAt,
        updatedAt,
        lastActivityAt: lastInboundAt || updatedAt,
        lastActivitySource: lastInboundAt ? 'last_inbound_at' : updatedAt ? 'updated_at' : '',
        status: String(item.status || item.opt_in_status || 'shadow-read-only'),
        pendingDraftCount,
        readOnly: true,
        outboundSendAllowed: false,
        humanApprovalRequired: true
      };
    });
    return {
      source: 'whatsapp-shadow-read-only',
      readOnly: true,
      outboundSendAllowed: false,
      humanApprovalRequired: true,
      count: conversations.length,
      conversations
    };
  }

  function normalizeWhatsappConversationDetail(payload) {
    const data = payload && typeof payload === 'object' ? payload : {};
    const rawMessages = Array.isArray(data.messages) ? data.messages : [];
    const messages = rawMessages
      .map((row) => {
        const msg = row && typeof row === 'object' ? row : {};
        const timestamp = String(msg.provider_timestamp || msg.created_at || msg.timestamp || '');
        const direction = String(msg.direction || '').toLowerCase() === 'outbound' ? 'outbound' : 'inbound';
        const body = String(msg.body_text ?? msg.body ?? msg.text ?? '');
        const status = String(msg.status || '');
        const messageId = String(msg.message_id || msg.id || '');
        const messageType = String(msg.message_type || msg.type || '');
        return { messageId, direction, messageType, body, status, timestamp };
      })
      .sort((a, b) => {
        const ta = Date.parse(a.timestamp) || 0;
        const tb = Date.parse(b.timestamp) || 0;
        return ta - tb;
      });
    const rawDrafts = Array.isArray(data.drafts) ? data.drafts : [];
    const drafts = rawDrafts.map((row) => {
      const draft = row && typeof row === 'object' ? row : {};
      return {
        draftId: String(draft.draft_id || draft.id || ''),
        triggerMessageId: String(draft.trigger_message_id || ''),
        intent: String(draft.intent || ''),
        handoffRecommended: draft.handoff_recommended === true,
        draftText: String(draft.draft_text || ''),
        status: String(draft.status || 'pending_approval')
      };
    });
    const draftsCount = drafts.length;
    return {
      messages,
      drafts,
      draftsCount,
      within24hWindow: data.within_24h_window === true,
      readOnly: true,
      outboundSendAllowed: false,
      humanApprovalRequired: true
    };
  }

  function createWhatsappLocalDraftStore() {
    const drafts = new Map();
    return {
      readOnly: true,
      outboundSendAllowed: false,
      get(conversationId) {
        const key = String(conversationId || '').trim();
        return key && drafts.has(key) ? drafts.get(key) : '';
      },
      set(conversationId, text) {
        const key = String(conversationId || '').trim();
        if (!key) return '';
        const clean = String(text ?? '');
        if (clean) {
          drafts.set(key, clean);
        } else {
          drafts.delete(key);
        }
        return clean;
      },
      clear(conversationId) {
        const key = String(conversationId || '').trim();
        if (key) drafts.delete(key);
      },
      count() {
        return drafts.size;
      }
    };
  }

  function attemptWhatsappOutboundSend({ conversationId, gates } = {}) {
    if (!isOutboundSendAllowed(gates)) {
      return {
        allowed: false,
        blocked: true,
        conversationId: String(conversationId || ''),
        reason: 'Envio real bloqueado por padrão (fail-closed). Aprovação explícita do proprietário obrigatória.'
      };
    }
    return {
      allowed: false,
      blocked: true,
      conversationId: String(conversationId || ''),
      reason: 'Envio real indisponível neste painel somente leitura.'
    };
  }

  // Front 4: Owner-only private tailnet integrations vault policy & pure helpers.
  const VAULT_INTEGRATIONS = Object.freeze([
    'infinitepay',
    'whatsapp_meta',
    'autentique',
    'google_calendar',
    'postpone',
    'ai'
  ]);

  const VAULT_SECURITY_POLICY = Object.freeze({
    ownerOnly: true,
    tailnetOnly: true,
    encryption: 'AEAD_ENVELOPE_PER_INTEGRATION_DEK',
    kekSource: 'server_env_only',
    uniqueNoncePerWrite: true,
    aadBoundTo: ['integration', 'field_name', 'key_version'],
    csrfRequired: true,
    stepUpReauthRequired: true,
    rateLimitPerMinute: 10,
    strictCsp: "default-src 'self'; script-src 'self'; frame-ancestors 'none'",
    zeroizePlaintextAfterUse: true,
    allSendGatesOff: true,
    humanApprovalRequired: true
  });

  function maskVaultStatus(entry) {
    const row = entry && typeof entry === 'object' ? entry : {};
    const integration = String(row.integration || '').trim();
    const fieldName = String(row.field_name || row.fieldName || '').trim();
    const isConfigured = row.status === 'CONFIGURED' || row.configured === true;
    const rawLast4 = String(row.last4 || '').trim();
    const last4 = isConfigured && rawLast4.length > 0 && rawLast4.length <= 4 ? rawLast4 : null;
    return {
      integration,
      fieldName,
      status: isConfigured ? 'CONFIGURED' : 'MISSING',
      last4,
      keyVersion: Number.isInteger(Number(row.key_version)) ? Number(row.key_version) : null
    };
  }

  function redactVaultSecrets(input, knownSecrets) {
    let text = typeof input === 'string' ? input : JSON.stringify(input || '');
    const secrets = Array.isArray(knownSecrets) ? knownSecrets : [];
    for (const secret of secrets) {
      const s = String(secret || '');
      if (s.length >= 4) {
        text = text.split(s).join('[REDACTED]');
      }
    }
    return text.replace(/(sk-[a-zA-Z0-9_-]{8,}|EAAG[a-zA-Z0-9_-]{8,}|AIza[a-zA-Z0-9_-]{8,})/g, '[REDACTED]');
  }

  function buildVaultWritePayload(integration, fieldName, secretValue) {
    const cleanIntegration = String(integration || '').trim();
    const cleanField = String(fieldName || '').trim();
    if (!VAULT_INTEGRATIONS.includes(cleanIntegration)) {
      throw new Error(`Integração não suportada: ${cleanIntegration}`);
    }
    if (!cleanField) {
      throw new Error('Nome do campo é obrigatório.');
    }
    if (!/^[a-z0-9_]{1,64}$/.test(cleanField)) {
      throw new Error('Nome do campo inválido.');
    }
    if (typeof secretValue !== 'string' || !secretValue.trim()) {
      throw new Error('Valor do segredo é obrigatório.');
    }
    return {
      integration: cleanIntegration,
      field_name: cleanField,
      secret_value: secretValue
    };
  }

  function isValidHttpsUrl(rawUrl) {
    const text = String(rawUrl || '').trim();
    if (!text) {
      return false;
    }
    try {
      const parsed = new URL(text);
      return parsed.protocol === 'https:';
    } catch (_err) {
      return false;
    }
  }

  function formatInfinitePayTestLinkError(err) {
    const status = err && typeof err.status === 'number' ? err.status : null;
    if (status === 429) {
      return 'Aguarde o intervalo de segurança antes de gerar outro link de teste R$ 1,00 (HTTP 429).';
    }
    if (status === 403) {
      return 'Endpoint de link de teste R$ 1,00 está desativado no servidor ou requer permissão de proprietário (HTTP 403).';
    }
    return formatFriendlyErrorPtBr(err);
  }

  function reconcileVaultErrorState(entriesState, err) {
    const status = Number(err && err.status ? err.status : 0);
    const nextState = status === 401 || status === 403 ? 'UNAUTHENTICATED' : 'ERROR';
    const nextBadge =
      status === 401 || status === 403
        ? `SEM SESSÃO (${status})`
        : status > 0
          ? `FALHA AO CONSULTAR (${status})`
          : 'FALHA AO CONSULTAR';
    const src = entriesState && typeof entriesState === 'object' ? entriesState : {};
    const result = {};
    let configuredCount = 0;
    for (const [key, current] of Object.entries(src)) {
      if (current === 'CONFIGURED') {
        result[key] = 'CONFIGURED';
        configuredCount += 1;
      } else {
        result[key] = nextState;
      }
    }
    return {
      entries: result,
      configuredCount,
      errorState: nextState,
      badge: nextBadge
    };
  }

  return {
    SHADOW_MODE_GATES,
    isOutboundSendAllowed,
    normalizeCatalogSnapshot,
    normalizeGalleryShadowSnapshot,
    maskWhatsappIdentifier,
    getWhatsappContactInitials,
    formatWhatsappConversationTime,
    filterWhatsappConversations,
    normalizeWhatsappShadowInbox,
    normalizeWhatsappConversationDetail,
    createWhatsappLocalDraftStore,
    attemptWhatsappOutboundSend,
    VAULT_INTEGRATIONS,
    VAULT_SECURITY_POLICY,
    maskVaultStatus,
    redactVaultSecrets,
    buildVaultWritePayload,
    reconcileVaultErrorState,
    isValidHttpsUrl,
    formatInfinitePayTestLinkError,
    JOB_STATES,
    JOB_STATE_LABELS,
    NEXT_LINEAR_STATE,
    STUDY_REVIEW_OUTCOMES,
    STUDY_REVIEW_OUTCOME_LABELS,
    FINANCE_CATEGORY_KINDS,
    FINANCE_CATEGORY_KIND_LABELS,
    FINANCE_ACCOUNT_TYPES,
    FINANCE_ACCOUNT_TYPE_LABELS,
    MAX_FINANCE_AMOUNT_CENTS,
    FINANCE_RECONCILIATION_STATES,
    FINANCE_RECONCILIATION_LABELS,
    ROLE_LABELS_PT_BR,
    POSTPONE_ACCOUNTS,
    POSTPONE_APPROVAL_ORDER,
    formatPluralPtBr,
    formatCentsBrl,
    parseBrlToCents,
    filterCategoriesByKind,
    verifyAccountLedgerConservation,
    toUtcIsoTimestamp,
    buildDefaultFutureDateTimes,
    buildCreateJobPayload,
    buildCreateReservationPayload,
    buildStudyReviewPayload,
    buildCreateAccountPayload,
    buildCreateCategoryPayload,
    buildCreateTransactionPayload,
    filterJobsByState,
    groupJobsByState,
    mapReservationsWithResources,
    isFinanceReportEmpty,
    formatTransitionError,
    formatJobActionError,
    formatBookingActionError,
    formatStudyReviewSuccess,
    formatStudyReviewError,
    formatFinanceAccountSuccess,
    formatFinanceCategorySuccess,
    formatFinanceSetupError,
    formatFinanceActionSuccess,
    formatFinanceActionError,
    isLocalOrTailscaleHost,
    evaluateAdminAccessGuard,
    formatRoleLabelPtBr,
    canPerformAdminAction,
    createPostponeFallbackDraft,
    validateFutureScheduleDate,
    validateSocialDraftStepOrder,
    formatFriendlyErrorPtBr,
    createDashboardApiClient,
    createDashboardStore,
    initDashboardPage
  };
});
