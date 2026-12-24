<!--
[PT-BR]: Documentação do backend Rust + PostgreSQL (Zorya Photo, Hedla Finance, Svitlo Study, Mistse Booking e Svitanok Jobs), variáveis de ambiente, uso local e testes sintéticos.
[EN-GB]: Documentation for the Rust + PostgreSQL backend (Zorya Photo, Hedla Finance, Svitlo Study, Mistse Booking, and Svitanok Jobs), environment variables, local usage, and synthetic tests.
[AI-CTX]:
@llm-context: Backend guide at backend/README.md for tenorio-zorya-backend.
@llm-invariant: Zero hardcoded secrets, zero payments, zero photo files, zero personal/client/work data; AI helpers strictly disabled by default.
@llm-workflow: Documents local startup, Mistse Booking and Svitanok Jobs API routes, and verification commands.
-->

# `tenorio-zorya-backend` (Rust + PostgreSQL)

Minimal Rust (`axum` + `sqlx`) backend housing six independent API slices:

1. **Zorya Photo** (`/api/v1/galleries/*`) — client gallery selection flow (`selections.json`).
2. **Hedla Finance** (`/api/v1/finance/*`) — accounts, categories, integer-cent transactions, budgets, and monthly report.
3. **Svitlo Study** (`/api/v1/study/*`) — notes, flashcards, explainable FSRS-like spaced-review queue, and search.
4. **Mistse Booking** (`/api/v1/booking/*`) — bookable resources (`room`, `studio`, `equipment`), weekday availability windows, conflict-checked reservations, cancellation, and day/period/resource listing (no payments, synthetic `holder_id` values only).
5. **Svitanok Jobs** (`/api/v1/jobs/*`) — photography job registry with optional validated links to Mistse reservations and Zorya galleries, strict workflow transitions (`scheduled -> photographed -> selection_sent -> client_chose -> delivered`, plus `cancelled` from non-final states), and disabled-by-default AI suggestions (no payments, no photo files, synthetic identifiers only).
6. **Public Catalog** (`/api/publico/catalogo`, `/api/publico/catalogo-meta.csv`, `/api/v1/catalogo/*`) — single source of truth for approved public brand, channels, service areas, hours, services, integer-cent packages, extra treated photo price, Meta catalog CSV feed, and owner-only audited updates.
7. **Public Booking Flow (Default-OFF)** (`/api/booking/config`, `/api/booking/holds*`, `/api/booking/webhooks/*`) — feature-gated temporary holds, server-authoritative 50% card-base deposits, explicit `SIM`/`NÃO` image-use authorization, `< 18` legal guardian contract signers, Autentique HMAC verification, active InfinitePay `/payment_check` verification, and `--sweep-expired-holds` expiration sweeps (see `../docs/specs/public-booking-flow.spec.md` and `../.env.example`).

## Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `DATABASE_URL` | *(required)* | PostgreSQL connection string (e.g. `postgres://zorya:zorya_test@127.0.0.1:5432/zorya_test`). |
| `BIND_ADDR` | `127.0.0.1:8080` | Local TCP address to bind. |
| `AI_ASSIST_ENABLED` | `false` | Gate for all `/ai/*` endpoints. Returns `403 Forbidden` when disabled. |
| `AI_PROVIDER` | `local` | Pluggable AI adapter (`local` or OpenAI-compatible). |
| `AI_API_KEY` | *(unset)* | Own API key via environment/local vault (never commit or paste in chat). |
| `AUTH_BOOTSTRAP_TOKEN` | *(unset)* | One-time token for `POST /api/v1/auth/bootstrap` to create the first `owner` (placeholder only in docs). Disabled once an owner exists. |
| `AUTH_BOOTSTRAP_USERNAME` | *(unset)* | Optional username for first-owner creation on startup alongside `AUTH_BOOTSTRAP_PASSWORD_HASH`. |
| `AUTH_BOOTSTRAP_PASSWORD_HASH` | *(unset)* | Optional pre-generated Argon2id PHC hash for first-owner creation on startup (disabled once an owner exists). |
| `AUTH_SESSION_TTL_SECONDS` | `28800` | Session expiry TTL in seconds (default 8 hours). |
| `AUTH_COOKIE_SECURE` | `false` | Set `true` (or `APP_ENV=production`) behind HTTPS to add the `Secure` cookie attribute. |
| `AUTH_MAX_LOGIN_ATTEMPTS` | `5` | Failed login attempts before temporary lockout (`429 Too Many Requests`). |
| `AUTH_LOCKOUT_SECONDS` | `300` | Lockout window in seconds after max failed attempts. |
| `CORS_ALLOW_ORIGIN` | *(localhost only)* | Optional single explicit origin for credentialed CORS (wildcards `*` are rejected). |
| `CATALOG_META_IMAGE_URL` | *(ignored)* | No longer used. Meta CSV package images are the fixed Pedro-approved portfolio photos in code (`backend/src/catalog/models.rs`), so the feed cannot point at an unapproved image through configuration. A stale value in the environment is harmless. |

