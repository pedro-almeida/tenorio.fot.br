<!--
[PT-BR]: Documentação do backend Rust + PostgreSQL (Zorya Photo, Hedla Finance, Svitlo Study, Mistse Booking e Svitanok Jobs), variáveis de ambiente, uso local e testes sintéticos.
[EN-GB]: Documentation for the Rust + PostgreSQL backend (Zorya Photo, Hedla Finance, Svitlo Study, Mistse Booking, and Svitanok Jobs), environment variables, local usage, and synthetic tests.
[AI-CTX]:
@llm-context: Backend guide at backend/README.md for tenorio-zorya-backend.
@llm-invariant: Zero hardcoded secrets, zero payments, zero photo files, zero personal/client/work data; AI helpers strictly disabled by default.
@llm-workflow: Documents local startup, Mistse Booking and Svitanok Jobs API routes, and verification commands.
-->

# `tenorio-zorya-backend` (Rust + PostgreSQL)

Minimal Rust (`axum` + `sqlx`) backend housing five independent, synthetic-tested API slices:

1. **Zorya Photo** (`/api/v1/galleries/*`) — client gallery selection flow (`selections.json`).
2. **Hedla Finance** (`/api/v1/finance/*`) — accounts, categories, integer-cent transactions, budgets, and monthly report.
3. **Svitlo Study** (`/api/v1/study/*`) — notes, flashcards, explainable FSRS-like spaced-review queue, and search.
4. **Mistse Booking** (`/api/v1/booking/*`) — bookable resources (`room`, `studio`, `equipment`), weekday availability windows, conflict-checked reservations, cancellation, and day/period/resource listing (no payments, synthetic `holder_id` values only).
5. **Svitanok Jobs** (`/api/v1/jobs/*`) — photography job registry with optional validated links to Mistse reservations and Zorya galleries, strict workflow transitions (`scheduled -> photographed -> selection_sent -> client_chose -> delivered`, plus `cancelled` from non-final states), and disabled-by-default AI suggestions (no payments, no photo files, synthetic identifiers only).

## Environment Variables

| Variable | Default | Description |
| --- | --- | --- |
| `DATABASE_URL` | *(required)* | PostgreSQL connection string (e.g. `postgres://zorya:zorya_test@127.0.0.1:5432/zorya_test`). |
| `BIND_ADDR` | `127.0.0.1:8080` | Local TCP address to bind. |
| `AI_ASSIST_ENABLED` | `false` | Gate for all `/ai/*` endpoints. Returns `403 Forbidden` when disabled. |
| `AI_PROVIDER` | `local` | Pluggable AI adapter (`local` or OpenAI-compatible). |
| `AI_API_KEY` | *(unset)* | Own API key via environment/local vault (never commit or paste in chat). |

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

## Verification

From `backend/`:

```bash
cargo fmt --all -- --check
cargo clippy --all-targets -- -D warnings
cargo test --all-targets -- --nocapture
```

PostgreSQL integration tests (`postgres_*`) run automatically when `DATABASE_URL` is set and skip gracefully otherwise.
