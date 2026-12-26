#!/usr/bin/env node
/*
[PT-BR]: Teste estrutural automatizado do runbook e dos scripts de rollback das migrações 0012 a 0016.
[EN-GB]: Automated structural test for the 0012-0016 migration rollback runbook and down SQL scripts.
[AI-CTX]:
@llm-context: Verification script at scripts/test-rollback-0012-0016.mjs validating reverse-order coverage of migrations 0012-0016.
@llm-invariant: Fails if any table or column introduced by 0012-0016 lacks a matching DROP TABLE/COLUMN IF EXISTS in backend/sql/rollback/ or if the runbook order is wrong.
@llm-workflow: Runs offline without PostgreSQL; complements live PostgreSQL validation on Pedro's host.
*/
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');

const pairs = [
  ['0012_svitlo_auth_security_and_synthesis.sql', '0012_svitlo_auth_security_and_synthesis.down.sql'],
  ['0013_hedla_finance_ledger_reconciliation.sql', '0013_hedla_finance_ledger_reconciliation.down.sql'],
  ['0014_svitanok_deliveries_warranties_batches.sql', '0014_svitanok_deliveries_warranties_batches.down.sql'],
  ['0015_svitlo_acervo_dialogo_bancada.sql', '0015_svitlo_acervo_dialogo_bancada.down.sql'],
  ['0016_zorya_local_gallery_queue.sql', '0016_zorya_local_gallery_queue.down.sql']
];

const runbookPath = path.join(repoRoot, 'docs/runbooks/rollback-migrations-0012-0016.md');
assert.ok(fs.existsSync(runbookPath), 'Missing docs/runbooks/rollback-migrations-0012-0016.md');
const runbook = fs.readFileSync(runbookPath, 'utf8');

let prevPos = -1;
for (const [, downFile] of [...pairs].reverse()) {
  const ref = `backend/sql/rollback/${downFile}`;
  const pos = runbook.indexOf(ref);
  assert.ok(pos > prevPos, `Runbook must list ${ref} in strict reverse order (0016 -> 0012)`);
  prevPos = pos;
}
assert.ok(runbook.includes('pg_dump'), 'Runbook must include pre-flight pg_dump backup');
assert.ok(runbook.includes('DELETE FROM _sqlx_migrations WHERE version IN (12, 13, 14, 15, 16)'), 'Runbook must include _sqlx_migrations cleanup');

let verifiedTables = 0;
let verifiedColumns = 0;

for (const [upFile, downFile] of pairs) {
  const upPath = path.join(repoRoot, 'backend/migrations', upFile);
  const downPath = path.join(repoRoot, 'backend/sql/rollback', downFile);
  assert.ok(fs.existsSync(upPath), `Missing forward migration: ${upFile}`);
  assert.ok(fs.existsSync(downPath), `Missing rollback script: backend/sql/rollback/${downFile}`);

  const upSql = fs.readFileSync(upPath, 'utf8');
  const downSql = fs.readFileSync(downPath, 'utf8');

  const tables = [...upSql.matchAll(/CREATE\s+TABLE\s+IF\s+NOT\s+EXISTS\s+([a-zA-Z0-9_]+)/gi)].map((m) => m[1]);
  for (const table of tables) {
    const dropRe = new RegExp(`DROP\\s+TABLE\\s+IF\\s+EXISTS\\s+${table}\\b`, 'i');
    assert.ok(dropRe.test(downSql), `${downFile} must drop table ${table}`);
    verifiedTables += 1;
  }

  const addedCols = [...upSql.matchAll(/ADD\s+COLUMN\s+IF\s+NOT\s+EXISTS\s+([a-zA-Z0-9_]+)/gi)].map((m) => m[1]);
  for (const col of addedCols) {
    const dropColRe = new RegExp(`DROP\\s+COLUMN\\s+IF\\s+EXISTS\\s+${col}\\b`, 'i');
    assert.ok(dropColRe.test(downSql), `${downFile} must drop column ${col}`);
    verifiedColumns += 1;
  }
}

console.log(
  `OK: Rollback runbook and 5 down scripts (0012-0016) verified (${verifiedTables} tables, ${verifiedColumns} columns reversed in order).`
);