## Authentication, RBAC & Security Boundary

- **Public routes only:** `GET /health`, `POST /api/v1/auth/bootstrap` (disabled once an owner exists), `POST /api/v1/auth/login`, `GET /api/publico/catalogo`, and `GET /api/publico/catalogo-meta.csv`.
- **Protected routes:** Every other `/api/v1/*` route (Zorya galleries/selection, Hedla finance, Svitlo study, Mistse booking, Svitanok jobs, AI gates, `/api/v1/auth/me`, `/api/v1/auth/logout`, `/api/v1/users*`, `/api/v1/catalogo/*`) requires a valid `HttpOnly; SameSite=Lax` session cookie (`tenorio_session`). Unauthenticated, expired, or revoked sessions return `401 Unauthorized`.
- **Roles (no public self-registration):**
  - `owner`: full access, plus user management (`GET/POST /api/v1/users`, `POST /api/v1/users/{id}/deactivate`, `POST /api/v1/users/{id}/reset-password`) and catalog management (`PUT /api/v1/catalogo/itens/{item_id}`, `PUT /api/v1/catalogo/perfil`, `GET /api/v1/catalogo/auditoria`). Cannot deactivate the last active owner (`409 Conflict`).
  - `member`: read/write on operational data; `403 Forbidden` on `/api/v1/users*` and `/api/v1/catalogo/*`.
  - `viewer`: read-only (`GET`/`HEAD`); all writes and `/api/v1/catalogo/*` return `403 Forbidden`.
