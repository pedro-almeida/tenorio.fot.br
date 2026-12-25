<!--
[PT-BR]: Guia de uso local do painel operacional painel.html (leitura e ações de escrita sintéticas para Svitanok, Mistse, revisões Svitlo, contas/categorias e lançamentos rápidos Hedla, sem backend novo e sem IA).
[EN-GB]: Local usage guide for the operational dashboard painel.html (read views plus synthetic write actions for Svitanok, Mistse, Svitlo reviews, and Hedla accounts/categories/quick transactions, with no new backend scope and zero AI calls).
[AI-CTX]:
@llm-context: Operational documentation at docs/painel-local.md for painel.html and assets/js/dashboard.js.
@llm-invariant: Documents synthetic-only identifiers, zero payments, zero innerHTML, zero AI calls, and existing localhost API endpoints only.
@llm-workflow: Explains local startup, Svitanok/Mistse/Svitlo/Hedla quick-write actions, HTTP 400/404/409 inline error handling, deferred forms, and Node.js verification scripts.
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
- `GET /api/v1/finance/accounts` — Hedla accounts (used to populate the quick transaction form).
- `GET /api/v1/finance/categories` — Hedla categories (filtered by `expense` / `income` in the quick transaction form).
- `GET /api/v1/finance/reports/monthly` — Hedla monthly summary in integer cents.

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
6. **Create Hedla account** (`POST /api/v1/finance/accounts`):
   - Minimal form (`#finance-account-form`) with `name` (synthetic, e.g. `syn-acc-01`) and `account_type` (`checking`, `savings`, `cash`, `credit`, `other`).
   - Disables `#btn-create-account` while in flight.
   - On success (`201`): clears `name`, refreshes account/category selects to unblock `#finance-tx-form`, selects the new account, and shows inline confirmation (`#finance-action-success`).
   - On error (`400` / `409` / network): displays an inline alert (`#finance-action-error`) **without hiding the loaded summary**.
7. **Create Hedla category** (`POST /api/v1/finance/categories`):
   - Minimal form (`#finance-category-form`) with `name` (synthetic, e.g. `syn-cat-01`) and `kind` (`expense` / `income`).
   - Disables `#btn-create-category` while in flight.
   - On success (`201`): clears `name`, refreshes account/category selects to unblock `#finance-tx-form`, selects the matching type and new category, and shows inline confirmation (`#finance-action-success`).
   - On error (`400` / `409` duplicate `(name, kind)` / network): displays an inline alert (`#finance-action-error`) **without hiding the loaded summary**.
8. **Create Hedla quick transaction** (`POST /api/v1/finance/transactions`):
   - If accounts or categories are empty/unavailable, displays an explicit empty state (`#finance-tx-empty`) instead of a broken form, prompting the user to create a synthetic account and category above.
   - Fields: type (`expense` / `income`, filtering categories by matching `CategoryKind`), `account_id`, `category_id`, BRL text amount (converted to integer cents via pure string parsing with **no floating-point arithmetic**, rejecting invalid/zero/negative/>2-decimal values), `occurred_on` (`YYYY-MM-DD`), and optional synthetic `description`.
   - Disables the submit button (`#btn-create-transaction`) while the request is in flight.
   - On success (`201`): clears amount and description, shows inline confirmation (`#finance-action-success`), and refreshes the Hedla monthly summary while keeping the banner visible.
   - On error (`400` / `404` / `409` / network): displays an inline alert (`#finance-action-error`) **without hiding the loaded summary**.

### Deferred to a Later Slice
- Hedla monthly budget write forms.
- Svitlo note and study-card creation forms.
- Mistse resource creation forms.

## Running Locally (Authenticated)

1. Start the local backend (`http://127.0.0.1:8080`). Keep `AI_ASSIST_ENABLED` disabled (default).
2. On first run, bootstrap the first `owner` account using `AUTH_BOOTSTRAP_TOKEN` (via `POST /api/v1/auth/bootstrap`) or `AUTH_BOOTSTRAP_USERNAME` + `AUTH_BOOTSTRAP_PASSWORD_HASH` (see `backend/README.md` for placeholder examples). Bootstrap is disabled once an owner exists.
3. Serve the repository root over HTTP (e.g. `python3 -m http.server 8000`) and open `http://127.0.0.1:8000/painel.html` (or `galeria.html`).
4. Sign in with your local account via the **Autenticação local** form. Operational panels remain hidden until authenticated. The browser sends `credentials: 'include'` and `X-Requested-With: tenorio-ui` on all writes.
5. Click **Carregar painel** to load health, jobs, resources, reservations, study queue, and finance summary.
6. Use synthetic identifiers only (e.g. `syn-job-004`, `syn-holder-01`, `syn-gallery-demo`). Never enter personal, client, or work data.

> **Per-gallery client access tokens:** Staff (`owner`/`member`) can issue a scoped, expiring token via `POST /api/v1/galleries/<GALLERY_ID>/tokens` (optional `expires_in_hours` 1–720, default 168) and revoke it via `POST /api/v1/galleries/<GALLERY_ID>/tokens/<TOKEN_ID>/revoke`. Clients open `galeria.html?gallery=<GALLERY_ID>&token=<ONE_TIME_TOKEN>` or paste the token into **Acesso do cliente por token**; `galeria.html` keeps the token in memory only (stripped from the URL bar) and sends it exclusively in the `X-Gallery-Token` header. See `backend/README.md` for full `curl` examples (placeholders only).

## Verification Commands

```bash
node scripts/check-consent.mjs
node scripts/test-client-gallery.mjs
node scripts/test-dashboard.mjs
```

All three run with zero external npm dependencies.

## Tailscale, RBAC & Postpone Fallback Caveats

- **Defense-in-depth only:** Browser helpers [`isLocalOrTailscaleHost`](../assets/js/dashboard.js) and [`evaluateAdminAccessGuard`](../assets/js/dashboard.js) recognize loopback (`localhost`, `127.0.0.1`, `::1`), `*.ts.net` MagicDNS, and `100.64.0.0/10` CGNAT IPv4 addresses. They are defense-in-depth only; real Tailscale enforcement **must** sit at the reverse proxy/firewall, and real auth/RBAC remains enforced server-side by `backend/src/auth/middleware.rs`.
- **RBAC helper parity:** `canPerformAdminAction` and `formatRoleLabelPtBr` mirror backend rules (`owner`-only for `users`, `catalog`, and `audit`; `owner`/`member` write and `viewer` read-only for `jobs` and `booking`).
- **Postpone manual-assisted draft queue:** `POSTPONE_ENABLED=false` and `POSTPONE_AUTO_PUBLISH=false` default OFF in `.env.example` (tokens are env-var only, never in frontend/repo). `createPostponeFallbackDraft` enforces isolated accounts (`@tenorio.fot.br` inbound-only, `@espectroipe`, `@loading.psi`, `@inhain_pedro`), fixed approval order (`image -> text -> account -> schedule`), `publishMode: "MANUAL_ASSISTED_QUEUE"`, and `autoPublish: false`.

