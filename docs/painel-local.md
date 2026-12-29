<!--
[PT-BR]: Guia de uso local do painel operacional painel.html (leitura e ações de escrita sintéticas para Svitanok, Mistse, revisões Svitlo, contas/categorias e lançamentos rápidos Hedla, sem backend novo e sem IA).
[EN-GB]: Local usage guide for the operational dashboard painel.html (read views plus synthetic write actions for Svitanok, Mistse, Svitlo reviews, and Hedla accounts/categories/quick transactions, with no new backend scope and zero AI calls).
[AI-CTX]:
@llm-context: Operational documentation at docs/painel-local.md for infra/tailnet/admin/index.html and infra/tailnet/admin/dashboard.js.
@llm-invariant: Documents synthetic-only identifiers, zero payments, zero innerHTML, zero AI calls, and existing localhost API endpoints only.
@llm-workflow: Explains local startup, Svitanok/Mistse/Svitlo/Hedla quick-write actions, HTTP 400/404/409 inline error handling, deferred forms, and Node.js verification scripts.
-->

# Local & Tailnet Dashboard Usage (`infra/tailnet/admin/index.html` -> `/admin/`)

> **Relocation note:** The admin shell (`painel.html`) and its admin-only assets (`dashboard.js`, `dashboard.css`) have been moved out of the public GitHub Pages tree into `infra/tailnet/admin/` and are served exclusively inside the tailnet at `/admin/` (with `/painel.html` redirecting `301 -> /admin/` inside the tailnet and returning `404` publicly). See [`docs/admin-tailnet.md`](admin-tailnet.md).

`infra/tailnet/admin/index.html` is a standalone, static, zero-framework operational dashboard for testing against the existing Rust + PostgreSQL API. It uses **synthetic identifiers only** and makes **zero AI calls**, **zero payment calls**, and **zero backend modifications**.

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

- **Defense-in-depth only:** Browser helpers [`isLocalOrTailscaleHost`](../infra/tailnet/admin/dashboard.js) and [`evaluateAdminAccessGuard`](../infra/tailnet/admin/dashboard.js) recognize loopback (`localhost`, `127.0.0.1`, `::1`), `*.ts.net` MagicDNS, and `100.64.0.0/10` CGNAT IPv4 addresses. They are defense-in-depth only; real Tailscale enforcement **must** sit at the reverse proxy/firewall, and real auth/RBAC remains enforced server-side by `backend/src/auth/middleware.rs`.
- **RBAC helper parity:** `canPerformAdminAction` and `formatRoleLabelPtBr` mirror backend rules (`owner`-only for `users`, `catalog`, and `audit`; `owner`/`member` write and `viewer` read-only for `jobs` and `booking`).
- **Postpone manual-assisted draft queue:** `POSTPONE_ENABLED=false` and `POSTPONE_AUTO_PUBLISH=false` default OFF in `.env.example` (tokens are env-var only, never in frontend/repo). `createPostponeFallbackDraft` enforces isolated accounts (`@tenorio.fot.br` inbound-only, `@espectroipe`, `@loading.psi`, `@inhain_pedro`), fixed approval order (`image -> text -> account -> schedule`), `publishMode: "MANUAL_ASSISTED_QUEUE"`, and `autoPublish: false`.

## Controlled VPS Tailscale-Only Deployment Runbook

> **Execution boundary:** Run manually over SSH as `obi-two` (`sudo` password typed by Pedro). Do **not** alter DNS records, do **not** expose `painel.html` or `/api/v1/*` on the public vhost (`espectroipe.com.br/projeto`, which must stay public `GET` only), and do **not** enable `POSTPONE_ENABLED` until Pedro confirms the Postpone plan supports GraphQL API.

### Verified Environment Facts (No Secrets)
- Systemd service: `tenorio-projeto`
- Backend bind address: `127.0.0.1:8091`
- Repo clone: `/opt/tenorio-projeto`
- Environment file: `/etc/tenorio-projeto.env` (mode `600`)
- Public Nginx vhost: `espectroipe.com.br/projeto` (public `GET` routes only)
- PostgreSQL database: `tenorio_projeto`
- Operator user: `obi-two` (`sudo` with password typed by Pedro)