- **CSRF & CORS:** State-changing cookie-authenticated requests (`POST`, `PUT`, `PATCH`, `DELETE`) must include a non-empty `X-Requested-With` header (sent automatically as `tenorio-ui` by `painel.html` and `galeria.html`). Credentialed CORS allows localhost/127.0.0.1 (or `CORS_ALLOW_ORIGIN`) with `Access-Control-Allow-Credentials: true` and never permits `*`. Strictly scoped non-credentialed public CORS (`Access-Control-Allow-Origin: *`, `Access-Control-Allow-Methods: GET, OPTIONS`, no credentials header) applies **only** to `GET /api/publico/catalogo` and `GET /api/publico/catalogo-meta.csv`.
- **Passwords & Sessions:** Argon2id hashing only (minimum 12 characters); opaque 256-bit random session tokens stored only as SHA-256 hashes in PostgreSQL; logout, deactivation, and password reset revoke sessions server-side; login returns a generic `"invalid credentials"` error with basic rate limiting.
- **Per-Gallery Client Access Tokens (`X-Gallery-Token`):**
  - Staff `owner`/`member` can issue a scoped, expiring token for one gallery (`POST /api/v1/galleries/{gallery_id}/tokens` with optional `expires_in_hours` in `1..=720`, default `168`, and optional `label`), list metadata (`GET /api/v1/galleries/{gallery_id}/tokens`), and revoke (`POST /api/v1/galleries/{gallery_id}/tokens/{token_id}/revoke`). `viewer` gets `403 Forbidden`; unauthenticated gets `401 Unauthorized`.
  - The plaintext token is returned **once** on issuance and stored only as a SHA-256 hash in PostgreSQL (`gallery_access_tokens`).
  - Clients pass the token in the `X-Gallery-Token` header (never query string to the API) to access **only** `GET /api/v1/galleries/{gallery_id}`, `GET /api/v1/galleries/{gallery_id}/selections.json`, and `POST /api/v1/galleries/{gallery_id}/selections`. No cookie session is created.
  - Cross-gallery tokens return `403 Forbidden`. Expired, revoked, malformed, or unknown tokens return `401 Unauthorized`. All non-gallery routes reject gallery tokens with `401 Unauthorized`.
  - Local workflow (placeholders only):
    ```bash
    # Issue (owner/member cookie required)
    curl -sS -X POST http://127.0.0.1:8080/api/v1/galleries/<GALLERY_ID>/tokens \
      -b "<COOKIE_FILE>" -H 'x-requested-with: tenorio-ui' -H 'content-type: application/json' \
      -d '{"expires_in_hours":168,"label":"<CLIENT_LABEL>"}'

    # Share link (galeria.html reads ?gallery=...&token=..., strips token from URL, and sends X-Gallery-Token)
    # http://127.0.0.1:8000/galeria.html?gallery=<GALLERY_ID>&token=<ONE_TIME_TOKEN>

    # Revoke
    curl -sS -X POST http://127.0.0.1:8080/api/v1/galleries/<GALLERY_ID>/tokens/<TOKEN_ID>/revoke \
      -b "<COOKIE_FILE>" -H 'x-requested-with: tenorio-ui'
    ```

### Bootstrapping the First Owner Locally

Option A (one-time HTTP bootstrap):
```bash
export DATABASE_URL="postgres://<USER>:<PASSWORD>@127.0.0.1:5432/<DB>"
export AUTH_BOOTSTRAP_TOKEN="<ONE_TIME_RANDOM_TOKEN>"
cargo run
```
Then send a single `POST /api/v1/auth/bootstrap` with `{ "setup_token": "<ONE_TIME_RANDOM_TOKEN>", "username": "<OWNER_USER>", "password": "<STRONG_12+_CHAR_PASSWORD>" }`. Subsequent bootstrap calls return `403 Forbidden`.

Option B (pre-generated Argon2id hash on startup):
```bash
export AUTH_BOOTSTRAP_USERNAME="<OWNER_USER>"
export AUTH_BOOTSTRAP_PASSWORD_HASH="<ARGON2ID_PHC_HASH>"
cargo run
```
Once an owner exists in PostgreSQL, both bootstrap paths are permanently disabled.


## Mistse Booking API

- `POST /api/v1/booking/resources` — create a resource (`name`, `resource_kind`: `room` | `studio` | `equipment`, optional `description`, `capacity` >= 1).
- `GET /api/v1/booking/resources` — list all resources.
- `GET /api/v1/booking/resources/{resource_id}` — get a resource.
- `POST /api/v1/booking/resources/{resource_id}/availability` — add an ISO weekday (`1` = Monday .. `7` = Sunday) availability window (`start_time`, `end_time`, UTC `HH:MM:SS`).
- `GET /api/v1/booking/resources/{resource_id}/availability` — list availability windows for a resource.
- `POST /api/v1/booking/reservations` — create a reservation (`resource_id`, synthetic `holder_id`, `title`, optional `notes`, `start_at`, `end_at` RFC 3339 UTC). Rejects overlapping active reservations on the same resource with `409 Conflict`. Adjacent slots (`end_at == start_at`) are accepted.
- `GET /api/v1/booking/reservations` — list reservations filtered by optional `resource_id`, `date` (`YYYY-MM-DD`), or `from`/`to` (RFC 3339), and `include_cancelled` (default `false`).
- `GET /api/v1/booking/resources/{resource_id}/reservations` — list reservations for a specific resource (supports `date`, `from`/`to`, `include_cancelled`).
- `GET /api/v1/booking/reservations/{reservation_id}` — get a reservation.
- `POST /api/v1/booking/reservations/{reservation_id}/cancel` — cancel an active reservation, freeing the time slot. Double-cancellation returns `409 Conflict`.
- `POST /api/v1/booking/ai/suggestions` — disabled by default (`403 Forbidden` unless `AI_ASSIST_ENABLED=true`).

