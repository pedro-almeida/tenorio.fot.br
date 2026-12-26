<!--
[PT-BR]: Resumo arquitetural conciso do repositório tenorio.fot.br (front-end estático Modelo B, fatias do backend Rust + PostgreSQL, flags default-OFF e invariantes de segurança).
[EN-GB]: Concise architectural context summary for tenorio.fot.br (Modelo B static frontend, Rust + PostgreSQL backend slices, default-OFF feature flags, and security invariants).
[AI-CTX]:
@llm-context: Agent orientation summary at docs/AGENT_CONTEXT.md read at session start alongside AGENTS.md.
@llm-invariant: All automation, AI, and external payment/signature integrations default to false; zero secrets or client PII in git or logs; Modelo B pure B&W static site preserves WhatsApp fallback.
@llm-governance: Indexes closed architecture decisions, backend modules, migrations, and verification commands.
-->

# Agent Context (`tenorio.fot.br`)

## 1. Repository Architecture (Closed Decisions)

- **Static Frontend (`/`)**: Zero-build HTML5 + CSS3 + vanilla ES6+ JS (`index.html`, `galeria.html`, `painel.html`, `privacidade.html`, `termos.html`, `404.html`), hosted on GitHub Pages (`CNAME` -> `tenorio.fot.br`), pure black-and-white **Modelo B** IDV, local `Chakra Petch` fonts, Fibonacci spacing (`3..89px`), consent-gated 11-photo portfolio (`A01`, `A03–A12`; `A02` excluded), and client-side WhatsApp quote flow (`#form-orcamento` in `assets/js/main.js`).
- **Rust + PostgreSQL Backend (`backend/`)**: `axum 0.8` + `sqlx 0.8` crate `tenorio-zorya-backend` with dual `InMemory*` and `Pg*` stores for offline + PostgreSQL testing:
  1. `store` (`0001_init.sql`, `0007_gallery_access_tokens.sql`) — Zorya Photo galleries, `selections.json`, and scoped `X-Gallery-Token` access.
  2. `finance` (`0002_hedla_finance.sql`) — Hedla Finance integer-cent ledger.
  3. `study` (`0003_svitlo_study.sql`) — Svitlo Study spaced-review queue.
  4. `booking` (`0004_mistse_booking.sql`) — Mistse internal resource/window reservations.
  5. `jobs` (`0005_svitanok_jobs.sql`) — Svitanok photography job workflow.
  6. `auth` (`0006_auth_users_sessions.sql`) — Argon2id staff RBAC (`owner`, `member`, `viewer`), SHA-256 session cookies, CSRF (`X-Requested-With`), and login lockout.
  7. `catalog` (`0008_catalog.sql`) — Single-source-of-truth public catalog (`/api/publico/catalogo`, `/api/publico/catalogo-meta.csv`, owner-only `/api/v1/catalogo/*`).
  8. `public_booking` (`0009_public_booking_flow.sql` + planned `0010_public_booking_calendar.sql`, rollbacks in `backend/sql/rollback/`) — Default-OFF public booking hold flow with isolated `SignatureProvider` (`AutentiqueAdapter`), `PaymentProvider` (`InfinitePayAdapter`), and `CalendarProvider` (`GoogleCalendarAdapter` for agenda `"Fotografias"`).

## 2. Public Booking Module (`backend/src/public_booking/`, `assets/js/public-booking.js`)

Specification: [`docs/specs/public-booking-flow.spec.md`](specs/public-booking-flow.spec.md).

- **Default-OFF Feature Flags** (see `.env.example`):
  - `BOOKING_PUBLIC_ENABLED=false` (master gate; `#reserva-online` stays `hidden` and `#form-orcamento` WhatsApp fallback remains primary).
  - `AUTENTIQUE_ENABLED=false` (`AUTENTIQUE_SANDBOX=true` default).
  - `INFINITEPAY_ENABLED=false` (note: InfinitePay has **no sandbox**, **no API link cancellation**, and **no API refund**).
  - `GOOGLE_CALENDAR_ENABLED=false` (agenda `"Fotografias"` real availability query + post-confirmation idempotent event creation; public clients only ever see free/occupied).
  - `EXPIRATION_SWEEP_ENABLED=false` (background sweep gate; one-shot CLI hook `--sweep-expired-holds` also available).
