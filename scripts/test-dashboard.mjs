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

const dashboardHtml = fs.readFileSync(path.join(repoRoot, 'painel.html'), 'utf8');
const dashboardJs = fs.readFileSync(path.join(repoRoot, 'assets/js/dashboard.js'), 'utf8');
const {
  JOB_STATES,
  formatCentsBrl,
  toUtcIsoTimestamp,
  buildCreateJobPayload,
  buildCreateReservationPayload,
  filterJobsByState,
  groupJobsByState,
  mapReservationsWithResources,
  isFinanceReportEmpty,
  formatTransitionError,
  formatJobActionError,
  formatBookingActionError,
  createDashboardApiClient,
  createDashboardStore
} = require(path.join(repoRoot, 'assets/js/dashboard.js'));

// 1. Static safety checks on painel.html and assets/js/dashboard.js
const stripHtmlComments = (text) => text.replace(/<!--[\s\S]*?-->/g, '');
const stripJsComments = (text) =>
  text.replace(/\/\*[\s\S]*?\*\//g, '').replace(/^\s*\/\/.*$/gm, '');

assert.ok(!/innerHTML/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not use window.location.href');
assert.ok(!/innerHTML/.test(stripJsComments(dashboardJs)), 'dashboard.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(dashboardJs)), 'dashboard.js must not use window.location.href');
assert.ok(!/assets\/img\/portfolio\//.test(dashboardHtml), 'painel.html must not reference real client portfolio photos');
assert.ok(!/\/ai\//.test(stripJsComments(dashboardJs)), 'dashboard.js must not call any /ai/ endpoints');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost)/.test(stripHtmlComments(dashboardHtml)), 'painel.html must not load external CDNs or frameworks');

const requiredIds = [
  'dashboard-config-form',
  'api-base-url',
  'dashboard-date',
  'dashboard-month',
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
  'study-loading',
  'study-error',
  'study-empty',
  'study-list',
  'finance-loading',
  'finance-error',
  'finance-empty',
  'finance-content'
];
for (const id of requiredIds) {
  assert.ok(dashboardHtml.includes(`id="${id}"`), `painel.html must define #${id}`);
}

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

const validJobPayload = buildCreateJobPayload({
  job_code: ' syn-job-010 ',
  title: ' Sessão sintética 10 ',
  scheduled_at: '2026-12-21T15:00',
  reservation_id: ' 00000000-0000-4000-8000-000000000201 ',
  gallery_id: ' ',
  notes: 'nota sintética'
});
assert.deepStrictEqual(validJobPayload.payload, {
  job_code: 'syn-job-010',
  title: 'Sessão sintética 10',
  scheduled_at: '2026-12-21T15:00:00.000Z',
  reservation_id: '00000000-0000-4000-8000-000000000201',
  notes: 'nota sintética'
});
assert.ok(buildCreateJobPayload({ job_code: '', title: 'x', scheduled_at: '2026-12-21T10:00' }).error);

const validReservationPayload = buildCreateReservationPayload({
  resource_id: 'res-1',
  holder_id: 'syn-holder-99',
  title: 'Reserva sintética teste',
  start_at: '2026-12-21T14:00',
  end_at: '2026-12-21T16:00'
});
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
  }).error
);

assert.ok(formatJobActionError(Object.assign(new Error('linked booking reservation not found'), { status: 404 })).includes('HTTP 404'));
assert.ok(formatJobActionError(Object.assign(new Error('job_code already exists'), { status: 409 })).includes('HTTP 409'));
assert.ok(formatJobActionError(Object.assign(new Error('title must not be empty'), { status: 400 })).includes('HTTP 400'));
assert.ok(formatBookingActionError(Object.assign(new Error('slot overlaps'), { status: 409 }), 'create').includes('HTTP 409'));
assert.ok(formatBookingActionError(Object.assign(new Error('already cancelled'), { status: 409 }), 'cancel').includes('HTTP 409'));
assert.ok(formatBookingActionError(Object.assign(new Error('resource not found'), { status: 404 }), 'create').includes('HTTP 404'));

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
      return sendJson(200, {
        as_of: url.searchParams.get('date') || '2026-12-21',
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
      });
    }
    if (req.method === 'GET' && url.pathname === '/api/v1/finance/reports/monthly') {
      return sendJson(200, {
        month: url.searchParams.get('month') || '2026-12',
        total_income_cents: 50000,
        total_expense_cents: 15000,
        net_cents: 35000,
        total_budget_limit_cents: 30000,
        total_budget_spent_cents: 15000,
        total_budget_remaining_cents: 15000,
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

  const report = await client.getMonthlyFinanceReport('2026-12');
  assert.strictEqual(report.net_cents, 35000);
} finally {
  await new Promise((resolve) => server.close(resolve));
}

console.log(
  'OK: dashboard static safety checks, state grouping/filtering, write payload mapping, BRL integer-cent formatting, empty/loading/error/success states, and 404/409 error handling verified.'
);