### Local Usage Example (Synthetic Data Only)

```bash
export DATABASE_URL="postgres://zorya:zorya_test@127.0.0.1:5432/zorya_test"
cargo run
```

```bash
# 1. Create a synthetic studio resource
curl -sS -X POST http://127.0.0.1:8080/api/v1/booking/resources \
  -H 'content-type: application/json' \
  -d '{"name":"Synthetic Studio A","resource_kind":"studio","capacity":4}'

# 2. Add a Monday availability window (09:00-18:00 UTC)
curl -sS -X POST http://127.0.0.1:8080/api/v1/booking/resources/<RESOURCE_ID>/availability \
  -H 'content-type: application/json' \
  -d '{"weekday":1,"start_time":"09:00:00","end_time":"18:00:00"}'

# 3. Create a synthetic reservation
curl -sS -X POST http://127.0.0.1:8080/api/v1/booking/reservations \
  -H 'content-type: application/json' \
  -d '{"resource_id":"<RESOURCE_ID>","holder_id":"syn-holder-001","title":"Synthetic Session","start_at":"2026-12-21T10:00:00Z","end_at":"2026-12-21T12:00:00Z"}'

# 4. List active reservations for the day
curl -sS "http://127.0.0.1:8080/api/v1/booking/reservations?date=2026-12-21"

# 5. Cancel a reservation (frees the slot)
curl -sS -X POST http://127.0.0.1:8080/api/v1/booking/reservations/<RESERVATION_ID>/cancel
```

## Svitanok Jobs API

- `POST /api/v1/jobs` — create a photography job (`job_code`, `title`, optional `notes`, `scheduled_at` RFC 3339 UTC, optional `reservation_id`, optional `gallery_id`). Validates linked Mistse reservation and Zorya gallery when provided (`404 Not Found` if unknown). Duplicate `job_code` returns `409 Conflict`.
- `GET /api/v1/jobs` — list jobs filtered by optional `state`, `date` (`YYYY-MM-DD`), or `from`/`to` (RFC 3339 UTC). Cannot combine `date` with `from`/`to`.
- `GET /api/v1/jobs/{job_id}` — fetch a single job with its linked `reservation_id` and `gallery_id`.
- `POST /api/v1/jobs/{job_id}/transition` — advance job state (`target_state`, optional `gallery_id` to attach an existing Zorya gallery, optional `notes`). Enforces strict transitions only: `scheduled -> photographed -> selection_sent -> client_chose -> delivered`, plus `cancelled` from any non-final state. Invalid jumps or transitions out of `delivered`/`cancelled` return `409 Conflict`.
- `POST /api/v1/jobs/{job_id}/cancel` — cancel a non-final job. Transitions out of `delivered`/`cancelled` return `409 Conflict`.
- `POST /api/v1/jobs/ai/suggestions` — disabled by default (`403 Forbidden` unless `AI_ASSIST_ENABLED=true`).

### Local Usage Example (Synthetic Data Only)

