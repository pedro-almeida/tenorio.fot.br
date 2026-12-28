#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos de aceitação para piloto-inbound.html, assets/js/inbound-pilot.js e docs/piloto-inbound-14dias.md (captura, anti-PII, detecção de duplicidade, pipeline novo->qualificado->piloto->proposta, checklist e plano de 14 dias).
[EN-GB]: Synthetic acceptance tests for piloto-inbound.html, assets/js/inbound-pilot.js, and docs/piloto-inbound-14dias.md (capture, anti-PII, duplicate detection, novo->qualificado->piloto->proposta pipeline, checklist, and 14-day plan).
[AI-CTX]:
@llm-context: Standalone Node.js acceptance verifier at scripts/test-inbound-pilot.mjs (zero external npm dependencies).
@llm-invariant: Verifies Mozok headers, noindex, zero innerHTML, zero window.location.href, zero trackers/email/WhatsApp sends, unchecked consent default, duplicate blocking, and pipeline enforcement.
@llm-workflow: Spins up an ephemeral localhost HTTP stub to test createInboundApiClient against the /api/v1/inbound/* contract.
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

const htmlPath = path.join(repoRoot, 'piloto-inbound.html');
const jsPath = path.join(repoRoot, 'assets/js/inbound-pilot.js');
const docPath = path.join(repoRoot, 'docs/piloto-inbound-14dias.md');
const migrationPath = path.join(repoRoot, 'backend/migrations/0017_tenorio_inbound_leads.sql');
const rollbackPath = path.join(repoRoot, 'backend/sql/rollback/0017_tenorio_inbound_leads.down.sql');

const html = fs.readFileSync(htmlPath, 'utf8');
const js = fs.readFileSync(jsPath, 'utf8');
const doc = fs.readFileSync(docPath, 'utf8');

const inbound = require(jsPath);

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

// 1. Trilingual Mozok headers across all new text files
const domainTagRegex = /@llm-(?:consent|ethics|security|design|governance|mcp|workflow|ui):/;
for (const absPath of [htmlPath, jsPath, docPath, migrationPath, rollbackPath]) {
  const content = fs.readFileSync(absPath, 'utf8');
  for (const marker of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(marker), `Missing Mozok header marker "${marker}" in ${absPath}`);
  }
  assert.ok(domainTagRegex.test(content), `Missing domain @llm-* tag in ${absPath}`);
}

// 2. Static HTML/JS safety and WCAG 2.1 AA checks
assert.ok(html.includes('<meta name="robots" content="noindex, nofollow">'), 'piloto-inbound.html must be noindex, nofollow');
assert.ok(html.includes('<html lang="pt-BR">'), 'piloto-inbound.html must declare lang="pt-BR"');
assert.ok(html.includes('class="skip-link"'), 'piloto-inbound.html must include skip-link');
assert.ok(!/innerHTML/.test(stripHtmlComments(html)), 'piloto-inbound.html must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripHtmlComments(html)), 'piloto-inbound.html must not use window.location.href');
assert.ok(!/innerHTML/.test(stripJsComments(js)), 'inbound-pilot.js must not use innerHTML');
assert.ok(!/window\.location\.href/.test(stripJsComments(js)), 'inbound-pilot.js must not use window.location.href');
assert.ok(!/https?:\/\/(?!127\.0\.0\.1|localhost)/.test(stripHtmlComments(html)), 'piloto-inbound.html must not load external CDNs or trackers');
assert.ok(!/gtag|google-analytics|facebook\.net|plausible|mixpanel/i.test(html + js), 'Zero analytics trackers allowed');
assert.ok(!/id="lead-consent-flag"[^>]*checked/i.test(html), 'Consent checkbox must be unchecked by default');

// 3. Anti-PII and contact data rejection
assert.ok(inbound.rejectLiteralContactData('notes', 'teste@dominio.com'));
assert.ok(inbound.rejectLiteralContactData('notes', '123.456.789-01'));
assert.ok(inbound.rejectLiteralContactData('notes', '+55 88 99999-0000'));
assert.ok(inbound.rejectLiteralContactData('notes', 'wa.me/5588999990000'));
assert.ok(inbound.rejectLiteralContactData('notes', 'mailto:a@b.com'));
assert.strictEqual(inbound.rejectLiteralContactData('notes', 'Lead sintetico de piloto local'), null);

// 4. Local synthetic store: duplicate detection, consent gate, linear pipeline, checklist
const store = inbound.createInboundLeadStore();
const initialQueue = store.listQueue();
assert.strictEqual(initialQueue.counts.total, 3);

const created = store.createLead({
  synthetic_ref: 'syn-lead-test-01',
  source: 'site_direto',
  interest: 'piloto_zorya',
  budget_band: 'entre_500_800',
  date_window: '2027-05-01..2027-05-14',
  consent_flag: false,
  notes: 'Registro sintetico de teste'
});
assert.strictEqual(created.status, 'novo');
assert.strictEqual(created.consent_flag, false);

// Exact duplicate check & block
const dup = store.checkDuplicate({
  synthetic_ref: 'SYN-LEAD-TEST-01',
  interest: 'piloto_zorya',
  date_window: ' 2027-05-01..2027-05-14 '
});
assert.strictEqual(dup.is_exact_duplicate, true);
assert.strictEqual(dup.exact_match_id, created.lead_id);
assert.throws(
  () =>
    store.createLead({
      synthetic_ref: 'SYN-LEAD-TEST-01',
      source: 'demo_local',
      interest: 'piloto_zorya',
      budget_band: 'entre_500_800',
      date_window: '2027-05-01..2027-05-14',
      consent_flag: true
    }),
  /duplicado/i
);

// Near duplicate warning for different date_window
const nearDup = store.createLead({
  synthetic_ref: 'syn-lead-test-01',
  source: 'demo_local',
  interest: 'piloto_zorya',
  budget_band: 'entre_500_800',
  date_window: '2027-06-01..2027-06-14',
  consent_flag: true
});
assert.deepStrictEqual(nearDup.possible_duplicate_ids, [created.lead_id]);

// Consent gate blocks novo -> qualificado until consent_flag=true
assert.throws(() => store.transitionStatus(created.lead_id, 'qualificado'), /Consentimento/i);
store.updateConsent(created.lead_id, true);
assert.throws(() => store.transitionStatus(created.lead_id, 'piloto'), /Transição inválida/i);
assert.strictEqual(store.transitionStatus(created.lead_id, 'qualificado').status, 'qualificado');
assert.strictEqual(store.transitionStatus(created.lead_id, 'piloto').status, 'piloto');
assert.strictEqual(store.transitionStatus(created.lead_id, 'proposta').status, 'proposta');
assert.throws(() => store.transitionStatus(created.lead_id, 'novo'), /Transição inválida/i);

// Pilot checklist completion
const updatedChecklist = store.updatePilotChecklist(created.lead_id, {
  synthetic_scope_confirmed: true,
  catalog_prices_reviewed: true,
  local_demo_completed: true,
  gallery_flow_validated: true,
  success_criteria_agreed: true,
  manual_handoff_ready: true
});
assert.strictEqual(updatedChecklist.pilot_checklist_completed, 6);
assert.strictEqual(updatedChecklist.pilot_ready, true);

// 5. 14-day plan coverage in JS & docs
assert.strictEqual(inbound.FOURTEEN_DAY_PLAN.length, 6);
assert.ok(doc.includes('Days 1–2') && doc.includes('Days 13–14'), 'docs/piloto-inbound-14dias.md must cover Days 1 through 14');
assert.ok(doc.includes('novo -> qualificado -> piloto -> proposta'), 'docs must document exact pipeline');

// 6. Localhost API client contract test against ephemeral HTTP stub
const server = http.createServer((req, res) => {
  assert.strictEqual(req.headers['x-requested-with'], 'tenorio-inbound-pilot');
  if (req.method === 'GET' && req.url === '/api/v1/inbound/leads?status=novo') {
    res.writeHead(200, { 'Content-Type': 'application/json' });
    res.end(JSON.stringify({ counts: { novo: 1, qualificado: 0, piloto: 0, proposta: 0, total: 1 }, leads: [] }));
    return;
  }
  res.writeHead(404, { 'Content-Type': 'application/json' });
  res.end(JSON.stringify({ error: 'not found' }));
});

await new Promise((resolve) => server.listen(0, '127.0.0.1', resolve));
try {
  const { port } = server.address();
  const client = inbound.createInboundApiClient(`http://127.0.0.1:${port}`);
  const queue = await client.listQueue({ status: 'novo' });
  assert.strictEqual(queue.counts.novo, 1);
} finally {
  await new Promise((resolve) => server.close(resolve));
}

console.log('PASS: Tenório inbound conversion and 14-day local pilot acceptance checks passed.');