### 1. Mandatory Pre-Deploy Backup (Before Any Restart or Deploy)

```bash
STAMP="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP_DIR="/var/backups/tenorio-projeto/${STAMP}"
sudo install -d -m 700 "${BACKUP_DIR}"

# PostgreSQL full dump
sudo -u postgres pg_dump -Fc tenorio_projeto | sudo tee "${BACKUP_DIR}/tenorio_projeto.dump" > /dev/null

# Env file (preserve mode 600) and current binary/repo metadata
sudo cp -a /etc/tenorio-projeto.env "${BACKUP_DIR}/tenorio-projeto.env"
sudo chmod 600 "${BACKUP_DIR}/tenorio-projeto.env"
git -C /opt/tenorio-projeto rev-parse HEAD | sudo tee "${BACKUP_DIR}/git-head.txt" > /dev/null
sudo cp -a /opt/tenorio-projeto/backend/target/release/tenorio-zorya-backend "${BACKUP_DIR}/tenorio-zorya-backend" 2>/dev/null || true
```

### 2. Tailscale-Only Nginx Server Block (Admin UI + Admin API)

Keep `espectroipe.com.br/projeto` strictly on public `GET` routes. Bind the admin block **only** to `<TAILSCALE_IP>` (replace `<TAILSCALE_IP>` and `<TAILSCALE_HOST>` locally on the VPS; never commit real IPs or tokens):

```nginx
server {
    listen <TAILSCALE_IP>:8443 ssl;
    server_name <TAILSCALE_HOST>;

    # Restrict strictly to Tailscale CGNAT range in addition to interface bind
    allow 100.64.0.0/10;
    deny all;

    root /opt/tenorio-projeto;
    index painel.html;

    location = /painel.html {
        add_header X-Robots-Tag "noindex, nofollow" always;
        try_files $uri =404;
    }

    location /assets/ {
        try_files $uri =404;
    }

    location /api/v1/ {
        proxy_pass http://127.0.0.1:8091;
        proxy_set_header Host $host;
        proxy_set_header X-Real-IP $remote_addr;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
    }

    location = /health {
        proxy_pass http://127.0.0.1:8091/health;
    }
}
```

### 3. Controlled Reload & Verification

```bash
sudo nginx -t && sudo systemctl reload nginx
sudo systemctl restart tenorio-projeto
sudo systemctl status tenorio-projeto --no-pager
curl -fsS http://127.0.0.1:8091/health
```

### 4. Rollback Steps

```bash
# Restore previous binary and env file from ${BACKUP_DIR}, then restart
sudo cp -a "${BACKUP_DIR}/tenorio-projeto.env" /etc/tenorio-projeto.env
sudo chmod 600 /etc/tenorio-projeto.env
sudo cp -a "${BACKUP_DIR}/tenorio-zorya-backend" /opt/tenorio-projeto/backend/target/release/tenorio-zorya-backend 2>/dev/null || true
sudo systemctl restart tenorio-projeto
# Database restore (only if migrations/data must be reverted)
# sudo -u postgres pg_restore --clean --if-exists -d tenorio_projeto "${BACKUP_DIR}/tenorio_projeto.dump"
```

### 5. Explicit Postpone API Activation Gate

- Keep `POSTPONE_ENABLED=false` and `POSTPONE_AUTO_PUBLISH=false` in `/etc/tenorio-projeto.env`.
- Do **not** add a live `POSTPONE_API_TOKEN` or enable live GraphQL calls until Pedro explicitly confirms in writing that the Postpone plan supports GraphQL API.
- Until then, `POST /api/v1/postpone/draft` degrades cleanly to `MANUAL_ASSISTED_QUEUE` with `auto_publish: false`.

### 6. Same-Origin Reverse Proxy Checklist (Code Alone Cannot Resolve)