- **Non-Negotiable Invariants**:
  - Server-authoritative integer-cent pricing (`Essencial` `29990`/`32990`, `Completo` `44990`/`49990`, `Premium` `59990`/`65990`, extra photo `1000` post-shoot only). Client-sent price/amount/discount fields are ignored.
  - 50% deposit links always use **50% of the card price** (`16495`, `24995`, `32995` cents), never the cheaper Pix price, with `options.single_payment = true` and `options.valid_until = hold_expires_at` when `INFINITEPAY_API_KEY` is set, plus optional `INFINITEPAY_PIX_DISCOUNT_PERCENT`.
  - A booking becomes `confirmed` **only** when `contract_status == signed` **and** active `POST /payment_check` confirms `paid == true` with matching `order_nsu` and `amount >= min_expected` (`paid_amount > amount` is allowed for installment fee pass-through), **and** (when `GOOGLE_CALENDAR_ENABLED=true`) an immediate availability re-check on `"Fotografias"` succeeds before idempotent event creation. Paid-before-signed, payment-after-expiry, Calendar conflict races, and post-confirmation refunds transition to sticky `manual_review` with a redacted alert.
  - `image_use_consent` requires explicit `SIM` (`yes`) or `NÃO` (`no`) with **no** default pre-selection, timestamped separately from `terms_accepted`.
  - Clients `< 18` years old on the server clock require complete `guardian` metadata and include the legal guardian as a required contract signer.
  - Zero CPFs, full e-mails/phones, raw webhook bodies, other calendar event details, or API/webhook/Calendar secrets may ever appear in logs, `Debug` output, or git.

## 3. Mandatory Verification Commands

```bash
node scripts/check-consent.mjs
node scripts/test-client-gallery.mjs
node scripts/test-dashboard.mjs
node scripts/test-site-catalog.mjs
node scripts/test-public-booking.mjs
node scripts/test-graphify-local.mjs
node scripts/test-hedla.mjs
(cd backend && cargo fmt --all -- --check && cargo clippy --all-targets -- -D warnings && cargo test --all-targets)
```

## 4. Hedla Finance Preview Slice (`feat/hedla-finance-v1`)

- **Branch / Base**: `feat/hedla-finance-v1` created from `origin/main` (`067aa088e5bc48a2245dff60074d31b95e69da07`).
- **Frontend**: `hedla.html`, `assets/css/hedla.css`, `assets/js/hedla.js` (asset stamp `?v=20261226-4`), warm editorial palette (`#F7F4EF`, `#EDE7DD`, `#2C1F14`, `#594A3E`, `#8B5E3C`, `#6B462B`, `#D6CCC0`), light/dark themes, golden-ratio `61.8fr/38.2fr`, strict integer-cent `pt-BR` parsing/formatting (zero floats), test/preview label only.
- **Backend**: Physically isolated test-only routes `GET /api/hedla/overview` and `POST /api/hedla/transactions` backed by a separate `HedlaPreviewState` (`Arc<InMemoryFinanceStore>`) with fictional seeded data. Existing `/api/v1/finance/*` routes remain protected behind `require_auth_and_rbac`. `CreateHedlaPreviewTransactionRequest` enforces `#[serde(deny_unknown_fields)]`, positive bounded `amount_cents` (`<= 100_000_000_000`), and `saturating_add`/`saturating_sub` in `build_monthly_report`.
- **Gates**: All 7 provider gates stay `false` in `.env.example` (`BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, `EXPIRATION_SWEEP_ENABLED`, `DELIVERY_EMAIL_ENABLED`, `CORPORATE_LINKTREE_ENABLED`).
- **Local run (no Docker)**: Run the backend (`cd backend && cargo run`) with `APP_ENV=development` and open `/hedla.html` served against the same origin, or run `node scripts/test-hedla.mjs` offline.
- **Manual pendencies**: Review and merge decision for `feat/hedla-finance-v1`, keeping all 7 gates OFF until Pedro approves each integration separately.

