<!--
[PT-BR]: Runbook operacional testado para rollback seguro das migrações PostgreSQL 0012 a 0016 da suíte Tenório Fotografia.
[EN-GB]: Tested operational runbook for safe rollback of PostgreSQL migrations 0012 through 0016 across the Tenório Fotografia suite.
[AI-CTX]:
@llm-context: Operator rollback runbook at docs/runbooks/rollback-migrations-0012-0016.md for Pedro Tenório.
@llm-invariant: Rollbacks must run in strict reverse order (0016 -> 0015 -> 0014 -> 0013 -> 0012) after taking a logical backup; never alter 0001-0011.
@llm-workflow: Verified structurally by scripts/test-rollback-0012-0016.mjs; live PostgreSQL execution remains gated on Pedro's staging/production host.
-->

# Rollback Runbook — Migrations `0012`–`0016`

Use this runbook to roll back the suite schema changes introduced by migrations `0012` through `0016` (Svitlo 2FA/notebooks, Hedla ledger/reconciliation, Svitanok deliveries/warranties/batches, Svitlo Acervo/Diálogo/Bancada, and Zorya local gallery queue) without touching base schema `0001`–`0011`.

## 1. Pre-Flight Checklist

1. **Stop the Rust backend process** so no active writes occur during rollback.
2. **Export `DATABASE_URL`** pointing to the target PostgreSQL instance (never commit or log credentials).
3. **Take a full logical backup before running any `.down.sql`:**
   ```bash
   pg_dump --format=custom --no-owner --file="backup_pre_rollback_$(date -u +%Y%m%dT%H%M%SZ).dump" "$DATABASE_URL"
   ```
4. **Confirm currently applied migrations:**
   ```bash
   psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "SELECT version, description, installed_on FROM _sqlx_migrations ORDER BY version;"
   ```

## 2. Reverse-Order Rollback Execution (`0016` → `0012`)

Run each script in strict reverse order inside a transaction (`--single-transaction` with `ON_ERROR_STOP=1`). If you only need to roll back a subset (for example, `0016` only), stop after that step and only delete the corresponding version(s) from `_sqlx_migrations`.

```bash
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0016_zorya_local_gallery_queue.down.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0015_svitlo_acervo_dialogo_bancada.down.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0014_svitanok_deliveries_warranties_batches.down.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0013_hedla_finance_ledger_reconciliation.down.sql
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 --single-transaction -f backend/sql/rollback/0012_svitlo_auth_security_and_synthesis.down.sql
```

## 3. Clean `_sqlx_migrations` Metadata

Remove the rolled-back version rows so `sqlx::migrate!()` stays consistent when re-applying later:

```bash
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "DELETE FROM _sqlx_migrations WHERE version IN (12, 13, 14, 15, 16);"
```

## 4. Post-Rollback Verification

Confirm that `0012`–`0016` objects are removed and `0001`–`0011` remain intact:

```bash
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "SELECT version, description FROM _sqlx_migrations ORDER BY version;"
psql "$DATABASE_URL" -v ON_ERROR_STOP=1 -c "SELECT tablename FROM pg_tables WHERE schemaname = 'public' ORDER BY tablename;"
```

Expected:
- `_sqlx_migrations` highest version is `11`.
- Base tables (`users`, `sessions`, `gallery_access_tokens`, `study_notes`, `finance_entries`, `jobs`, etc.) remain present.
- Tables from `0012`–`0016` (`zorya_*`, `study_sources`, `study_source_chunks`, `study_dialog_turns`, `study_quizzes`, `study_audio_jobs`, `study_notebooks`, `study_syntheses`, `auth_second_factor_challenges`, etc.) are absent.

## 5. Re-Apply Forward Migrations

When ready to restore the suite schema, restart the backend (which runs `sqlx::migrate!()` automatically) or run `sqlx migrate run` against `$DATABASE_URL`.

## 6. Automated Structural Verification

Run the local verification script before any release:

```bash
node scripts/test-rollback-0012-0016.mjs
```
