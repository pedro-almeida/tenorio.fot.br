#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para painel.html e assets/js/dashboard.js (agrupamento/filtros, estados vazios/carregando/erro, erro 409 e contratos locais).
[EN-GB]: Synthetic acceptance tests for painel.html and assets/js/dashboard.js (grouping/filters, empty/loading/error states, 409 error handling, and local API contracts).
[AI-CTX]:
@llm-context: Standalone Node.js acceptance test script at scripts/test-dashboard.mjs (zero external npm dependencies).
@llm-invariant: Verifies synthetic-only data, zero innerHTML/window.location.href, zero AI calls, explicit panel states, and 409 invalid transition handling.
@llm-workflow: Spins up an ephemeral localhost HTTP stub mirroring the Rust backend contract and tests createDashboardApiClient end-to-end.
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import http from 'node:http';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);
const repoRoot = path.resolve(__dirname, '..');

const dashboardHtml = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/index.html'), 'utf8');
const dashboardJs = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'), 'utf8');
const {
  JOB_STATES,
  STUDY_REVIEW_OUTCOMES,
  STUDY_REVIEW_OUTCOME_LABELS,
  FINANCE_CATEGORY_KINDS,
  FINANCE_CATEGORY_KIND_LABELS,
  FINANCE_ACCOUNT_TYPES,
  FINANCE_ACCOUNT_TYPE_LABELS,
  MAX_FINANCE_AMOUNT_CENTS,
  FINANCE_RECONCILIATION_STATES,
  FINANCE_RECONCILIATION_LABELS,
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
  createDashboardApiClient,
  createDashboardStore
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));

// 1. Static safety checks on painel.html and infra/tailnet/admin/dashboard.js
const stripHtmlComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/<!--[\s\S]*?-->/g, '');
  } while (next !== prev);
  return next;
};
const stripJsComments = (text) => {
  let prev;
  let next = text;
  do {
    prev = next;
    next = prev.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');
  } while (next !== prev);
  return next;
};

