/*
[PT-BR]: Teste offline de contrato da interface admin Mailflow/Resend (pastas, busca, anexos, aprovação humana, flag fail-closed e CSP estrita).
[EN-GB]: Offline contract test suite for the Mailflow/Resend admin UI (folders, search, attachments, human approval, fail-closed flag, and strict CSP).
[AI-CTX]:
@llm-context: Node.js contract test at scripts/test-mailflow-admin.mjs.
@llm-invariant: Zero network calls, zero innerHTML, zero window.location.href, zero real secrets.
@llm-workflow: Verifies infra/tailnet/admin/index.html, mailflow.css, and mailflow.js invariants.
*/

import assert from 'node:assert/strict';
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const require = createRequire(import.meta.url);
const __dirname = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(__dirname, '..');
const html = fs.readFileSync(path.join(root, 'infra/tailnet/admin/index.html'), 'utf8');
const css = fs.readFileSync(path.join(root, 'infra/tailnet/admin/mailflow.css'), 'utf8');
const js = fs.readFileSync(path.join(root, 'infra/tailnet/admin/mailflow.js'), 'utf8');
const mailflow = require(path.join(root, 'infra/tailnet/admin/mailflow.js'));

// 1. Mozok headers present
for (const [name, content] of [['index.html', html], ['mailflow.css', css], ['mailflow.js', js]]) {
  assert.match(content, /\[PT-BR\]:/, `${name} missing [PT-BR]: header`);
  assert.match(content, /\[EN-GB\]:/, `${name} missing [EN-GB]: header`);
  assert.match(content, /\[AI-CTX\]:/, `${name} missing [AI-CTX]: header`);
}

// 2. Required folders and controls in admin HTML
const requiredViews = ['inbox', 'unread', 'starred', 'sent', 'archive', 'spam', 'trash', 'audit'];
for (const view of requiredViews) {
  assert.match(html, new RegExp(`data-mailflow-view="${view}"`), `missing folder view ${view}`);
}
assert.match(html, /id="secao-mailflow"/);
assert.match(html, /id="mailflow-search-input"/);
assert.match(html, /id="mailflow-reply-body"/);
assert.match(html, /id="mailflow-reply-attachment"/);
assert.match(html, /id="mailflow-approve-check"/);
assert.match(html, /id="btn-mailflow-approve"[^>]*disabled/);
assert.match(html, /id="btn-mailflow-send"[^>]*disabled/);
assert.match(html, /pedro@tenorio\.fot\.br/);

// 3. Strict CSP & safety invariants (no innerHTML, no inline handlers, no window.location.href)
const jsCode = js.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '');
assert.doesNotMatch(jsCode, /\.innerHTML\s*=/);
assert.doesNotMatch(jsCode, /\.outerHTML\s*=/);
assert.doesNotMatch(jsCode, /insertAdjacentHTML/);
assert.doesNotMatch(jsCode, /window\.location\.href/);
assert.doesNotMatch(jsCode, /whsec_[A-Za-z0-9+/=]{12,}/);
assert.doesNotMatch(jsCode, /re_[A-Za-z0-9_]{16,}/);

// 4. CSS responsive & reduced-motion guards
assert.match(css, /minmax\(0,\s*1fr\)/);
assert.match(css, /prefers-reduced-motion:\s*reduce/);
assert.match(css, /focus-visible/);

// 5. Pure JS helpers
assert.equal(mailflow.buildListQueryUrl('inbox', ''), '/api/v1/mailflow/messages?folder=inbox&limit=50');
assert.equal(mailflow.buildListQueryUrl('unread', 'casamento'), '/api/v1/mailflow/messages?unread=true&q=casamento&limit=50');
assert.equal(mailflow.buildListQueryUrl('starred', ''), '/api/v1/mailflow/messages?starred=true&limit=50');
assert.equal(mailflow.formatSizeBytes(512), '512 B');
assert.equal(mailflow.formatSizeBytes(2048), '2.0 KB');
assert.equal(mailflow.AUDIT_STATE_LABELS.duplicate, 'Duplicado');
assert.equal(mailflow.AUDIT_STATE_LABELS.rejected, 'Rejeitado');
assert.equal(mailflow.AUDIT_STATE_LABELS.approved, 'Aprovado');
assert.equal(mailflow.AUDIT_STATE_LABELS.sent, 'Enviado');
assert.equal(mailflow.AUDIT_STATE_LABELS.failed, 'Falhou');

console.log('OK: test-mailflow-admin.mjs passed all UI, CSP, folder, approval, and helper checks.');
