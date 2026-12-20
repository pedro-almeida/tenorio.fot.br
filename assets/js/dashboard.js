/*
[PT-BR]: Lógica client-side do painel local (Svitanok, Mistse, Svitlo e Hedla) com estados explícitos, mapeamento puro, tratamento de erro 409 e zero chamadas de IA.
[EN-GB]: Client-side logic for the local dashboard (Svitanok, Mistse, Svitlo, and Hedla) with explicit states, pure mapping helpers, 409 error handling, and zero AI calls.
[AI-CTX]:
@llm-context: Dashboard module at assets/js/dashboard.js with dual browser/CommonJS export for Node.js acceptance tests.
@llm-invariant: Zero innerHTML, zero window.location.href mutation, zero AI calls, zero payments, and integer-cent formatting for Hedla monetary values.
@llm-workflow: Connects painel.html to existing local Rust + PostgreSQL endpoints (/health, /api/v1/jobs, /api/v1/booking/*, /api/v1/study/queue, /api/v1/finance/reports/monthly).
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
      let response;
      try {
        response = await doFetch(`${cleanBase}${path}`, {
          headers: { 'content-type': 'application/json' },
          ...options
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
      listJobs(params) {
        return requestJson(`/api/v1/jobs${buildQueryString(params)}`, { method: 'GET' });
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
      getStudyQueue(params) {
        return requestJson(`/api/v1/study/queue${buildQueryString(params)}`, { method: 'GET' });
      },
      getMonthlyFinanceReport(month) {
        return requestJson(`/api/v1/finance/reports/monthly${buildQueryString({ month })}`, { method: 'GET' });
      }
    };
  }

  function createDashboardStore() {
    const state = {
      jobs: {
        status: 'empty',
        errorMessage: '',
        transitionError: '',
        filterState: 'all',
        items: []
      },
      booking: {
        status: 'empty',
        errorMessage: '',
        date: '',
        items: []
      },
      study: {
        status: 'empty',
        errorMessage: '',
        asOf: '',
        dueCount: 0,
        cards: []
      },
      finance: {
        status: 'empty',
        errorMessage: '',
        month: '',
        report: null
      }
    };

    return {
      getState() {
        return state;
      },
      setJobsLoading() {
        state.jobs.status = 'loading';
        state.jobs.errorMessage = '';
        state.jobs.transitionError = '';
      },
      setJobsError(message) {
        state.jobs.status = 'error';
        state.jobs.errorMessage = String(message || 'Erro ao carregar trabalhos.');
      },
      setJobs(items) {
        const list = Array.isArray(items) ? items : [];
        state.jobs.items = list;
        state.jobs.errorMessage = '';
        state.jobs.transitionError = '';
        state.jobs.status = list.length === 0 ? 'empty' : 'ready';
      },
      setJobsFilter(filterState) {
        state.jobs.filterState = String(filterState || 'all');
      },
      setJobTransitionError(message) {
        state.jobs.transitionError = String(message || '');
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
      setBookingLoading() {
        state.booking.status = 'loading';
        state.booking.errorMessage = '';
      },
      setBookingError(message) {
        state.booking.status = 'error';
        state.booking.errorMessage = String(message || 'Erro ao carregar reservas.');
      },
      setBooking(items, date) {
        const list = Array.isArray(items) ? items : [];
        state.booking.items = list;
        state.booking.date = String(date || '');
        state.booking.errorMessage = '';
        state.booking.status = list.length === 0 ? 'empty' : 'ready';
      },
      setStudyLoading() {
        state.study.status = 'loading';
        state.study.errorMessage = '';
      },
      setStudyError(message) {
        state.study.status = 'error';
        state.study.errorMessage = String(message || 'Erro ao carregar fila de estudo.');
      },
      setStudyQueue(queue) {
        const cards = queue && Array.isArray(queue.cards) ? queue.cards : [];
        state.study.asOf = queue && queue.as_of ? String(queue.as_of) : '';
        state.study.dueCount = queue && typeof queue.due_count === 'number' ? queue.due_count : cards.length;
        state.study.cards = cards;
        state.study.errorMessage = '';
        state.study.status = cards.length === 0 ? 'empty' : 'ready';
      },
      setFinanceLoading() {
        state.finance.status = 'loading';
        state.finance.errorMessage = '';
      },
      setFinanceError(message) {
        state.finance.status = 'error';
        state.finance.errorMessage = String(message || 'Erro ao carregar resumo mensal.');
      },
      setFinanceReport(report) {
        state.finance.report = report || null;
        state.finance.month = report && report.month ? String(report.month) : '';
        state.finance.errorMessage = '';
        state.finance.status = isFinanceReportEmpty(report) ? 'empty' : 'ready';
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

    const jobsMeta = doc.getElementById('jobs-meta');
    const jobsStateFilter = doc.getElementById('jobs-state-filter');
    const jobsStateCounts = doc.getElementById('jobs-state-counts');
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
    const bookingLoading = doc.getElementById('booking-loading');
    const bookingError = doc.getElementById('booking-error');
    const bookingErrorText = doc.getElementById('booking-error-text');
    const bookingEmpty = doc.getElementById('booking-empty');
    const bookingList = doc.getElementById('booking-list');
    const btnRefreshBooking = doc.getElementById('btn-refresh-booking');

    const studyMeta = doc.getElementById('study-meta');
    const studyLoading = doc.getElementById('study-loading');
    const studyError = doc.getElementById('study-error');
    const studyErrorText = doc.getElementById('study-error-text');
    const studyEmpty = doc.getElementById('study-empty');
    const studyList = doc.getElementById('study-list');
    const btnRefreshStudy = doc.getElementById('btn-refresh-study');

    const financeMeta = doc.getElementById('finance-meta');
    const financeLoading = doc.getElementById('finance-loading');
    const financeError = doc.getElementById('finance-error');
    const financeErrorText = doc.getElementById('finance-error-text');
    const financeEmpty = doc.getElementById('finance-empty');
    const financeContent = doc.getElementById('finance-content');
    const btnRefreshFinance = doc.getElementById('btn-refresh-finance');

    if (!dateInput.value) {
      dateInput.value = todayIsoDate();
    }
    if (!monthInput.value) {
      monthInput.value = currentIsoMonth();
    }

    function getClient() {
      return createDashboardApiClient(apiBaseInput.value);
    }

    function renderJobs() {
      const jobsState = store.getState().jobs;
      jobsLoading.hidden = jobsState.status !== 'loading';
      jobsError.hidden = jobsState.status !== 'error';
      jobsEmpty.hidden = jobsState.status !== 'empty';
      jobsGroups.hidden = jobsState.status !== 'ready';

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
      const booking = store.getState().booking;
      bookingLoading.hidden = booking.status !== 'loading';
      bookingError.hidden = booking.status !== 'error';
      bookingEmpty.hidden = booking.status !== 'empty';
      bookingList.hidden = booking.status !== 'ready';

      if (booking.status === 'error') {
        bookingErrorText.textContent = booking.errorMessage;
      }

      if (booking.date) {
        bookingMeta.textContent = `Data ${booking.date} · ${booking.items.length} reserva(s).`;
      }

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
        bookingList.appendChild(card);
      }
    }

    function renderStudy() {
      const study = store.getState().study;
      studyLoading.hidden = study.status !== 'loading';
      studyError.hidden = study.status !== 'error';
      studyEmpty.hidden = study.status !== 'empty';
      studyList.hidden = study.status !== 'ready';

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

        const dl = doc.createElement('dl');
        dl.className = 'dash-meta-list';
        dl.appendChild(createMetaRow(doc, 'Repetições', String(cardData.reps)));
        dl.appendChild(createMetaRow(doc, 'Lapsos', String(cardData.lapses)));
        dl.appendChild(createMetaRow(doc, 'Intervalo', `${cardData.last_interval_days} dia(s)`));
        if (Array.isArray(cardData.tags) && cardData.tags.length > 0) {
          dl.appendChild(createMetaRow(doc, 'Tags', cardData.tags.join(', ')));
        }
        card.appendChild(dl);
        studyList.appendChild(card);
      }
    }

    function renderFinance() {
      const finance = store.getState().finance;
      financeLoading.hidden = finance.status !== 'loading';
      financeError.hidden = finance.status !== 'error';
      financeEmpty.hidden = finance.status !== 'empty';
      financeContent.hidden = finance.status !== 'ready';

      if (finance.status === 'error') {
        financeErrorText.textContent = finance.errorMessage;
      }

      if (finance.month) {
        financeMeta.textContent = `Mês de referência: ${finance.month}. Valores em centavos inteiros (BRL).`;
      }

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

    async function loadJobs() {
      store.setJobsLoading();
      renderJobs();
      try {
        const items = await getClient().listJobs();
        store.setJobs(items);
      } catch (err) {
        store.setJobsError(err.message);
      }
      renderJobs();
    }

    async function loadBooking() {
      const selectedDate = dateInput.value || todayIsoDate();
      store.setBookingLoading();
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
        store.setBooking(mapped, selectedDate);
      } catch (err) {
        store.setBookingError(err.message);
      }
      renderBooking();
    }

    async function loadStudy() {
      const selectedDate = dateInput.value || todayIsoDate();
      store.setStudyLoading();
      renderStudy();
      try {
        const queue = await getClient().getStudyQueue({ date: selectedDate });
        store.setStudyQueue(queue);
      } catch (err) {
        store.setStudyError(err.message);
      }
      renderStudy();
    }

    async function loadFinance() {
      const selectedMonth = monthInput.value || currentIsoMonth();
      store.setFinanceLoading();
      renderFinance();
      try {
        const report = await getClient().getMonthlyFinanceReport(selectedMonth);
        store.setFinanceReport(report);
      } catch (err) {
        store.setFinanceError(err.message);
      }
      renderFinance();
    }

    async function refreshAll() {
      await Promise.allSettled([
        loadHealth(),
        loadJobs(),
        loadBooking(),
        loadStudy(),
        loadFinance()
      ]);
    }

    configForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      await refreshAll();
    });

    jobsStateFilter.addEventListener('change', () => {
      store.setJobsFilter(jobsStateFilter.value);
      renderJobs();
    });

    btnRefreshJobs.addEventListener('click', loadJobs);
    btnRefreshBooking.addEventListener('click', loadBooking);
    bookingIncludeCancelled.addEventListener('change', loadBooking);
    btnRefreshStudy.addEventListener('click', loadStudy);
    btnRefreshFinance.addEventListener('click', loadFinance);

    renderJobs();
    renderBooking();
    renderStudy();
    renderFinance();
  }

  return {
    JOB_STATES,
    JOB_STATE_LABELS,
    NEXT_LINEAR_STATE,
    formatCentsBrl,
    filterJobsByState,
    groupJobsByState,
    mapReservationsWithResources,
    isFinanceReportEmpty,
    formatTransitionError,
    createDashboardApiClient,
    createDashboardStore,
    initDashboardPage
  };
});
