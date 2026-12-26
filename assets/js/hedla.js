/*
[PT-BR]: Cliente JavaScript da prévia financeira de teste do Hedla com aritmética estrita em centavos inteiros e renderização DOM segura.
[EN-GB]: JavaScript client for the Hedla test finance preview with strict integer-cent arithmetic and safe DOM rendering.
[AI-CTX]:
@llm-context: Client module at assets/js/hedla.js communicating exclusively with /api/hedla/*.
@llm-invariant: Strict integer-cent arithmetic only; safe DOM text creation; no redirects, PII, or real payment calls.
@llm-workflow: Supports both browser runtime and Node CommonJS unit testing via module.exports.
*/
(function (root, factory) {
  const api = factory();
  if (typeof module === 'object' && module.exports) {
    module.exports = api;
  } else {
    root.HedlaPreview = api;
    if (typeof document !== 'undefined') {
      if (document.readyState === 'loading') {
        document.addEventListener('DOMContentLoaded', function () {
          api.initHedlaPreview();
        });
      } else {
        api.initHedlaPreview();
      }
    }
  }
})(typeof globalThis !== 'undefined' ? globalThis : this, function () {
  'use strict';

  const MAX_TRANSACTION_AMOUNT_CENTS = 100000000000;

  function parseBrlToCents(input) {
    if (typeof input !== 'string') {
      return null;
    }
    let cleaned = input.trim();
    if (!cleaned) {
      return null;
    }
    cleaned = cleaned.replace(/^R\$\s*/i, '').replace(/\s+/g, '');
    if (!cleaned || cleaned.startsWith('-')) {
      return null;
    }
    if (!/^[0-9.,]+$/.test(cleaned)) {
      return null;
    }

    let reaisStr = '';
    let centsStr = '00';
    const commaIdx = cleaned.lastIndexOf(',');
    const dotIdx = cleaned.lastIndexOf('.');

    if (commaIdx !== -1 && dotIdx !== -1) {
      if (commaIdx > dotIdx) {
        reaisStr = cleaned.slice(0, commaIdx).replace(/\./g, '');
        centsStr = cleaned.slice(commaIdx + 1);
      } else {
        reaisStr = cleaned.slice(0, dotIdx).replace(/,/g, '');
        centsStr = cleaned.slice(dotIdx + 1);
      }
    } else if (commaIdx !== -1) {
      reaisStr = cleaned.slice(0, commaIdx).replace(/\./g, '');
      centsStr = cleaned.slice(commaIdx + 1);
    } else if (dotIdx !== -1) {
      const afterDot = cleaned.slice(dotIdx + 1);
      if (afterDot.length === 3 && cleaned.indexOf('.') === dotIdx) {
        reaisStr = cleaned.replace(/\./g, '');
        centsStr = '00';
      } else if (afterDot.length <= 2) {
        reaisStr = cleaned.slice(0, dotIdx).replace(/\./g, '');
        centsStr = afterDot;
      } else {
        reaisStr = cleaned.replace(/\./g, '');
        centsStr = '00';
      }
    } else {
      reaisStr = cleaned;
    }

    if (!reaisStr) {
      reaisStr = '0';
    }
    if (!/^[0-9]+$/.test(reaisStr) || !/^[0-9]{0,2}$/.test(centsStr)) {
      return null;
    }
    while (centsStr.length < 2) {
      centsStr += '0';
    }

    const totalCentsStr = reaisStr.replace(/^0+/, '') + centsStr;
    if (!totalCentsStr || /^0+$/.test(totalCentsStr)) {
      return null;
    }
    if (totalCentsStr.length > 13) {
      return null;
    }

    const value = Number(totalCentsStr);
    if (!Number.isSafeInteger(value) || value <= 0 || value > MAX_TRANSACTION_AMOUNT_CENTS) {
      return null;
    }
    return value;
  }

  function formatCentsBrl(cents) {
    if (typeof cents !== 'number' || !Number.isSafeInteger(cents)) {
      return 'R$ 0,00';
    }
    const negative = cents < 0;
    const abs = Math.abs(cents);
    const reais = Math.trunc(abs / 100);
    const rem = String(abs % 100).padStart(2, '0');
    const reaisFormatted = String(reais).replace(/\B(?=(\d{3})+(?!\d))/g, '.');
    return (negative ? '-R$ ' : 'R$ ') + reaisFormatted + ',' + rem;
  }

  function friendlyErrorMessage(status) {
    if (status === 400 || status === 422) {
      return 'Verifique os campos informados. O valor deve ser maior que zero e em formato válido.';
    }
    if (status === 404) {
      return 'Conta ou categoria de teste não encontrada. Recarregue a página e tente novamente.';
    }
    return 'Não foi possível concluir a operação de teste agora. Tente novamente em instantes.';
  }

  function createHedlaPreviewClient(options) {
    const fetchImpl = (options && options.fetch) || globalThis.fetch;
    const baseUrl = (options && options.baseUrl) || '';

    async function getOverview(month) {
      const query = month ? '?month=' + encodeURIComponent(month) : '';
      const response = await fetchImpl(baseUrl + '/api/hedla/overview' + query, {
        method: 'GET',
        headers: { Accept: 'application/json' },
      });
      if (!response.ok) {
        throw new Error(friendlyErrorMessage(response.status));
      }
      return response.json();
    }

    async function createTransaction(payload) {
      const response = await fetchImpl(baseUrl + '/api/hedla/transactions', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          Accept: 'application/json',
        },
        body: JSON.stringify({
          account_id: payload.account_id,
          category_id: payload.category_id,
          amount_cents: payload.amount_cents,
          occurred_on: payload.occurred_on,
          description: payload.description,
        }),
      });
      if (!response.ok) {
        throw new Error(friendlyErrorMessage(response.status));
      }
      return response.json();
    }

    return { getOverview, createTransaction };
  }

  function clearEl(el) {
    while (el.firstChild) {
      el.removeChild(el.firstChild);
    }
  }

  function makeEl(tag, className, text) {
    const node = document.createElement(tag);
    if (className) {
      node.className = className;
    }
    if (text !== undefined && text !== null) {
      node.textContent = String(text);
    }
    return node;
  }

  function initThemeToggle() {
    const btn = document.getElementById('btn-tema');
    if (!btn) {
      return;
    }
    const prefersDark =
      typeof window !== 'undefined' &&
      window.matchMedia &&
      window.matchMedia('(prefers-color-scheme: dark)').matches;
    let current = prefersDark ? 'dark' : 'light';
    document.documentElement.setAttribute('data-theme', current);
    btn.setAttribute('aria-pressed', current === 'dark' ? 'true' : 'false');
    btn.textContent = current === 'dark' ? 'Tema claro' : 'Tema escuro';

    btn.addEventListener('click', function () {
      current = current === 'dark' ? 'light' : 'dark';
      document.documentElement.setAttribute('data-theme', current);
      btn.setAttribute('aria-pressed', current === 'dark' ? 'true' : 'false');
      btn.textContent = current === 'dark' ? 'Tema claro' : 'Tema escuro';
    });
  }

  function initHedlaPreview() {
    if (typeof document === 'undefined') {
      return;
    }
    const form = document.getElementById('hedla-tx-form');
    if (!form) {
      return;
    }
    initThemeToggle();

    const client = createHedlaPreviewClient();
    const avisoEl = document.getElementById('hedla-aviso');
    const mesEl = document.getElementById('hedla-mes-ativo');
    const kpiReceitas = document.getElementById('kpi-receitas');
    const kpiDespesas = document.getElementById('kpi-despesas');
    const kpiSaldo = document.getElementById('kpi-saldo');
    const statusEl = document.getElementById('hedla-status');
    const erroEl = document.getElementById('hedla-erro');
    const txListEl = document.getElementById('hedla-transacoes');
    const budgetListEl = document.getElementById('hedla-orcamentos');
    const contasListEl = document.getElementById('hedla-contas');
    const categoriasListEl = document.getElementById('hedla-categorias');

    const tipoSelect = document.getElementById('hedla-tipo');
    const contaSelect = document.getElementById('hedla-conta');
    const categoriaSelect = document.getElementById('hedla-categoria');
    const valorInput = document.getElementById('hedla-valor');
    const dataInput = document.getElementById('hedla-data');
    const descricaoInput = document.getElementById('hedla-descricao');
    const submitBtn = document.getElementById('btn-adicionar-tx');

    let latestOverview = null;

    function showStatus(msg) {
      if (erroEl) {
        erroEl.hidden = true;
        erroEl.textContent = '';
      }
      if (statusEl) {
        statusEl.textContent = msg;
        statusEl.hidden = false;
      }
    }

    function showError(msg) {
      if (statusEl) {
        statusEl.hidden = true;
        statusEl.textContent = '';
      }
      if (erroEl) {
        erroEl.textContent = msg;
        erroEl.hidden = false;
      }
    }

    function syncCategoryOptions() {
      if (!latestOverview || !categoriaSelect || !tipoSelect) {
        return;
      }
      const wantedKind = tipoSelect.value;
      const previous = categoriaSelect.value;
      clearEl(categoriaSelect);
      const filtered = latestOverview.categories.filter(function (c) {
        return c.kind === wantedKind;
      });
      if (filtered.length === 0) {
        const opt = makeEl('option', '', 'Nenhuma categoria disponível');
        opt.value = '';
        categoriaSelect.appendChild(opt);
        return;
      }
      filtered.forEach(function (cat) {
        const opt = makeEl('option', '', cat.name);
        opt.value = cat.category_id;
        categoriaSelect.appendChild(opt);
      });
      if (filtered.some(function (c) { return c.category_id === previous; })) {
        categoriaSelect.value = previous;
      }
    }

    function renderOverview(data) {
      latestOverview = data;
      if (avisoEl && data.notice_ptbr) {
        avisoEl.textContent = data.notice_ptbr;
      }
      if (mesEl) {
        mesEl.textContent = 'Mês de referência: ' + data.month;
      }
      if (dataInput && !dataInput.value) {
        const now = new Date();
        const yyyy = String(now.getUTCFullYear());
        const mm = String(now.getUTCMonth() + 1).padStart(2, '0');
        const dd = String(now.getUTCDate()).padStart(2, '0');
        dataInput.value = yyyy + '-' + mm + '-' + dd;
      }

      const report = data.report || {};
      if (kpiReceitas) {
        kpiReceitas.textContent = formatCentsBrl(report.total_income_cents || 0);
      }
      if (kpiDespesas) {
        kpiDespesas.textContent = formatCentsBrl(report.total_expense_cents || 0);
      }
      if (kpiSaldo) {
        kpiSaldo.textContent = formatCentsBrl(report.net_cents || 0);
      }

      const accountById = {};
      clearEl(contaSelect);
      clearEl(contasListEl);
      (data.accounts || []).forEach(function (acct) {
        accountById[acct.account_id] = acct;
        const opt = makeEl('option', '', acct.name);
        opt.value = acct.account_id;
        contaSelect.appendChild(opt);

        const acctSummary = (report.by_account || []).find(function (a) {
          return a.account_id === acct.account_id;
        });
        const li = makeEl('li');
        li.appendChild(makeEl('span', '', acct.name));
        li.appendChild(
          makeEl(
            'strong',
            '',
            formatCentsBrl(acctSummary ? acctSummary.ending_balance_cents : acct.initial_balance_cents)
          )
        );
        contasListEl.appendChild(li);
      });

      const categoryById = {};
      clearEl(categoriasListEl);
      (data.categories || []).forEach(function (cat) {
        categoryById[cat.category_id] = cat;
        const li = makeEl('li');
        li.appendChild(makeEl('span', '', cat.name));
        li.appendChild(
          makeEl('span', 'muted', cat.kind === 'income' ? 'Receita' : 'Despesa')
        );
        categoriasListEl.appendChild(li);
      });
      syncCategoryOptions();

      clearEl(txListEl);
      const txs = data.transactions || [];
      if (txs.length === 0) {
        txListEl.appendChild(makeEl('p', 'muted', 'Nenhum lançamento de teste neste mês.'));
      } else {
        txs.forEach(function (tx) {
          const cat = categoryById[tx.category_id];
          const acct = accountById[tx.account_id];
          const isIncome = cat && cat.kind === 'income';

          const row = makeEl('article', 'tx-row');
          const head = makeEl('div', 'tx-head');
          head.appendChild(makeEl('span', 'tx-title', tx.description || 'Lançamento de teste'));
          head.appendChild(
            makeEl(
              'span',
              'tx-amount ' + (isIncome ? 'income' : 'expense'),
              (isIncome ? '+ ' : '- ') + formatCentsBrl(tx.amount_cents)
            )
          );
          row.appendChild(head);
          row.appendChild(
            makeEl(
              'span',
              'tx-meta',
              tx.occurred_on +
                ' · ' +
                (cat ? cat.name : 'Categoria') +
                ' · ' +
                (acct ? acct.name : 'Conta')
            )
          );
          txListEl.appendChild(row);
        });
      }

      clearEl(budgetListEl);
      const byCategory = (report.by_category || []).filter(function (c) {
        return c.kind === 'expense';
      });
      if (byCategory.length === 0) {
        budgetListEl.appendChild(makeEl('p', 'muted', 'Nenhum orçamento de teste definido para este mês.'));
      } else {
        byCategory.forEach(function (item) {
          const row = makeEl('article', 'budget-row');
          const head = makeEl('div', 'budget-head');
          head.appendChild(makeEl('span', 'budget-title', item.name));
          const limit = item.budget_limit_cents;
          const spent = item.total_cents || 0;
          head.appendChild(
            makeEl(
              'span',
              'budget-meta',
              limit !== null && limit !== undefined
                ? formatCentsBrl(spent) + ' de ' + formatCentsBrl(limit)
                : formatCentsBrl(spent) + ' (sem limite)'
            )
          );
          row.appendChild(head);

          if (limit !== null && limit !== undefined && limit > 0) {
            const pct = Math.min(100, Math.round((spent * 100) / limit));
            const track = makeEl('div', 'budget-bar-track');
            const fill = makeEl('div', item.over_budget ? 'budget-bar-fill over' : 'budget-bar-fill');
            fill.style.width = pct + '%';
            track.appendChild(fill);
            row.appendChild(track);

            const rem = item.budget_remaining_cents;
            row.appendChild(
              makeEl(
                'span',
                'budget-meta',
                item.over_budget
                  ? 'Acima do orçamento em ' + formatCentsBrl(Math.abs(rem))
                  : 'Restante no orçamento: ' + formatCentsBrl(rem)
              )
            );
          }
          budgetListEl.appendChild(row);
        });
      }
    }

    async function loadOverview() {
      try {
        const data = await client.getOverview();
        renderOverview(data);
      } catch (err) {
        showError(err && err.message ? err.message : 'Não foi possível carregar os dados de teste.');
      }
    }

    tipoSelect.addEventListener('change', syncCategoryOptions);

    form.addEventListener('submit', async function (event) {
      event.preventDefault();
      const amountCents = parseBrlToCents(valorInput.value);
      if (amountCents === null) {
        showError('Informe um valor válido maior que zero (ex.: 125,50).');
        valorInput.focus();
        return;
      }
      if (!contaSelect.value || !categoriaSelect.value) {
        showError('Selecione uma conta e uma categoria de teste.');
        return;
      }
      if (!dataInput.value) {
        showError('Informe a data do lançamento de teste.');
        dataInput.focus();
        return;
      }
      const description = descricaoInput.value.trim();
      if (!description) {
        showError('Informe uma descrição curta de teste.');
        descricaoInput.focus();
        return;
      }

      submitBtn.disabled = true;
      try {
        await client.createTransaction({
          account_id: contaSelect.value,
          category_id: categoriaSelect.value,
          amount_cents: amountCents,
          occurred_on: dataInput.value,
          description: description,
        });
        valorInput.value = '';
        descricaoInput.value = '';
        showStatus('Lançamento de teste registrado. Totais e orçamentos atualizados pelo servidor.');
        await loadOverview();
      } catch (err) {
        showError(err && err.message ? err.message : 'Não foi possível registrar o lançamento de teste.');
      } finally {
        submitBtn.disabled = false;
      }
    });

    loadOverview();
  }

  return {
    MAX_TRANSACTION_AMOUNT_CENTS: MAX_TRANSACTION_AMOUNT_CENTS,
    parseBrlToCents: parseBrlToCents,
    formatCentsBrl: formatCentsBrl,
    friendlyErrorMessage: friendlyErrorMessage,
    createHedlaPreviewClient: createHedlaPreviewClient,
    initHedlaPreview: initHedlaPreview,
  };
});