- [ ] Forward `/api/` (all `/api/v1/*` admin endpoints) on the **same origin** as `painel.html` to `http://127.0.0.1:8091`, keeping `espectroipe.com.br/projeto` strictly on public `GET` routes.
- [ ] **HTTPS / `Secure` cookie match (`tenorio_session`):** `backend/src/auth/models.rs` sets `cookie_secure = true` whenever `AUTH_COOKIE_SECURE=true` **or** `APP_ENV=production`. Over plain HTTP, browsers silently drop `; Secure` cookies and subsequent `/api/v1/jobs` and `/api/v1/booking/*` calls return `401 authentication required`. Serve the Tailscale admin block over HTTPS (TLS) **or** keep `AUTH_COOKIE_SECURE=false` and `APP_ENV` non-production only inside an encrypted Tailscale tunnel.
- [ ] Preserve `Cookie`, `Set-Cookie`, `X-Requested-With`, `Host`, and `X-Forwarded-Proto` headers so `tenorio_session` (`HttpOnly; SameSite=Lax; Path=/`) and CSRF checks work cleanly.
- [ ] Bind the admin server block strictly to the Tailscale interface (`<TAILSCALE_IP>` / `<TAILSCALE_HOST>`) with `allow 100.64.0.0/10; deny all;`.
- [ ] Confirm `/health` returns `200 OK` on the same Tailscale origin before signing in.
- [ ] Do **not** alter DNS or enable public admin links.

### 7. HTTPS via Tailscale Serve (Chosen Production Fix)

> **Security invariant:** Do **not** weaken or remove the `Secure` attribute on `tenorio_session`. Keep `APP_ENV=production` and `AUTH_COOKIE_SECURE=true` in `/etc/tenorio-projeto.env`, and serve `painel.html` + `/api/v1/*` exclusively over **HTTPS on the tailnet** using `tailscale serve`.
> **Never** use `tailscale funnel`, **never** change DNS records, and **never** expose admin routes publicly. Replace `<TAILSCALE_HOST>` / `<TAILSCALE_IP>` locally on the VPS; never commit real hostnames, IPs, or tokens.

#### Required Environment Alignment (`/etc/tenorio-projeto.env`, mode `600`)
```ini
APP_ENV=production
AUTH_COOKIE_SECURE=true
```

#### Exact `tailscale serve` Commands (Same-Origin HTTPS -> `127.0.0.1:8091`)
```bash
# Serve backend API and admin UI on the tailnet hostname over HTTPS (default port 443)
sudo tailscale serve --bg http://127.0.0.1:8091

# Inspect active serve configuration (confirm NO Funnel is enabled)
tailscale serve status
```

Tailscale Serve terminates HTTPS on `https://<TAILSCALE_HOST>` using a valid Tailscale-managed TLS certificate and proxies same-origin to `http://127.0.0.1:8091`, preserving `Cookie`, `Set-Cookie`, `X-Requested-With`, `Host`, and `X-Forwarded-Proto`.

#### Verification Steps (After Login)
```bash
# 1. Confirm health on the same HTTPS tailnet origin
curl -fsS "https://<TAILSCALE_HOST>/health"

# 2. Authenticate as owner (credentials entered interactively; never commit passwords)
curl -fsS -c /tmp/tenorio.cookies -X POST "https://<TAILSCALE_HOST>/api/v1/auth/login" \
  -H "content-type: application/json" \
  -H "x-requested-with: tenorio-ui" \
  -d '{"username":"<OWNER_USER>","password":"<OWNER_PASS>"}'

# 3. Confirm Secure cookie was stored and accepted on protected photography routes
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/auth/me"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/jobs"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/booking/resources"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/booking/reservations"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/publico/catalogo"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/catalogo/auditoria"
curl -fsS -b /tmp/tenorio.cookies "https://<TAILSCALE_HOST>/api/v1/galleries/<GALLERY_ID>"

# 4. Remove temporary cookie jar
rm -f /tmp/tenorio.cookies
```

#### Rollback Steps
```bash
# Disable Tailscale Serve completely
sudo tailscale serve --bg off
# Or reset all serve rules
sudo tailscale serve reset
tailscale serve status
```




