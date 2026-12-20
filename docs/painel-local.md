<!--
[PT-BR]: Guia de uso local do painel operacional painel.html (leitura e ações de escrita sintéticas para Svitanok, Mistse e revisões Svitlo, sem backend novo e sem IA).
[EN-GB]: Local usage guide for the operational dashboard painel.html (read views plus synthetic write actions for Svitanok, Mistse, and Svitlo reviews, with no new backend scope and zero AI calls).
[AI-CTX]:
@llm-context: Operational documentation at docs/painel-local.md for painel.html and assets/js/dashboard.js.
@llm-invariant: Documents synthetic-only identifiers, zero payments, zero innerHTML, zero AI calls, and existing localhost API endpoints only.
@llm-workflow: Explains local startup, Svitanok/Mistse/Svitlo review actions, HTTP 400/404/409 inline error handling, deferred Hedla/extra note-card forms, and Node.js verification scripts.
-->

# Local Dashboard Usage (`painel.html`)

`painel.html` is a standalone, static, zero-framework operational dashboard for local testing against the existing Rust + PostgreSQL API (`http://127.0.0.1:8080` by default). It uses **synthetic identifiers only** and makes **zero AI calls**, **zero payment calls**, and **zero backend modifications**.

## Scope

### Supported Reads
- `GET /health` — Backend status check.
- `GET /api/v1/jobs` — Svitanok photography jobs grouped by state.
- `GET /api/v1/booking/resources` — Mistse bookable resources.
- `GET /api/v1/booking/reservations` — Mistse reservations for the selected date.
- `GET /api/v1/study/queue` — Svitlo due review queue.
- `GET /api/v1/finance/reports/monthly` — Hedla monthly summary in integer cents (read-only in this slice).

### Supported Writes
1. **Create Svitanok job** (`POST /api/v1/jobs`):
   - Fields: `job_code` (synthetic, e.g. `syn-job-004`), `title`, `scheduled_at` (converted to UTC ISO-8601), optional `reservation_id` (populated from loaded active Mistse reservations), optional `gallery_id`, optional `notes`.
   - On success (`201`): shows inline confirmation (`#jobs-action-success`) and refreshes the jobs list while keeping the banner visible.
   - On error (`400` / `404` unknown reference / `409` duplicate `job_code`): displays an inline alert (`#jobs-create-error`) **without hiding loaded jobs**.
2. **Transition Svitanok job state** (`POST /api/v1/jobs/{job_id}/transition`):
   - Already present on each job card; `409` invalid transitions are shown inline in `#jobs-transition-error` without hiding loaded jobs.
3. **Create Mistse reservation** (`POST /api/v1/booking/reservations`):
   - Fields: `resource_id` (populated from loaded Mistse resources), `holder_id` (synthetic, e.g. `syn-holder-01`), `title`, `start_at`, `end_at` (client checks `start_at < end_at` and converts to UTC ISO-8601), optional `notes`.
   - On success (`201`): shows inline confirmation (`#booking-action-success`) and refreshes the reservations list.
   - On HTTP `409` time-conflict (overlapping active reservation on the same resource): displays a clear inline alert (`#booking-action-error`) **without hiding loaded reservations**.
4. **Cancel Mistse reservation** (`POST /api/v1/booking/reservations/{reservation_id}/cancel`):
   - Active reservation cards include a **Cancelar reserva** button.
   - On success (`200`): shows inline confirmation and refreshes the reservations list.
   - On HTTP `409` double-cancel or `404`: displays an inline alert (`#booking-action-error`) **without hiding loaded reservations**.
5. **Record Svitlo study-card review** (`POST /api/v1/study/cards/{card_id}/reviews`):
   - Each queued card displays an optional **Ver resposta** disclosure (`<details>`) plus two rating controls matching the existing API contract: **Acertou** (`outcome: "correct"`) and **Errou** (`outcome: "incorrect"`). Sends optional `reviewed_on` (`YYYY-MM-DD`) from the selected dashboard date.
   - Both buttons on that card are disabled while its review request is in flight to prevent double submission.
   - On success (`201`): shows an inline confirmation (`#study-action-success`) with the returned next interval (days) and next due date, then refreshes the study queue while keeping the banner visible.
   - On error (`400` / `404` / `409` / network): displays an inline alert (`#study-action-error`) **without hiding loaded cards**.

### Deferred to a Later Slice
- Hedla quick transaction / budget write forms.
- Svitlo note and study-card creation forms.

## Running Locally

1. Start the existing local backend (e.g. listening on `http://127.0.0.1:8080`). Keep `AI_ASSIST_ENABLED` disabled (default).
2. Serve the repository root over HTTP (e.g. `python3 -m http.server 8000`) and open `http://127.0.0.1:8000/painel.html`.
3. Click **Carregar painel** to load health, jobs, resources, reservations, study queue, and finance summary.
4. Use synthetic identifiers only (e.g. `syn-job-004`, `syn-holder-01`, `syn-gallery-demo`). Never enter personal, client, or work data.

## Verification Commands

```bash
node scripts/check-consent.mjs
node scripts/test-client-gallery.mjs
node scripts/test-dashboard.mjs
```

All three run with zero external npm dependencies.