```bash
# 1. Create a synthetic job linked to an existing Mistse reservation
curl -sS -X POST http://127.0.0.1:8080/api/v1/jobs \
  -H 'content-type: application/json' \
  -d '{"job_code":"syn-job-001","title":"Synthetic Session","scheduled_at":"2026-12-21T10:00:00Z","reservation_id":"<RESERVATION_ID>"}'

# 2. Transition scheduled -> photographed -> selection_sent (linking a Zorya gallery)
curl -sS -X POST http://127.0.0.1:8080/api/v1/jobs/<JOB_ID>/transition \
  -H 'content-type: application/json' \
  -d '{"target_state":"photographed"}'

curl -sS -X POST http://127.0.0.1:8080/api/v1/jobs/<JOB_ID>/transition \
  -H 'content-type: application/json' \
  -d '{"target_state":"selection_sent","gallery_id":"syn-gallery-001"}'

# 3. List jobs by state
curl -sS "http://127.0.0.1:8080/api/v1/jobs?state=selection_sent"
```

## Public Catalog API (Single Source of Truth)

- `GET /api/publico/catalogo` — public read-only JSON (no cookie, gallery token, or CSRF header required). Returns `brand`, `commercial_phone`, `site`, `instagram`, `service_areas`, `hours`, `description`, `services`, `packages` (integer-cent Pix and card prices plus `treated_photos`), `extra_photo` (integer-cent standard price), `version`, and `updated_at`. Exposes zero private, client, actor, or audit fields. Sends `Cache-Control: public, max-age=60, stale-while-revalidate=300`, `ETag: "catalogo-v<version>"`, and scoped non-credentialed public CORS (`Access-Control-Allow-Origin: *`, no `Access-Control-Allow-Credentials`).
- `GET /api/publico/catalogo-meta.csv` — public Meta catalog CSV generated from the exact same catalog data with header `id,title,description,availability,condition,price,link,image_link,additional_image_link,brand` for the 3 package rows only (`pacote-essencial`, `pacote-completo`, `pacote-premium`). The extra photo is not its own row; its price, read from catalog data, appears inside each package description together with treated photos, portfolio bonus, people, duration, card price, additional person and additional time. Prices are formatted from integer cents without floating-point math (e.g. `299.90 BRL`). Images are the fixed Pedro-approved portfolio photos per package (Essencial `a01` + `a03`,`a09`; Completo `a07` + `a10`,`a05`; Premium `a11` + `a12`,`a06`,`a08`), no image configuration needed.
- `PUT /api/v1/catalogo/itens/{item_id}` — **owner-only** (`401` unauthenticated, `403` for `member`, `viewer`, or missing `X-Requested-With`). Updates `name`, `treated_photos`, `pix_price_cents`, `card_price_cents` (packages), or `price_cents` (`foto-extra-tratada`). Rejects unknown JSON fields, non-positive cents, negative photo counts, and unknown item IDs. Accepted changes increment `version`, update `updated_at`, and append audit rows atomically in the same transaction/lock. No-op writes return the current catalog unchanged with zero new audit rows.
- `PUT /api/v1/catalogo/perfil` — **owner-only** (`401`/`403` as above). Updates approved public profile fields (`brand`, `commercial_phone`, `site`, `instagram`, `hours`, `description`, `service_areas`, `services`) with atomic version increment and audit trail.
- `GET /api/v1/catalogo/auditoria` — **owner-only** audit history (`actor_user_id`, `actor_username`, `target`, `old_value`, `new_value`, `created_at`).
- **Idempotent Seed Rule:** Migration `0008_catalog.sql` and `PgCatalogStore::ensure_seeded()` seed only the approved public catalog data using `ON CONFLICT DO NOTHING` (and empty-table guards for `catalog_service_areas` / `catalog_services`). Re-running migrations or restarting the server never duplicates rows and never overwrites an owner edit made later.
- **Current status:** Catalog back end deployed and Meta/WhatsApp catalog connected on 2026-12-24 with the scheduled feed URL; Google Business Profile API request or write not started (`docs/catalogo-sincronizacao-google.md` is design only).

## Verification

From `backend/`:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets -- --nocapture
```

PostgreSQL integration tests (`postgres_*`) run automatically when `DATABASE_URL` is set and skip gracefully otherwise.