assert.ok(!/innerHTML/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not use window.location.href');
assert.ok(!/innerHTML/.test(stripJsComments(dashboardJs)), 'dashboard.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(dashboardJs)), 'dashboard.js must not use window.location.href');
assert.ok(!/\bparseFloat\b/.test(stripJsComments(dashboardJs)), 'dashboard.js must not use parseFloat for money');
assert.ok(!/assets\/img\/portfolio\//.test(dashboardHtml), 'painel.html must not reference real client portfolio photos');
assert.ok(!/\/ai\//.test(stripJsComments(dashboardJs)), 'dashboard.js must not call any /ai/ endpoints');
assert.ok(!/\/api\/hedla/.test(stripJsComments(dashboardJs)), 'dashboard.js must not call isolated /api/hedla preview endpoints');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost|tenorio\.fot\.br\/)/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not load external CDNs or frameworks');
assert.ok(!/href="(?:index|galeria)\.html/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not contain relative index.html or galeria.html links');
assert.ok(dashboardHtml.includes('href="https://tenorio.fot.br/"'), 'painel.html must link to absolute https://tenorio.fot.br/');
assert.ok(dashboardHtml.includes('href="https://tenorio.fot.br/galeria.html"'), 'painel.html must link to absolute https://tenorio.fot.br/galeria.html');

const requiredIds = [
  'dashboard-config-form',
  'jobs-state-filter',
  'job-create-form',
  'job-create-code',
  'job-create-title',
  'job-create-scheduled-at',
  'job-create-reservation-id',
  'job-create-gallery-id',
  'job-create-notes',
  'btn-create-job',
  'jobs-action-success',
  'jobs-create-error',
  'jobs-transition-error',
  'jobs-loading',
  'jobs-error',
  'jobs-empty',
  'jobs-groups',
  'booking-create-form',
  'booking-create-resource-id',
  'booking-create-holder-id',
  'booking-create-title',
  'booking-create-start-at',
  'booking-create-end-at',
  'booking-create-notes',
  'btn-create-reservation',
  'booking-action-success',
  'booking-action-error',
  'booking-loading',
  'booking-error',
  'booking-empty',
  'booking-list',
  'study-action-success',
  'study-action-error',
  'study-loading',
  'study-error',
  'study-empty',
  'study-list',
  'finance-account-form',
  'finance-account-name',
  'finance-account-type',
  'btn-create-account',
  'finance-category-form',
  'finance-category-name',
  'finance-category-kind',
  'btn-create-category',
  'finance-tx-empty',
  'finance-tx-form',
  'finance-tx-type',
  'finance-tx-account-id',
  'finance-tx-category-id',
  'finance-tx-amount',
  'finance-tx-date',
  'finance-tx-description',
  'btn-create-transaction',
  'finance-action-success',
  'finance-action-error',
  'finance-loading',
  'finance-error',
  'finance-empty',
  'finance-content',
  'overview-jobs',
  'overview-booking'
];
for (const id of requiredIds) {
  assert.ok(dashboardHtml.includes(`id="${id}"`), `painel.html must define #${id}`);
}
assert.ok(dashboardHtml.includes('assets/css/studio-tokens.css'), 'painel.html must load studio-tokens.css');

// 2. Pure data mapping, grouping, filtering, and formatting tests
const syntheticJobs = [
  {
    job_id: '00000000-0000-4000-8000-000000000101',
    job_code: 'syn-job-001',
    title: 'Sessão sintética 01',
    notes: '',
    state: 'scheduled',
    scheduled_at: '2026-12-21T10:00:00Z',
    reservation_id: '00000000-0000-4000-8000-000000000201',
    gallery_id: null
  },
  {
    job_id: '00000000-0000-4000-8000-000000000102',
    job_code: 'syn-job-002',
    title: 'Sessão sintética 02',
    notes: 'nota sintética',
    state: 'photographed',
    scheduled_at: '2026-12-21T14:00:00Z',
    reservation_id: null,
    gallery_id: 'syn-gallery-demo'
  },
  {
    job_id: '00000000-0000-4000-8000-000000000103',
    job_code: 'syn-job-003',
    title: 'Sessão sintética 03',
    notes: '',
    state: 'scheduled',
    scheduled_at: '2026-12-22T09:00:00Z',
    reservation_id: null,
    gallery_id: null
  }
];

const grouped = groupJobsByState(syntheticJobs);
assert.strictEqual(Object.keys(grouped.groups).length, JOB_STATES.length);
assert.strictEqual(grouped.counts.scheduled, 2);
assert.strictEqual(grouped.counts.photographed, 1);
assert.strictEqual(grouped.counts.delivered, 0);
assert.strictEqual(grouped.groups.scheduled.length, 2);

assert.strictEqual(filterJobsByState(syntheticJobs, 'all').length, 3);
assert.strictEqual(filterJobsByState(syntheticJobs, 'scheduled').length, 2);
assert.strictEqual(filterJobsByState(syntheticJobs, 'delivered').length, 0);

assert.strictEqual(formatCentsBrl(0), 'R$ 0,00');
assert.strictEqual(formatCentsBrl(125000), 'R$ 1.250,00');
assert.strictEqual(formatCentsBrl(-4550), '-R$ 45,50');
assert.strictEqual(formatCentsBrl(99), 'R$ 0,99');

assert.strictEqual(isFinanceReportEmpty(null), true);
assert.strictEqual(
  isFinanceReportEmpty({
    month: '2026-12',
    total_income_cents: 0,
    total_expense_cents: 0,
    net_cents: 0,
    total_budget_limit_cents: 0,
    total_budget_spent_cents: 0,
    total_budget_remaining_cents: 0,
    by_category: [],
    by_account: []
  }),
  true
);
assert.strictEqual(
  isFinanceReportEmpty({
    month: '2026-12',
    total_income_cents: 10000,
    total_expense_cents: 0,
    net_cents: 10000,
    total_budget_limit_cents: 0,
    total_budget_spent_cents: 0,
    total_budget_remaining_cents: 0,
    by_category: [],
    by_account: []
  }),
  false
);

const mappedReservations = mapReservationsWithResources(
  [
    { reservation_id: 'r1', resource_id: 'res-1', holder_id: 'syn-holder-01', title: 'Reserva A', status: 'active' },
    { reservation_id: 'r2', resource_id: 'res-missing', holder_id: 'syn-holder-02', title: 'Reserva B', status: 'active' }
  ],
  [{ resource_id: 'res-1', name: 'Estúdio Sintético A', resource_kind: 'studio' }]
);
assert.strictEqual(mappedReservations[0].resource_name, 'Estúdio Sintético A');
assert.strictEqual(mappedReservations[0].resource_kind, 'studio');
assert.strictEqual(mappedReservations[1].resource_name, 'res-missing');
assert.strictEqual(mappedReservations[1].resource_kind, 'unknown');

const err409 = Object.assign(new Error('invalid transition from scheduled to delivered'), { status: 409 });
assert.ok(formatTransitionError(err409).includes('HTTP 409'));
assert.ok(formatTransitionError(err409).includes('invalid transition from scheduled to delivered'));
const err500 = Object.assign(new Error('database operation failed'), { status: 500 });
assert.ok(formatTransitionError(err500).includes('HTTP 500'));

assert.strictEqual(toUtcIsoTimestamp('2026-12-21T10:30'), '2026-12-21T10:30:00.000Z');
assert.strictEqual(toUtcIsoTimestamp('invalid-date'), '');
assert.strictEqual(toUtcIsoTimestamp(''), '');

const testRefNowMs = Date.parse('2026-12-20T00:00:00.000Z');
const validJobPayload = buildCreateJobPayload({
  job_code: ' syn-job-010 ',
  title: ' Sessão sintética 10 ',
  scheduled_at: '2026-12-21T15:00',
  reservation_id: ' 00000000-0000-4000-8000-000000000201 ',
  gallery_id: ' ',
  notes: 'nota sintética'
}, testRefNowMs);
assert.deepStrictEqual(validJobPayload.payload, {
  job_code: 'syn-job-010',
  title: 'Sessão sintética 10',
  scheduled_at: '2026-12-21T15:00:00.000Z',
  reservation_id: '00000000-0000-4000-8000-000000000201',
  notes: 'nota sintética'
});
assert.ok(buildCreateJobPayload({ job_code: '', title: 'x', scheduled_at: '2026-12-21T10:00' }, testRefNowMs).error);
assert.ok(
  buildCreateJobPayload({ job_code: 'syn-past', title: 'Passado', scheduled_at: '2026-12-19T10:00' }, testRefNowMs).error,
  'buildCreateJobPayload must reject past timestamps'
);

const validReservationPayload = buildCreateReservationPayload({
  resource_id: 'res-1',
  holder_id: 'syn-holder-99',
  title: 'Reserva sintética teste',
  start_at: '2026-12-21T14:00',
  end_at: '2026-12-21T16:00'
}, testRefNowMs);
assert.deepStrictEqual(validReservationPayload.payload, {
  resource_id: 'res-1',
  holder_id: 'syn-holder-99',
  title: 'Reserva sintética teste',
  start_at: '2026-12-21T14:00:00.000Z',
  end_at: '2026-12-21T16:00:00.000Z'
});
assert.ok(
  buildCreateReservationPayload({
    resource_id: 'res-1',
    holder_id: 'syn-holder-99',
    title: 'Invalida',
    start_at: '2026-12-21T16:00',
    end_at: '2026-12-21T14:00'
  }, testRefNowMs).error
);
assert.ok(
  buildCreateReservationPayload({
    resource_id: 'res-1',
    holder_id: 'syn-holder-99',
    title: 'Passado',
    start_at: '2026-12-19T14:00',
    end_at: '2026-12-19T16:00'
  }, testRefNowMs).error,
  'buildCreateReservationPayload must reject past start_at timestamps'
);

assert.ok(formatJobActionError(Object.assign(new Error('linked booking reservation not found'), { status: 404 })).includes('HTTP 404'));
assert.ok(formatJobActionError(Object.assign(new Error('job_code already exists'), { status: 409 })).includes('HTTP 409'));
assert.ok(formatJobActionError(Object.assign(new Error('title must not be empty'), { status: 400 })).includes('HTTP 400'));
assert.ok(formatBookingActionError(Object.assign(new Error('slot overlaps'), { status: 409 }), 'create').includes('HTTP 409'));
assert.ok(formatBookingActionError(Object.assign(new Error('already cancelled'), { status: 409 }), 'cancel').includes('HTTP 409'));
assert.ok(formatBookingActionError(Object.assign(new Error('resource not found'), { status: 404 }), 'create').includes('HTTP 404'));

assert.deepStrictEqual(STUDY_REVIEW_OUTCOMES, ['correct', 'incorrect']);
assert.strictEqual(STUDY_REVIEW_OUTCOME_LABELS.correct, 'Acertou');
assert.strictEqual(STUDY_REVIEW_OUTCOME_LABELS.incorrect, 'Errou');

assert.deepStrictEqual(
  buildStudyReviewPayload({ outcome: ' correct ', reviewed_on: ' 2026-12-21 ' }).payload,
  { outcome: 'correct', reviewed_on: '2026-12-21' }
);
assert.deepStrictEqual(
  buildStudyReviewPayload({ outcome: 'incorrect', reviewed_on: '' }).payload,
  { outcome: 'incorrect' }
);
assert.ok(buildStudyReviewPayload({ outcome: 'easy' }).error);
assert.ok(buildStudyReviewPayload({ outcome: 'correct', reviewed_on: '21/12/2026' }).error);

const successCorrectMsg = formatStudyReviewSuccess(
  {
    review: {
      outcome: 'correct',
      next_interval_days: 3,
      next_due_on: '2026-12-24'
    },
    card: {
      front: 'Pergunta sintética?',
      last_interval_days: 3,
      due_on: '2026-12-24'
    }
  },
  'Pergunta sintética?'
);
assert.ok(successCorrectMsg.includes('Acertou'));
assert.ok(successCorrectMsg.includes('3 dias'));
assert.ok(successCorrectMsg.includes('2026-12-24'));

const successFallbackMsg = formatStudyReviewSuccess(
  {
    review: { outcome: 'incorrect' },
    card: { front: 'Cartão sintético 2', last_interval_days: 1, due_on: '2026-12-22' }
  }
);
assert.ok(successFallbackMsg.includes('Errou'));
assert.ok(successFallbackMsg.includes('1 dia'));
assert.ok(successFallbackMsg.includes('2026-12-22'));

assert.ok(formatStudyReviewError(Object.assign(new Error('study card not found'), { status: 404 })).includes('HTTP 404'));
assert.ok(formatStudyReviewError(Object.assign(new Error('unsupported review outcome'), { status: 400 })).includes('HTTP 400'));
assert.ok(formatStudyReviewError(Object.assign(new Error('conflict'), { status: 409 })).includes('HTTP 409'));
assert.ok(formatStudyReviewError(Object.assign(new Error('internal error'), { status: 500 })).includes('HTTP 500'));
assert.strictEqual(formatStudyReviewError(new Error('Falha de rede')), 'Falha de rede');

// Hedla quick transaction pure helpers (zero floating-point arithmetic)
assert.deepStrictEqual(FINANCE_CATEGORY_KINDS, ['expense', 'income']);
assert.strictEqual(FINANCE_CATEGORY_KIND_LABELS.expense, 'Despesa');
assert.strictEqual(FINANCE_CATEGORY_KIND_LABELS.income, 'Receita');

assert.deepStrictEqual(parseBrlToCents('125,50'), { cents: 12550 });
assert.deepStrictEqual(parseBrlToCents('19,90'), { cents: 1990 });
assert.deepStrictEqual(parseBrlToCents('0,01'), { cents: 1 });
assert.deepStrictEqual(parseBrlToCents('100,5'), { cents: 10050 });
assert.deepStrictEqual(parseBrlToCents('100'), { cents: 10000 });
assert.deepStrictEqual(parseBrlToCents('1.250,00'), { cents: 125000 });
assert.deepStrictEqual(parseBrlToCents('1.250'), { cents: 125000 });
assert.deepStrictEqual(parseBrlToCents('R$ 42,99'), { cents: 4299 });
assert.deepStrictEqual(parseBrlToCents('42.99'), { cents: 4299 });
assert.deepStrictEqual(parseBrlToCents('0012,05'), { cents: 1205 });

assert.ok(parseBrlToCents('').error);
assert.ok(parseBrlToCents('   ').error);
assert.ok(parseBrlToCents('R$').error);
assert.ok(parseBrlToCents('0').error);
assert.ok(parseBrlToCents('0,00').error);
assert.ok(parseBrlToCents('-10,00').error);
assert.ok(parseBrlToCents('+10,00').error);
assert.ok(parseBrlToCents('10,123').error);
assert.ok(parseBrlToCents('10.1234').error);
assert.ok(parseBrlToCents('1e2').error);
assert.ok(parseBrlToCents('abc').error);
assert.ok(parseBrlToCents('12,34,56').error);
assert.ok(parseBrlToCents('9999999999999999,99').error);
assert.strictEqual(MAX_FINANCE_AMOUNT_CENTS, 100000000000);
assert.deepStrictEqual(parseBrlToCents('1.000.000.000,00'), { cents: MAX_FINANCE_AMOUNT_CENTS });
assert.ok(parseBrlToCents('1.000.000.000,01').error);

assert.deepStrictEqual(FINANCE_RECONCILIATION_STATES, ['pending', 'cleared', 'reconciled']);
assert.strictEqual(FINANCE_RECONCILIATION_LABELS.pending, 'Pendente');
assert.strictEqual(FINANCE_RECONCILIATION_LABELS.cleared, 'Conferido');
assert.strictEqual(FINANCE_RECONCILIATION_LABELS.reconciled, 'Conciliado');
assert.strictEqual(
  verifyAccountLedgerConservation({
    month_income_cents: 150000,
    month_expense_cents: 60000,
    month_net_cents: 90000,
    ending_balance_cents: 210000,
    cleared_balance_cents: 225000,
    pending_net_cents: -15000
  }),
  true
);
assert.strictEqual(
  verifyAccountLedgerConservation({
    month_income_cents: 150000,
    month_expense_cents: 60000,
    month_net_cents: 90000,
    ending_balance_cents: 210000,
    cleared_balance_cents: 200000,
    pending_net_cents: 0
  }),
  false
);
assert.strictEqual(
  verifyAccountLedgerConservation({
    month_income_cents: 150000.5,
    month_expense_cents: 60000,
    month_net_cents: 90000.5,
    ending_balance_cents: 210000,
    cleared_balance_cents: 210000,
    pending_net_cents: 0
  }),
  false
);

const syntheticAccounts = [
  { account_id: '00000000-0000-4000-8000-000000000501', name: 'Conta Sintética', account_type: 'checking', currency: 'BRL', initial_balance_cents: 0 }
];
const syntheticCategories = [
  { category_id: '00000000-0000-4000-8000-000000000601', name: 'Equipamento Sintético', kind: 'expense' },
  { category_id: '00000000-0000-4000-8000-000000000602', name: 'Ensaio Sintético', kind: 'income' }
];
assert.strictEqual(filterCategoriesByKind(syntheticCategories, 'expense').length, 1);
assert.strictEqual(filterCategoriesByKind(syntheticCategories, 'income').length, 1);
assert.strictEqual(filterCategoriesByKind(syntheticCategories, 'unknown').length, 0);

const validTxPayload = buildCreateTransactionPayload({
  account_id: ' 00000000-0000-4000-8000-000000000501 ',
  category_id: ' 00000000-0000-4000-8000-000000000601 ',
  amount: '1.234,56',
  occurred_on: '2026-12-20',
  description: ' syn-tx-01 '
});
assert.deepStrictEqual(validTxPayload.payload, {
  account_id: '00000000-0000-4000-8000-000000000501',
  category_id: '00000000-0000-4000-8000-000000000601',
  amount_cents: 123456,
  occurred_on: '2026-12-20',
  description: 'syn-tx-01'
});
assert.ok(buildCreateTransactionPayload({ account_id: '', category_id: 'c1', amount: '10,00', occurred_on: '2026-12-20' }).error);
assert.ok(buildCreateTransactionPayload({ account_id: 'a1', category_id: '', amount: '10,00', occurred_on: '2026-12-20' }).error);
assert.ok(buildCreateTransactionPayload({ account_id: 'a1', category_id: 'c1', amount: '10,999', occurred_on: '2026-12-20' }).error);
assert.ok(buildCreateTransactionPayload({ account_id: 'a1', category_id: 'c1', amount: '10,00', occurred_on: '2026-02-30' }).error);

const txSuccessMsg = formatFinanceActionSuccess(
  { category_kind: 'expense', amount_cents: 123456, occurred_on: '2026-12-20' },
  'Conta Sintética',
  'Equipamento Sintético'
);
assert.ok(txSuccessMsg.includes('Despesa'));
assert.ok(txSuccessMsg.includes('R$ 1.234,56'));
assert.ok(txSuccessMsg.includes('Equipamento Sintético'));
assert.ok(txSuccessMsg.includes('Conta Sintética'));
assert.ok(txSuccessMsg.includes('2026-12-20'));

assert.ok(formatFinanceActionError(Object.assign(new Error('authentication required'), { status: 401 })).includes('HTTP 401'));
assert.ok(formatFinanceActionError(Object.assign(new Error('owner or member role required'), { status: 403 })).includes('HTTP 403'));
assert.ok(formatFinanceActionError(Object.assign(new Error('amount_cents must be greater than zero'), { status: 400 })).includes('HTTP 400'));
assert.ok(formatFinanceActionError(Object.assign(new Error('account not found'), { status: 404 })).includes('HTTP 404'));
assert.ok(formatFinanceActionError(Object.assign(new Error('conflict'), { status: 409 })).includes('HTTP 409'));
assert.ok(formatFinanceActionError(Object.assign(new Error('internal error'), { status: 500 })).includes('HTTP 500'));
assert.strictEqual(formatFinanceActionError(new Error('Falha de rede')), 'Falha de rede');

// Hedla account/category setup pure helpers
assert.deepStrictEqual(FINANCE_ACCOUNT_TYPES, ['checking', 'savings', 'cash', 'credit', 'other']);
assert.strictEqual(FINANCE_ACCOUNT_TYPE_LABELS.checking, 'Conta corrente');
assert.strictEqual(FINANCE_ACCOUNT_TYPE_LABELS.other, 'Outra');

const validAccountPayload = buildCreateAccountPayload({ name: ' syn-acc-01 ', account_type: 'checking' });
assert.deepStrictEqual(validAccountPayload.payload, { name: 'syn-acc-01', account_type: 'checking' });
assert.ok(buildCreateAccountPayload({ name: '   ', account_type: 'checking' }).error);
assert.ok(buildCreateAccountPayload({ name: 'syn-acc-01', account_type: 'crypto' }).error);

const validCategoryPayload = buildCreateCategoryPayload({ name: ' syn-cat-01 ', kind: 'expense' });
assert.deepStrictEqual(validCategoryPayload.payload, { name: 'syn-cat-01', kind: 'expense' });
assert.ok(buildCreateCategoryPayload({ name: '', kind: 'expense' }).error);
assert.ok(buildCreateCategoryPayload({ name: 'syn-cat-01', kind: 'transfer' }).error);

assert.ok(formatFinanceAccountSuccess({ name: 'syn-acc-01', account_type: 'checking' }).includes('Conta corrente'));
assert.ok(formatFinanceCategorySuccess({ name: 'syn-cat-01', kind: 'income' }).includes('Receita'));
assert.ok(formatFinanceSetupError(Object.assign(new Error('authentication required'), { status: 401 }), 'account').includes('HTTP 401'));
assert.ok(formatFinanceSetupError(Object.assign(new Error('owner or member role required'), { status: 403 }), 'category').includes('HTTP 403'));
assert.ok(formatFinanceSetupError(Object.assign(new Error('account name must not be empty'), { status: 400 }), 'account').includes('HTTP 400'));
assert.ok(formatFinanceSetupError(Object.assign(new Error('category already exists'), { status: 409 }), 'category').includes('HTTP 409'));
assert.ok(formatFinanceSetupError(Object.assign(new Error('internal error'), { status: 500 }), 'account').includes('HTTP 500'));
assert.strictEqual(formatFinanceSetupError(new Error('Falha de rede'), 'category'), 'Falha de rede');

// 3. Store state transitions (empty/loading/error/ready + 409 preserves loaded jobs and reservations)
const store = createDashboardStore();
assert.strictEqual(store.getState().jobs.status, 'empty');
assert.strictEqual(store.getState().booking.status, 'empty');
assert.strictEqual(store.getState().study.status, 'empty');
assert.strictEqual(store.getState().finance.status, 'empty');

store.setJobsLoading();
assert.strictEqual(store.getState().jobs.status, 'loading');
store.setJobsError('falha simulada');
assert.strictEqual(store.getState().jobs.status, 'error');
store.setJobs(syntheticJobs);
assert.strictEqual(store.getState().jobs.status, 'ready');

store.setJobTransitionError(formatTransitionError(err409));
assert.strictEqual(store.getState().jobs.status, 'ready', '409 transition error must keep jobs visible');
assert.ok(store.getState().jobs.transitionError.includes('HTTP 409'));

store.setJobCreateError('Referência não encontrada (HTTP 404)');
assert.strictEqual(store.getState().jobs.status, 'ready', '404 create error must keep jobs visible');
assert.ok(store.getState().jobs.createError.includes('HTTP 404'));

store.setJobActionSuccess('Trabalho criado.');
store.setJobsLoading({ preserveSuccess: true });
assert.strictEqual(store.getState().jobs.actionSuccess, 'Trabalho criado.');
store.setJobs(syntheticJobs, { preserveSuccess: true });
assert.strictEqual(store.getState().jobs.actionSuccess, 'Trabalho criado.');

store.applyUpdatedJob({ ...syntheticJobs[0], state: 'photographed' });
assert.strictEqual(store.getState().jobs.transitionError, '');
assert.strictEqual(store.getState().jobs.items[0].state, 'photographed');

store.setBooking(mappedReservations, '2026-12-21', [{ resource_id: 'res-1', name: 'Estúdio Sintético A', resource_kind: 'studio' }]);
assert.strictEqual(store.getState().booking.status, 'ready');
store.setBookingActionError('Conflito de horário na reserva (HTTP 409)');
assert.strictEqual(store.getState().booking.status, 'ready', '409 booking error must keep reservations visible');
store.setBookingActionSuccess('Reserva criada.');
store.setBooking(mappedReservations, '2026-12-21', undefined, { preserveSuccess: true });
assert.strictEqual(store.getState().booking.actionSuccess, 'Reserva criada.');

const syntheticQueue = {
  as_of: '2026-12-21',
  due_count: 1,
  cards: [
    {
      card_id: '00000000-0000-4000-8000-000000000301',
      front: 'Pergunta sintética?',
      back: 'Resposta sintética.',
      tags: ['syn'],
      reps: 1,
      lapses: 0,
      last_interval_days: 1,
      due_on: '2026-12-21'
    }
  ]
};
store.setStudyQueue(syntheticQueue);
assert.strictEqual(store.getState().study.status, 'ready');
store.setStudyCardInFlight('00000000-0000-4000-8000-000000000301', true);
assert.strictEqual(store.getState().study.inFlightCardIds['00000000-0000-4000-8000-000000000301'], true);
store.setStudyCardInFlight('00000000-0000-4000-8000-000000000301', false);
assert.strictEqual(store.getState().study.inFlightCardIds['00000000-0000-4000-8000-000000000301'], undefined);
store.setStudyActionError('Erro ao registrar revisão (HTTP 404)');
assert.strictEqual(store.getState().study.status, 'ready', 'study review error must keep loaded cards visible');
assert.strictEqual(store.getState().study.cards.length, 1);
store.setStudyActionSuccess(successCorrectMsg);
store.setStudyLoading({ preserveSuccess: true });
assert.strictEqual(store.getState().study.actionSuccess, successCorrectMsg);
store.setStudyQueue({ as_of: '2026-12-21', due_count: 0, cards: [] }, { preserveSuccess: true });
assert.strictEqual(store.getState().study.status, 'empty');
assert.strictEqual(store.getState().study.actionSuccess, successCorrectMsg);

store.setFinanceMetadata(syntheticAccounts, syntheticCategories);
assert.strictEqual(store.getState().finance.accounts.length, 1);
assert.strictEqual(store.getState().finance.categories.length, 2);
store.setFinanceReport({
  month: '2026-12',
  total_income_cents: 50000,
  total_expense_cents: 15000,
  net_cents: 35000,
  total_budget_limit_cents: 30000,
  total_budget_spent_cents: 15000,
  total_budget_remaining_cents: 15000,
  by_category: [],
  by_account: []
});
assert.strictEqual(store.getState().finance.status, 'ready');
store.setFinanceTxInFlight(true);
assert.strictEqual(store.getState().finance.txInFlight, true);
store.setFinanceTxInFlight(false);
assert.strictEqual(store.getState().finance.txInFlight, false);
store.setFinanceAccountInFlight(true);
assert.strictEqual(store.getState().finance.accountInFlight, true);
store.setFinanceAccountInFlight(false);
assert.strictEqual(store.getState().finance.accountInFlight, false);
store.setFinanceCategoryInFlight(true);
assert.strictEqual(store.getState().finance.categoryInFlight, true);
store.setFinanceCategoryInFlight(false);
assert.strictEqual(store.getState().finance.categoryInFlight, false);
store.setFinanceActionError('Conta não encontrada (HTTP 404)');
assert.strictEqual(store.getState().finance.status, 'ready', 'finance tx error must keep loaded report visible');
assert.ok(store.getState().finance.actionError.includes('HTTP 404'));
store.setFinanceActionSuccess(txSuccessMsg);
store.setFinanceLoading({ preserveSuccess: true });
assert.strictEqual(store.getState().finance.actionSuccess, txSuccessMsg);
store.setFinanceReport({
  month: '2026-12',
  total_income_cents: 50000,
  total_expense_cents: 138456,
  net_cents: -88456,
  total_budget_limit_cents: 30000,
  total_budget_spent_cents: 138456,
  total_budget_remaining_cents: -108456,
  by_category: [],
  by_account: []
}, { preserveSuccess: true });
assert.strictEqual(store.getState().finance.status, 'ready');
assert.strictEqual(store.getState().finance.actionSuccess, txSuccessMsg);

// 4. End-to-end API client test against ephemeral localhost HTTP stub
const jobsDb = syntheticJobs.map((j) => ({ ...j }));
const resourcesDb = [{ resource_id: 'res-1', name: 'Estúdio Sintético A', resource_kind: 'studio' }];
const reservationsDb = [
  {
    reservation_id: '00000000-0000-4000-8000-000000000201',
    resource_id: 'res-1',
    holder_id: 'syn-holder-01',
    title: 'Reserva Sintética',
    notes: '',
    start_at: '2026-12-21T10:00:00Z',
    end_at: '2026-12-21T12:00:00Z',
    status: 'active'
  }
];
const studyCardsDb = [
  {
    card_id: '00000000-0000-4000-8000-000000000301',
    front: 'Pergunta sintética?',
    back: 'Resposta sintética.',
    tags: ['syn'],
    reps: 1,
    lapses: 0,
    last_interval_days: 1,
    due_on: '2026-12-21'
  }
];
const financeAccountsDb = syntheticAccounts.map((a) => ({ ...a }));
const financeCategoriesDb = syntheticCategories.map((c) => ({ ...c }));
const financeTxDb = [];

const server = http.createServer((req, res) => {
  const url = new URL(req.url, 'http://127.0.0.1');
  const sendJson = (status, body) => {
    res.writeHead(status, { 'content-type': 'application/json' });
    res.end(JSON.stringify(body));
  };

  let rawBody = '';
  req.on('data', (chunk) => {
    rawBody += chunk;
  });
  req.on('end', () => {
    if (req.method === 'GET' && url.pathname === '/health') {
      return sendJson(200, { status: 'ok', ai_enabled: false });
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/jobs') {
      return sendJson(200, jobsDb);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/jobs') {
      const body = JSON.parse(rawBody);
      if (jobsDb.some((j) => j.job_code === body.job_code)) {
        return sendJson(409, { error: `job_code '${body.job_code}' already exists` });
      }
      if (body.reservation_id && !reservationsDb.some((r) => r.reservation_id === body.reservation_id)) {
        return sendJson(404, { error: `linked booking reservation '${body.reservation_id}' not found` });
      }
      const created = {
        job_id: `00000000-0000-4000-8000-0000000001${String(jobsDb.length + 10)}`,
        job_code: body.job_code,
        title: body.title,
        notes: body.notes || '',
        state: 'scheduled',
        scheduled_at: body.scheduled_at,
        reservation_id: body.reservation_id || null,
        gallery_id: body.gallery_id || null
      };
      jobsDb.push(created);
      return sendJson(201, created);
    }
    const transitionMatch = url.pathname.match(/^\/api\/v1\/jobs\/([^/]+)\/transition$/);
    if (req.method === 'POST' && transitionMatch) {
      const jobId = decodeURIComponent(transitionMatch[1]);
      const job = jobsDb.find((j) => j.job_id === jobId);
      if (!job) return sendJson(404, { error: 'job not found' });
      const body = JSON.parse(rawBody);
      if (job.state === 'scheduled' && body.target_state === 'photographed') {
        job.state = 'photographed';
        return sendJson(200, job);
      }
      return sendJson(409, {
        error: `invalid job state transition from '${job.state}' to '${body.target_state}'`
      });
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/booking/resources') {
      return sendJson(200, resourcesDb);
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/booking/reservations') {
      return sendJson(200, reservationsDb);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/booking/reservations') {
      const body = JSON.parse(rawBody);
      if (!resourcesDb.some((r) => r.resource_id === body.resource_id)) {
        return sendJson(404, { error: `booking resource '${body.resource_id}' not found` });
      }
      const startMs = Date.parse(body.start_at);
      const endMs = Date.parse(body.end_at);
      const overlaps = reservationsDb.some((r) =>
        r.status === 'active' &&
        r.resource_id === body.resource_id &&
        startMs < Date.parse(r.end_at) &&
        endMs > Date.parse(r.start_at)
      );
      if (overlaps) {
        return sendJson(409, { error: 'requested slot overlaps an existing active reservation' });
      }
      const created = {
        reservation_id: `00000000-0000-4000-8000-0000000002${String(reservationsDb.length + 10)}`,
        resource_id: body.resource_id,
        holder_id: body.holder_id,
        title: body.title,
        notes: body.notes || '',
        start_at: body.start_at,
        end_at: body.end_at,
        status: 'active'
      };
      reservationsDb.push(created);
      return sendJson(201, created);
    }
    const cancelMatch = url.pathname.match(/^\/api\/v1\/booking\/reservations\/([^/]+)\/cancel$/);
    if (req.method === 'POST' && cancelMatch) {
      const resId = decodeURIComponent(cancelMatch[1]);
      const found = reservationsDb.find((r) => r.reservation_id === resId);
      if (!found) return sendJson(404, { error: `reservation '${resId}' not found` });
      if (found.status === 'cancelled') {
        return sendJson(409, { error: `reservation '${resId}' is already cancelled` });
      }
      found.status = 'cancelled';
      return sendJson(200, found);
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/study/queue') {
      const asOf = url.searchParams.get('date') || '2026-12-21';
      const dueCards = studyCardsDb.filter((c) => c.due_on <= asOf);
      return sendJson(200, {
        as_of: asOf,
        due_count: dueCards.length,
        cards: dueCards
      });
    }
    const reviewMatch = url.pathname.match(/^\/api\/v1\/study\/cards\/([^/]+)\/reviews$/);
    if (req.method === 'POST' && reviewMatch) {
      const cardId = decodeURIComponent(reviewMatch[1]);
      const card = studyCardsDb.find((c) => c.card_id === cardId);
      if (!card) return sendJson(404, { error: `study card '${cardId}' not found` });
      const body = JSON.parse(rawBody);
      if (body.outcome !== 'correct' && body.outcome !== 'incorrect') {
        return sendJson(400, { error: `unsupported review outcome: ${body.outcome}` });
      }
      const prevInterval = card.last_interval_days;
      const nextInterval = body.outcome === 'correct' ? 3 : 1;
      const nextDueOn = body.outcome === 'correct' ? '2026-12-24' : '2026-12-22';
      card.last_interval_days = nextInterval;
      card.due_on = nextDueOn;
      if (body.outcome === 'correct') {
        card.reps += 1;
      } else {
        card.lapses += 1;
      }
      return sendJson(201, {
        review: {
          review_id: '00000000-0000-4000-8000-000000000401',
          card_id: card.card_id,
          outcome: body.outcome,
          reviewed_on: body.reviewed_on || '2026-12-21',
          previous_interval_days: prevInterval,
          next_interval_days: nextInterval,
          next_due_on: nextDueOn,
          stability_days: nextInterval,
          difficulty: 5.0,
          explanation: 'synthetic stub review',
          reviewed_at: '2026-12-21T10:00:00Z'
        },
        card
      });
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/finance/accounts') {
      return sendJson(200, financeAccountsDb);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/finance/accounts') {
      const body = JSON.parse(rawBody);
      const name = String(body.name || '').trim();
      if (!name) {
        return sendJson(400, { error: 'account name must not be empty' });
      }
      if (!FINANCE_ACCOUNT_TYPES.includes(body.account_type)) {
        return sendJson(400, { error: `unsupported account_type: ${body.account_type}` });
      }
      const created = {
        account_id: `00000000-0000-4000-8000-0000000005${String(financeAccountsDb.length + 10)}`,
        name,
        account_type: body.account_type,
        currency: 'BRL',
        initial_balance_cents: 0,
        created_at: '2026-12-20T12:00:00Z'
      };
      financeAccountsDb.push(created);
      return sendJson(201, created);
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/finance/categories') {
      return sendJson(200, financeCategoriesDb);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/finance/categories') {
      const body = JSON.parse(rawBody);
      const name = String(body.name || '').trim();
      if (!name) {
        return sendJson(400, { error: 'category name must not be empty' });
      }
      if (!FINANCE_CATEGORY_KINDS.includes(body.kind)) {
        return sendJson(400, { error: `unsupported category kind: ${body.kind}` });
      }
      if (financeCategoriesDb.some((c) => c.name === name && c.kind === body.kind)) {
        return sendJson(409, { error: `category '${name}' (${body.kind}) already exists` });
      }
      const created = {
        category_id: `00000000-0000-4000-8000-0000000006${String(financeCategoriesDb.length + 10)}`,
        name,
        kind: body.kind,
        created_at: '2026-12-20T12:00:00Z'
      };
      financeCategoriesDb.push(created);
      return sendJson(201, created);
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/finance/transactions') {
      return sendJson(200, financeTxDb);
    }
    if (req.method === 'POST' && url.pathname === '/api/v1/finance/transactions') {
      const body = JSON.parse(rawBody);
      if (!Number.isInteger(body.amount_cents) || body.amount_cents <= 0) {
        return sendJson(400, { error: 'amount_cents must be greater than zero' });
      }
      const acc = financeAccountsDb.find((a) => a.account_id === body.account_id);
      if (!acc) {
        return sendJson(404, { error: `account '${body.account_id}' not found` });
      }
      const cat = financeCategoriesDb.find((c) => c.category_id === body.category_id);
      if (!cat) {
        return sendJson(404, { error: `category '${body.category_id}' not found` });
      }
      const created = {
        transaction_id: `00000000-0000-4000-8000-0000000007${String(financeTxDb.length + 10)}`,
        account_id: body.account_id,
        category_id: body.category_id,
        category_kind: cat.kind,
        amount_cents: body.amount_cents,
        occurred_on: body.occurred_on,
        description: body.description || '',
        reconciliation_status: 'pending',
        created_at: '2026-12-20T12:00:00Z'
      };
      financeTxDb.push(created);
      return sendJson(201, created);
    }
    const txReconMatch = url.pathname.match(/^\/api\/v1\/finance\/transactions\/([^/]+)\/reconciliation$/);
    if (req.method === 'PATCH' && txReconMatch) {
      if (!req.headers['x-requested-with']) {
        return sendJson(403, { error: 'missing required X-Requested-With header' });
      }
      const txId = decodeURIComponent(txReconMatch[1]);
      const tx = financeTxDb.find((t) => t.transaction_id === txId);
      if (!tx) {
        return sendJson(404, { error: `transaction '${txId}' not found` });
      }
      const body = JSON.parse(rawBody);
      if (body.status === 'reconciled') {
        return sendJson(400, { error: 'entries can only reach reconciled status via account statement reconciliation' });
      }
      tx.reconciliation_status = body.status;
      tx.cleared_at = body.status === 'cleared' ? '2026-12-20T12:30:00Z' : undefined;
      return sendJson(200, tx);
    }
    const acctReconMatch = url.pathname.match(/^\/api\/v1\/finance\/accounts\/([^/]+)\/reconciliations$/);
    if (acctReconMatch) {
      const accId = decodeURIComponent(acctReconMatch[1]);
      const acc = financeAccountsDb.find((a) => a.account_id === accId);
      if (!acc) {
        return sendJson(404, { error: `account '${accId}' not found` });
      }
      acc._reconciliations = acc._reconciliations || [];
      if (req.method === 'GET') {
        return sendJson(200, acc._reconciliations);
      }
      if (req.method === 'POST') {
        if (!req.headers['x-requested-with']) {
          return sendJson(403, { error: 'missing required X-Requested-With header' });
        }
        const body = JSON.parse(rawBody);
        const clearedNet = financeTxDb
          .filter((t) => t.account_id === accId && t.occurred_on <= body.statement_date && (t.reconciliation_status === 'cleared' || t.reconciliation_status === 'reconciled'))
          .reduce((sum, t) => sum + (t.category_kind === 'income' ? t.amount_cents : -t.amount_cents), 0);
        const clearedBalance = (acc.initial_balance_cents || 0) + clearedNet;
        if (body.statement_balance_cents !== clearedBalance) {
          return sendJson(409, { error: 'statement balance mismatch' });
        }
        const rec = {
          reconciliation_id: `00000000-0000-4000-8000-0000000008${String(acc._reconciliations.length + 10)}`,
          account_id: accId,
          statement_date: body.statement_date,
          statement_balance_cents: body.statement_balance_cents,
          cleared_balance_cents: clearedBalance,
          reconciled_entries_count: 1,
          created_at: '2026-12-20T13:00:00Z'
        };
        acc._reconciliations.push(rec);
        return sendJson(201, rec);
      }
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/finance/reports/monthly') {
      const extraIncome = financeTxDb
        .filter((tx) => tx.category_kind === 'income')
        .reduce((sum, tx) => sum + tx.amount_cents, 0);
      const extraExpense = financeTxDb
        .filter((tx) => tx.category_kind === 'expense')
        .reduce((sum, tx) => sum + tx.amount_cents, 0);
      const totalIncome = 50000 + extraIncome;
      const totalExpense = 15000 + extraExpense;
      return sendJson(200, {
        month: url.searchParams.get('month') || '2026-12',
        total_income_cents: totalIncome,
        total_expense_cents: totalExpense,
        net_cents: totalIncome - totalExpense,
        total_budget_limit_cents: 30000,
        total_budget_spent_cents: totalExpense,
        total_budget_remaining_cents: 30000 - totalExpense,
        by_category: [],
        by_account: []
      });
    }
    return sendJson(404, { error: 'not found' });
  });
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
const { port } = server.address();
const client = createDashboardApiClient(`http://127.0.0.1:${port}`);

try {
  const health = await client.checkHealth();
  assert.strictEqual(health.status, 'ok');

  const jobs = await client.listJobs();
  assert.strictEqual(jobs.length, 3);

  const createdJob = await client.createJob(validJobPayload.payload);
  assert.strictEqual(createdJob.job_code, 'syn-job-010');

  await assert.rejects(
    () => client.createJob({ ...validJobPayload.payload }),
    (err) => err.status === 409
  );
  await assert.rejects(
    () => client.createJob({
      job_code: 'syn-job-404',
      title: 'Ref inexistente',
      scheduled_at: '2026-12-21T15:00:00Z',
      reservation_id: '00000000-0000-4000-8000-000000009999'
    }),
    (err) => err.status === 404
  );

  const transitioned = await client.transitionJob(jobs[0].job_id, { target_state: 'photographed' });
  assert.strictEqual(transitioned.state, 'photographed');

  await assert.rejects(
    () => client.transitionJob(jobs[1].job_id, { target_state: 'delivered' }),
    (err) => err.status === 409
  );

  const resources = await client.listResources();
  assert.strictEqual(resources.length, 1);

  const reservations = await client.listReservations({ date: '2026-12-21', include_cancelled: 'false' });
  assert.strictEqual(reservations.length, 1);

  const createdRes = await client.createReservation(validReservationPayload.payload);
  assert.strictEqual(createdRes.status, 'active');

  await assert.rejects(
    () => client.createReservation({
      resource_id: 'res-1',
      holder_id: 'syn-holder-conflict',
      title: 'Conflito',
      start_at: '2026-12-21T11:00:00Z',
      end_at: '2026-12-21T13:00:00Z'
    }),
    (err) => err.status === 409
  );

  const cancelled = await client.cancelReservation(createdRes.reservation_id);
  assert.strictEqual(cancelled.status, 'cancelled');

  await assert.rejects(
    () => client.cancelReservation(createdRes.reservation_id),
    (err) => err.status === 409
  );

  const queue = await client.getStudyQueue({ date: '2026-12-21' });
  assert.strictEqual(queue.due_count, 1);

  const reviewResult = await client.recordStudyReview(queue.cards[0].card_id, {
    outcome: 'correct',
    reviewed_on: '2026-12-21'
  });
  assert.strictEqual(reviewResult.review.next_interval_days, 3);
  assert.strictEqual(reviewResult.review.next_due_on, '2026-12-24');
  assert.strictEqual(reviewResult.card.reps, 2);

  const refreshedQueue = await client.getStudyQueue({ date: '2026-12-21' });
  assert.strictEqual(refreshedQueue.due_count, 0);

  await assert.rejects(
    () => client.recordStudyReview(queue.cards[0].card_id, { outcome: 'invalid' }),
    (err) => err.status === 400
  );
  await assert.rejects(
    () => client.recordStudyReview('00000000-0000-4000-8000-000000009999', { outcome: 'correct' }),
    (err) => err.status === 404
  );

  const report = await client.getMonthlyFinanceReport('2026-12');
  assert.strictEqual(report.net_cents, 35000);

  const accounts = await client.listFinanceAccounts();
  assert.strictEqual(accounts.length, 1);
  const categories = await client.listFinanceCategories();
  assert.strictEqual(categories.length, 2);

  const createdAcc = await client.createFinanceAccount(validAccountPayload.payload);
  assert.strictEqual(createdAcc.name, 'syn-acc-01');
  assert.strictEqual(createdAcc.account_type, 'checking');
  assert.strictEqual((await client.listFinanceAccounts()).length, 2);
  await assert.rejects(
    () => client.createFinanceAccount({ name: '   ', account_type: 'checking' }),
    (err) => err.status === 400
  );

  const createdCat = await client.createFinanceCategory(validCategoryPayload.payload);
  assert.strictEqual(createdCat.name, 'syn-cat-01');
  assert.strictEqual(createdCat.kind, 'expense');
  assert.strictEqual((await client.listFinanceCategories()).length, 3);
  await assert.rejects(
    () => client.createFinanceCategory({ name: '', kind: 'expense' }),
    (err) => err.status === 400
  );
  await assert.rejects(
    () => client.createFinanceCategory({ ...validCategoryPayload.payload }),
    (err) => err.status === 409
  );

  const createdTx = await client.createFinanceTransaction(validTxPayload.payload);
  assert.strictEqual(createdTx.amount_cents, 123456);
  assert.strictEqual(createdTx.category_kind, 'expense');

  await assert.rejects(
    () => client.createFinanceTransaction({ ...validTxPayload.payload, amount_cents: 0 }),
    (err) => err.status === 400
  );
  await assert.rejects(
    () => client.createFinanceTransaction({ ...validTxPayload.payload, account_id: '00000000-0000-4000-8000-000000009999' }),
    (err) => err.status === 404
  );

  const refreshedReport = await client.getMonthlyFinanceReport('2026-12');
  assert.strictEqual(refreshedReport.total_expense_cents, 15000 + 123456);
  assert.strictEqual(refreshedReport.net_cents, 50000 - (15000 + 123456));

  const listedTxs = await client.listFinanceTransactions({ month: '2026-12' });
  assert.strictEqual(listedTxs.length, 1);
  assert.strictEqual(listedTxs[0].reconciliation_status, 'pending');

  const clearedTx = await client.updateFinanceTransactionReconciliation(createdTx.transaction_id, {
    status: 'cleared'
  });
  assert.strictEqual(clearedTx.reconciliation_status, 'cleared');

  await assert.rejects(
    () => client.reconcileFinanceAccount(validTxPayload.payload.account_id, {
      statement_date: '2026-12-20',
      statement_balance_cents: 0
    }),
    (err) => err.status === 409
  );
  const reconciled = await client.reconcileFinanceAccount(validTxPayload.payload.account_id, {
    statement_date: '2026-12-20',
    statement_balance_cents: -123456
  });
  assert.strictEqual(reconciled.cleared_balance_cents, -123456);
  const reconHistory = await client.listFinanceAccountReconciliations(validTxPayload.payload.account_id);
  assert.strictEqual(reconHistory.length, 1);
} finally {
  await new Promise((resolve) => server.close(resolve));
}

// 9. Tailscale/session guard & RBAC / pt-BR role helpers
const {
  isLocalOrTailscaleHost,
  evaluateAdminAccessGuard,
  formatRoleLabelPtBr,
  canPerformAdminAction
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));

assert.strictEqual(isLocalOrTailscaleHost('localhost'), true);
assert.strictEqual(isLocalOrTailscaleHost('127.0.0.1'), true);
assert.strictEqual(isLocalOrTailscaleHost('::1'), true);
assert.strictEqual(isLocalOrTailscaleHost('studio.tailnet.ts.net'), true);
assert.strictEqual(isLocalOrTailscaleHost('100.64.0.1'), true);
assert.strictEqual(isLocalOrTailscaleHost('100.127.255.254'), true);
assert.strictEqual(isLocalOrTailscaleHost('100.63.0.1'), false);
assert.strictEqual(isLocalOrTailscaleHost('tenorio.fot.br'), false);

assert.strictEqual(
  evaluateAdminAccessGuard({ hostname: 'tenorio.fot.br', user: { username: 'owner' } }).reason,
  'non_tailscale_host'
);
assert.strictEqual(
  evaluateAdminAccessGuard({ hostname: '100.64.0.10', user: null }).reason,
  'missing_session'
);
assert.strictEqual(
  evaluateAdminAccessGuard({ hostname: '100.64.0.10', user: { username: 'owner' } }).allowed,
  true
);

assert.strictEqual(formatRoleLabelPtBr('owner'), 'Proprietário');
assert.strictEqual(formatRoleLabelPtBr('member'), 'Membro');
assert.strictEqual(formatRoleLabelPtBr('viewer'), 'Visualizador');
assert.strictEqual(formatRoleLabelPtBr('unknown'), 'Não identificado');

assert.strictEqual(canPerformAdminAction('owner', 'users', 'read'), true);
assert.strictEqual(canPerformAdminAction('owner', 'catalog', 'write'), true);
assert.strictEqual(canPerformAdminAction('owner', 'audit', 'read'), true);
assert.strictEqual(canPerformAdminAction('owner', 'finance', 'write'), true);
assert.strictEqual(canPerformAdminAction('member', 'users', 'read'), false);
assert.strictEqual(canPerformAdminAction('member', 'catalog', 'write'), false);
assert.strictEqual(canPerformAdminAction('member', 'audit', 'read'), false);
assert.strictEqual(canPerformAdminAction('member', 'jobs', 'write'), true);
assert.strictEqual(canPerformAdminAction('member', 'booking', 'write'), true);
assert.strictEqual(canPerformAdminAction('member', 'finance', 'read'), true);
assert.strictEqual(canPerformAdminAction('member', 'finance', 'write'), true);
assert.strictEqual(canPerformAdminAction('member', 'study', 'write'), true);
assert.strictEqual(canPerformAdminAction('viewer', 'jobs', 'read'), true);
assert.strictEqual(canPerformAdminAction('viewer', 'jobs', 'write'), false);
assert.strictEqual(canPerformAdminAction('viewer', 'booking', 'read'), true);
assert.strictEqual(canPerformAdminAction('viewer', 'booking', 'write'), false);
assert.strictEqual(canPerformAdminAction('viewer', 'finance', 'read'), true);
assert.strictEqual(canPerformAdminAction('viewer', 'finance', 'write'), false);
assert.strictEqual(canPerformAdminAction('viewer', 'study', 'read'), true);
assert.strictEqual(canPerformAdminAction('viewer', 'study', 'write'), false);

// 10. Postpone manual-assisted draft queue fallback (account isolation & approval order)
const {
  POSTPONE_ACCOUNTS,
  POSTPONE_APPROVAL_ORDER,
  createPostponeFallbackDraft
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));

assert.deepStrictEqual(POSTPONE_ACCOUNTS, [
  '@espectroipe',
  '@loading.psi',
  '@inhain_pedro'
]);
assert.deepStrictEqual(POSTPONE_APPROVAL_ORDER, ['image', 'text', 'account', 'schedule']);

const inboundDraft = createPostponeFallbackDraft({ account: '@tenorio.fot.br', autoPublish: true });
assert.strictEqual(inboundDraft.account, '');
assert.strictEqual(inboundDraft.validAccount, false);
assert.strictEqual(inboundDraft.inboundOnly, true);
assert.strictEqual(inboundDraft.autoPublish, false);
assert.strictEqual(inboundDraft.publishMode, 'MANUAL_ASSISTED_QUEUE');
assert.deepStrictEqual(inboundDraft.approvedOrder, ['image', 'text', 'account', 'schedule']);

const espectroDraft = createPostponeFallbackDraft({ account: '@espectroipe' });
assert.strictEqual(espectroDraft.account, '@espectroipe');
assert.strictEqual(espectroDraft.validAccount, true);
assert.strictEqual(espectroDraft.inboundOnly, false);
assert.strictEqual(espectroDraft.autoPublish, false);

const unknownDraft = createPostponeFallbackDraft({ account: '@unauthorized' });
assert.strictEqual(unknownDraft.account, '');
assert.strictEqual(unknownDraft.validAccount, false);
assert.strictEqual(unknownDraft.autoPublish, false);

const {
  formatPluralPtBr,
  validateFutureScheduleDate
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
assert.strictEqual(formatPluralPtBr(0, 'dia', 'dias'), '0 dias');
assert.strictEqual(formatPluralPtBr(1, 'dia', 'dias'), '1 dia');
assert.strictEqual(formatPluralPtBr(5, 'dia', 'dias'), '5 dias');
const fixedNow = Date.parse('2026-12-29T12:00:00Z');
assert.strictEqual(validateFutureScheduleDate('', fixedNow).valid, true);
assert.strictEqual(validateFutureScheduleDate('2026-12-29T11:00:00Z', fixedNow).valid, false);
assert.strictEqual(validateFutureScheduleDate('2026-12-30T11:00:00Z', fixedNow).valid, true);
assert.strictEqual(validateFutureScheduleDate('not-a-date', fixedNow).valid, false);
assert.ok(!dashboardHtml.includes('<option value="@tenorio.fot.br">'), 'index.html must not offer @tenorio.fot.br as draft destination');
assert.ok(dashboardJs.includes('tailscaleGuardNotice.hidden = true'), 'auth guard banner must hide when authenticated');
assert.ok(dashboardJs.includes('syncSensitiveButtonsState(false)'), 'sensitive buttons must be disabled without session');

// 11. Social draft UI IDs & sequential approval order enforcement
const { validateSocialDraftStepOrder } = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
const socialDraftIds = [
  'tailscale-guard-notice',
  'secao-social-drafts',
  'social-draft-form',
  'social-draft-account',
  'social-draft-text',
  'social-draft-schedule',
  'social-approve-image',
  'social-approve-text',
  'social-approve-account',
  'social-approve-schedule',
  'btn-social-draft-add',
  'social-draft-status',
  'social-draft-error',
  'social-draft-queue'
];
for (const id of socialDraftIds) {
  assert.ok(dashboardHtml.includes(`id="${id}"`), `painel.html must define #${id}`);
}
assert.strictEqual(
  validateSocialDraftStepOrder({ image: true, text: true, account: false, schedule: false }).valid,
  true
);
assert.strictEqual(
  validateSocialDraftStepOrder({ image: true, text: false, account: true, schedule: false }).valid,
  false
);
assert.strictEqual(
  validateSocialDraftStepOrder({ image: false, text: false, account: false, schedule: true }).valid,
  false
);

// 12. Photography-only simplification: removed config inputs & hidden Study/Finance UI
for (const removedId of ['api-base-url', 'dashboard-date', 'dashboard-month', 'overview-study', 'overview-finance']) {
  assert.ok(!dashboardHtml.includes(`id="${removedId}"`), `painel.html must not expose #${removedId}`);
}
for (const hiddenId of ['secao-study', 'secao-finance', 'dashboard-config-form']) {
  const re = new RegExp(`id="${hiddenId}"[^>]*\\bhidden\\b`);
  assert.ok(re.test(dashboardHtml), `painel.html must hide #${hiddenId}`);
}
for (const visibleId of ['secao-catalogo', 'secao-galerias', 'secao-social-drafts']) {
  assert.ok(dashboardHtml.includes(`id="${visibleId}"`), `painel.html must define #${visibleId}`);
}
assert.ok(!dashboardHtml.includes('id="btn-refresh-all"'), 'painel.html must not show Atualizar painel button');

const { formatFriendlyErrorPtBr } = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
for (const status of [401, 403, 404, 409, 429, 500]) {
  const msg = formatFriendlyErrorPtBr({ status, message: `raw HTTP ${status}` });
  assert.ok(!/HTTP\s*\d{3}/i.test(msg), `friendly error for ${status} must not contain raw HTTP code`);
}
assert.ok(dashboardJs.includes('social-draft-form'), 'dashboard.js must wire #social-draft-form');
assert.ok(dashboardJs.includes('MANUAL_ASSISTED_QUEUE'), 'dashboard.js must enforce MANUAL_ASSISTED_QUEUE');
assert.ok(!/autoPublish\s*:\s*true/.test(stripJsComments(dashboardJs)), 'dashboard.js must never enable autoPublish');

// 13. Front 1: Read-only shadow mode gates & zero outbound send verification (synthetic fixtures)
const {
  SHADOW_MODE_GATES,
  isOutboundSendAllowed,
  normalizeCatalogSnapshot,
  normalizeGalleryShadowSnapshot
} = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));

assert.strictEqual(SHADOW_MODE_GATES.enabled, true, 'shadow mode must be enabled');
assert.strictEqual(SHADOW_MODE_GATES.readOnly, true, 'shadow mode must be read-only');
assert.strictEqual(SHADOW_MODE_GATES.humanApprovalRequired, true, 'human approval must stay mandatory');
assert.strictEqual(SHADOW_MODE_GATES.outboundSendEnabled, false, 'outboundSendEnabled must stay OFF');
assert.strictEqual(SHADOW_MODE_GATES.whatsappSendEnabled, false, 'whatsappSendEnabled must stay OFF');
assert.strictEqual(SHADOW_MODE_GATES.chargeSendEnabled, false, 'chargeSendEnabled must stay OFF');
assert.strictEqual(SHADOW_MODE_GATES.socialPublishEnabled, false, 'socialPublishEnabled must stay OFF');
assert.strictEqual(isOutboundSendAllowed(SHADOW_MODE_GATES), false, 'shadow mode must block all outbound sends');

const syntheticCatalog = normalizeCatalogSnapshot({
  items: [
    { id: 'pkg-syn-1', title: 'Ensaio Sintético', category: 'ensaio', pix_cents: 50000, card_cents: 55000, active: true }
  ]
});
assert.strictEqual(syntheticCatalog.readOnly, true);
assert.strictEqual(syntheticCatalog.outboundSendAllowed, false);
assert.strictEqual(syntheticCatalog.count, 1);
assert.strictEqual(syntheticCatalog.items[0].id, 'pkg-syn-1');

const syntheticGallery = normalizeGalleryShadowSnapshot({
  gallery: { gallery_id: 'gal-syn-01', title: 'Galeria Sintética', status: 'review' },
  media: [{ id: 'm1' }, { id: 'm2' }],
  downloads: [{ id: 'd1' }],
  print_releases: [],
  publication_approvals: [{ id: 'pa1' }]
});
assert.strictEqual(syntheticGallery.readOnly, true);
assert.strictEqual(syntheticGallery.outboundSendAllowed, false);
assert.strictEqual(syntheticGallery.galleryId, 'gal-syn-01');
assert.strictEqual(syntheticGallery.mediaCount, 2);
assert.strictEqual(syntheticGallery.downloadsCount, 1);
assert.strictEqual(syntheticGallery.printReleasesCount, 0);
assert.strictEqual(syntheticGallery.publicationApprovalsCount, 1);

for (const shadowId of [
  'btn-refresh-catalog',
  'catalog-shadow-status',
  'catalog-shadow-loading',
  'catalog-shadow-error',
  'catalog-shadow-empty',
  'catalog-shadow-list',
  'gallery-shadow-id-input',
  'btn-load-gallery-shadow',
  'gallery-shadow-loading',
  'gallery-shadow-error',
  'gallery-shadow-empty',
  'gallery-shadow-summary'
]) {
  assert.ok(dashboardHtml.includes(`id="${shadowId}"`), `painel.html must define #${shadowId}`);
}

assert.ok(dashboardJs.includes("getElementById('btn-refresh-catalog')"), 'dashboard.js must wire #btn-refresh-catalog click handler');
assert.ok(dashboardJs.includes("getElementById('btn-load-gallery-shadow')"), 'dashboard.js must wire #btn-load-gallery-shadow click handler');

// Verify all Front 1 read-only loaders (catalog, galleries, jobs, bookings) are strictly GET and never hit outbound send routes
const recordedShadowCalls = [];
const originalFetch = global.fetch;
global.fetch = async (url, init = {}) => {
  recordedShadowCalls.push({ url: String(url), method: String(init.method || 'GET').toUpperCase() });
  return {
    ok: true,
    status: 200,
    headers: { get: () => 'application/json' },
    text: async () => '{}'
  };
};
try {
  const shadowClient = createDashboardApiClient('http://127.0.0.1:8080');
  await shadowClient.getPublicCatalog();
  await shadowClient.listCatalogAudit();
  await shadowClient.getGallery('gal-syn-01');
  await shadowClient.listGalleryMedia('gal-syn-01');
  await shadowClient.listGalleryDownloads('gal-syn-01');
  await shadowClient.listGalleryPrintReleases('gal-syn-01');
  await shadowClient.listGalleryPublicationApprovals('gal-syn-01');
  await shadowClient.listJobs({});
  await shadowClient.listResources();
  await shadowClient.listReservations({});
} finally {
  global.fetch = originalFetch;
}
assert.strictEqual(recordedShadowCalls.length, 10, 'expected 10 read-only shadow GET calls');
for (const call of recordedShadowCalls) {
  assert.strictEqual(call.method, 'GET', `shadow call must be GET, got ${call.method} for ${call.url}`);
  assert.ok(!/whatsapp\/outbox\/process|postpone\/draft|payment/i.test(call.url), `shadow mode must never call outbound endpoint: ${call.url}`);
}

const syntheticDraft = createPostponeFallbackDraft({ account: '@tenorio.fot.br', autoPublish: true });
assert.strictEqual(syntheticDraft.autoPublish, false, 'social draft must never enable autoPublish');
assert.strictEqual(syntheticDraft.publishMode, 'MANUAL_ASSISTED_QUEUE', 'social draft must stay in manual assisted queue');

// 14. Front 2: WhatsApp shadow inbox (read-only, human approval mandatory, zero outbound sends, PII masked)
const { normalizeWhatsappShadowInbox } = require(path.join(repoRoot, 'infra/tailnet/admin/dashboard.js'));
const waFixtures = JSON.parse(
  fs.readFileSync(path.join(repoRoot, 'docs/fixtures/whatsapp-webhook-contracts.json'), 'utf8')
);
const inboundFrom = waFixtures?.inbound_message?.entry?.[0]?.changes?.[0]?.value?.messages?.[0]?.from || '5500000000000';
const waSnapshot = normalizeWhatsappShadowInbox({
  conversations: [
    { conversation_id: 'wa-syn-1', wa_id: inboundFrom, status: 'received', pending_draft_count: 1 }
  ]
});
assert.strictEqual(waSnapshot.source, 'whatsapp-shadow-read-only');
assert.strictEqual(waSnapshot.readOnly, true);
assert.strictEqual(waSnapshot.outboundSendAllowed, false);
assert.strictEqual(waSnapshot.humanApprovalRequired, true);
assert.strictEqual(waSnapshot.count, 1);
assert.ok(!waSnapshot.conversations[0].displayLabel.includes(inboundFrom), 'raw phone identifier must be masked in shadow inbox');

for (const waId of [
  'secao-whatsapp-shadow',
  'btn-refresh-whatsapp-shadow',
  'whatsapp-shadow-status',
  'whatsapp-shadow-loading',
  'whatsapp-shadow-error',
  'whatsapp-shadow-empty',
  'whatsapp-shadow-list'
]) {
  assert.ok(dashboardHtml.includes(`id="${waId}"`), `painel.html must define #${waId}`);
}
assert.ok(dashboardJs.includes("getElementById('btn-refresh-whatsapp-shadow')"), 'dashboard.js must wire #btn-refresh-whatsapp-shadow');

const recordedWaCalls = [];
global.fetch = async (url, init = {}) => {
  recordedWaCalls.push({ url: String(url), method: String(init.method || 'GET').toUpperCase() });
  return {
    ok: true,
    status: 200,
    headers: { get: () => 'application/json' },
    text: async () => '{}'
  };
};
try {
  const waClient = createDashboardApiClient('http://127.0.0.1:8080');
  await waClient.listWhatsappConversations({});
  await waClient.getWhatsappConversation('wa-syn-1');
} finally {
  global.fetch = originalFetch;
}
assert.strictEqual(recordedWaCalls.length, 2, 'expected 2 read-only WhatsApp shadow GET calls');
for (const call of recordedWaCalls) {
  assert.strictEqual(call.method, 'GET', `WhatsApp shadow call must be GET, got ${call.method} for ${call.url}`);
  assert.ok(!/opt-in|decide|enqueue|outbox\/process/i.test(call.url), `WhatsApp shadow mode must never call write/send endpoint: ${call.url}`);
}

// Issue #86: dark-mode button contrast overrides & mobile modal focus/state hardening
const dashboardCss = fs.readFileSync(path.join(repoRoot, 'infra/tailnet/admin/dashboard.css'), 'utf8');
assert.ok(
  dashboardCss.includes(':root:not(.a11y-light) .studio-surface .btn'),
  'dashboard.css must override dark-mode :root:not(.a11y-light) .btn contrast inside .studio-surface'
);
assert.ok(
  dashboardCss.includes(':root:not(.a11y-light) .studio-surface .btn-primary'),
  'dashboard.css must override dark-mode :root:not(.a11y-light) .btn-primary contrast inside .studio-surface'
);
assert.ok(
  dashboardCss.includes(':root:not(.a11y-light) .studio-surface .btn-danger-outline'),
  'dashboard.css must override dark-mode :root:not(.a11y-light) .btn-danger-outline contrast inside .studio-surface'
);
assert.ok(
  dashboardCss.includes('overscroll-behavior: contain'),
  'dashboard.css modal body must contain overscroll on mobile'
);
assert.ok(
  dashboardCss.includes('env(safe-area-inset-bottom'),
  'dashboard.css mobile modal actions must respect safe-area-inset-bottom'
);
assert.ok(
  dashboardJs.includes("vaultModal.addEventListener('close'"),
  'dashboard.js must restore focus and reset state on modal close event'
);
assert.ok(
  dashboardJs.includes("event.key === 'Tab'"),
  'dashboard.js must trap Tab focus inside the open vault modal'
);
assert.ok(
  dashboardJs.includes('const alreadyOpen = Boolean(vaultModal.open'),
  'dashboard.js must guard showModal() when dialog is already open'
);

assert.ok(
  dashboardJs.includes("const loginSection = doc.getElementById('secao-login')") &&
    dashboardJs.includes('if (loginSection) loginSection.hidden = true;'),
  'dashboard.js must hide #secao-login when authenticated to remove the empty strip'
);
assert.ok(
  dashboardHtml.includes('Caixa de entrada ainda não carregada'),
  'WhatsApp shadow empty state must indicate not-loaded before fetch instead of saying none'
);
assert.ok(
  dashboardJs.includes('refreshWhatsappHook = loadWhatsappShadow') &&
    dashboardJs.includes('tasks.push(refreshWhatsappHook())'),
  'refreshAll() must auto-load WhatsApp shadow inbox on login'
);

// Issue #121 Bug 2: Default future datetimes (scheduledAt/startAt > now, endAt > startAt)
const refNowMs = Date.parse('2026-12-30T15:35:00.000Z');
const futureDefaults = buildDefaultFutureDateTimes(refNowMs);
const defaultSchedMs = Date.parse(toUtcIsoTimestamp(futureDefaults.scheduledAt));
const defaultStartMs = Date.parse(toUtcIsoTimestamp(futureDefaults.startAt));
const defaultEndMs = Date.parse(toUtcIsoTimestamp(futureDefaults.endAt));
assert.ok(defaultSchedMs > refNowMs, 'Default job scheduledAt must be strictly in the future');
assert.ok(defaultStartMs > refNowMs, 'Default booking startAt must be strictly in the future');
assert.ok(defaultEndMs > defaultStartMs, 'Default booking endAt must be strictly after startAt');
assert.strictEqual(
  buildCreateJobPayload(
    { job_code: 'syn-121', title: 'Ensaio futuro', scheduled_at: futureDefaults.scheduledAt },
    refNowMs
  ).error,
  undefined,
  'Default job scheduledAt must pass buildCreateJobPayload future check'
);
assert.strictEqual(
  buildCreateReservationPayload(
    {
      resource_id: 'res-1',
      holder_id: 'holder-1',
      title: 'Reserva futura',
      start_at: futureDefaults.startAt,
      end_at: futureDefaults.endAt
    },
    refNowMs
  ).error,
  undefined,
  'Default booking startAt/endAt must pass buildCreateReservationPayload future and order checks'
);

// Issue #121 Bug 3: Create/query buttons disabled by default until auth + requirements are met
for (const btnId of [
  'btn-load-gallery-shadow',
  'btn-create-job',
  'btn-create-reservation',
  'btn-social-draft-add'
]) {
  const btnTagMatch = dashboardHtml.match(new RegExp(`<button[^>]*id="${btnId}"[^>]*>`));
  assert.ok(btnTagMatch, `index.html must contain button #${btnId}`);
  assert.ok(/\bdisabled\b/.test(btnTagMatch[0]), `Button #${btnId} must start disabled in HTML`);
}
assert.ok(
  dashboardJs.includes('function syncActionButtonsState()') &&
    dashboardJs.includes('if (syncActionButtonsHook) syncActionButtonsHook();'),
  'dashboard.js must gate conditional create/query buttons through syncActionButtonsState()'
);

console.log(
  'OK: dashboard static safety checks, state grouping/filtering, write payload mapping, Svitlo review mapping/errors, Hedla integer-cent BRL parsing/transactions, empty/loading/error/success states, Tailscale/session guard & RBAC helpers, Postpone manual fallback draft queue, social draft UI order, clean pt-BR photography UI, friendly error handling, Front 1 read-only shadow mode, Front 2 WhatsApp shadow inbox (zero outbound sends), and #86 button contrast/mobile modal checks verified.'
);


