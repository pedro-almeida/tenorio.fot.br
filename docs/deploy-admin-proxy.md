<!--
[PT-BR]: Guia operacional para deploy auditável do backend administrativo (PR #78) e proxy reverso Cloudflare Worker em tenorio.fot.br/api/v1/*.
[EN-GB]: Operational runbook for auditable deployment of the admin backend (PR #78) and Cloudflare Worker reverse proxy on tenorio.fot.br/api/v1/*.
[AI-CTX]:
@llm-context: Documentation at docs/deploy-admin-proxy.md covering scripts/deploy-admin.sh and cloudflare/admin-proxy-worker.js.
@llm-invariant: Zero hardcoded hostnames or secrets; all send/charge/publish/InfinitePay gates remain OFF; exact API prefix allowlist enforced on both Worker and Nginx.
@llm-security: Requires Cloudflare IP allowlist, X-Tenorio-Origin-Secret matching root-only VPS file, no-store/noindex headers, and desktop/mobile verification.
-->

# Deploy Admin Proxy (`tenorio.fot.br/api/v1/*`)

This runbook deploys merged **PR #78** onto the VPS and wires a **Cloudflare Worker** reverse proxy for `tenorio.fot.br/api/v1/*`.

> **Safety invariant:** Keep all send/charge/publish/InfinitePay gates `false` in `/etc/tenorio-projeto.env`. Never commit or print `<ORIGIN_HOST>`, TLS keys, or `X-Tenorio-Origin-Secret`.

---

## 1. Derived API Allowlist (exact parity)

Both `scripts/deploy-admin.sh` (Nginx) and `cloudflare/admin-proxy-worker.js` enforce the **same** allowlist derived from `assets/js/dashboard.js` and `backend/src/` routes (any other path returns `404`):

- `/api/v1/auth/`
- `/api/v1/users`
- `/api/v1/admin/vault/`
- `/api/v1/whatsapp/conversations`
- `/api/v1/finance/`
- `/api/v1/booking/`
- `/api/v1/catalogo/auditoria`
- `/api/v1/galleries/`
- `/api/v1/jobs`
- `/api/v1/study/`

Both layers preserve `Cookie`, `Set-Cookie`, and `X-Requested-With` (CSRF guard), and set `Cache-Control: no-store`, `X-Robots-Tag: noindex, nofollow, noarchive`, and `X-Content-Type-Options: nosniff`.

---

## 2. VPS Deployment (after PR merge)

Dry-run first (makes zero changes):

```bash
bash /opt/tenorio-projeto/scripts/deploy-admin.sh --dry-run --origin-host <ORIGIN_HOST> --tls-cert <TLS_CERT_PATH> --tls-key <TLS_KEY_PATH>
```

Real run (one-line command as root / sudo):

```bash
sudo bash /opt/tenorio-projeto/scripts/deploy-admin.sh --origin-host <ORIGIN_HOST> --tls-cert <TLS_CERT_PATH> --tls-key <TLS_KEY_PATH>
```

What the script enforces:
1. Fails immediately if any gate (`WHATSAPP_LIVE_SEND_ENABLED`, `DELIVERY_EMAIL_ENABLED`, `POSTPONE_AUTO_PUBLISH`, `INFINITEPAY_ENABLED`, `INFINITEPAY_TEST_LINK_ENABLED`, `BOOKING_PUBLIC_ENABLED`, `EXPIRATION_SWEEP_ENABLED`) is enabled — printing **names only**.
2. Creates a verified backup in `/var/backups/tenorio-projeto/<UTC_TIMESTAMP>/` (`pg_dump -Fc` + `pg_restore --list`, env file `0600`, Nginx vhost copy, `git_head.txt`, `SHA256SUMS`) and aborts on any failure.
3. Ensures `/etc/tenorio-projeto/origin-secret` exists (`root:root`, `0600`, never printed).
4. Runs `git pull --ff-only` and rebuilds `backend/` (`cargo build --release` + `systemctl restart tenorio-projeto`) **only if `backend/` changed**.
5. Writes the Nginx origin vhost for `<ORIGIN_HOST>` with Cloudflare IPv4/IPv6 allowlist, `X-Tenorio-Origin-Secret` validation, rate limit (`10r/s`, burst `30`), exact prefix allowlist (`404` otherwise), runs `nginx -t`, and reloads Nginx.
6. Verifies `http://127.0.0.1:8091/health` and prints **masked** vault DB counts (`integration`, `field_name`, `entries` — zero values).
7. Prints exact rollback commands for the timestamped backup.

---

## 3. Cloudflare Worker Setup (Exact Steps)

1. **Create Worker:** In Cloudflare Dashboard → **Workers & Pages** → **Create** → **Create Worker** (e.g., `tenorio-admin-proxy`).
2. **Paste Code:** Replace the Worker script with [`cloudflare/admin-proxy-worker.js`](../cloudflare/admin-proxy-worker.js) and deploy.
3. **Configure Variables & Secrets** (Worker → **Settings** → **Variables and Secrets**):
   - Plaintext variable: `ORIGIN_HOST` = `<ORIGIN_HOST>` (no `https://`, no trailing slash).
   - Secret binding: `ORIGIN_SECRET` = exact contents of `/etc/tenorio-projeto/origin-secret` on the VPS (copy directly into Cloudflare secret UI; never print or paste into git/chat).
4. **Bind Route:** Worker → **Settings** → **Domains & Routes** → **Add** → **Route**:
   - Route: `tenorio.fot.br/api/v1/*`
   - Zone: `tenorio.fot.br`
5. **Confirm Origin DNS:** Ensure `<ORIGIN_HOST>` resolves to the VPS IP with TLS matching `<TLS_CERT_PATH>` / `<TLS_KEY_PATH>` and SSL/TLS mode set to **Full (strict)**.

---

## 4. Verification (Desktop & Mobile)

### Automated curl checks
```bash
# Non-allowlisted path MUST return 404 with no-store/noindex
curl -si https://tenorio.fot.br/api/v1/does-not-exist | head -n 20

# Allowlisted unauthenticated auth check MUST reach backend (401/200, NOT 403/502) and include no-store/noindex
curl -si https://tenorio.fot.br/api/v1/auth/me | head -n 20

# Direct origin without secret MUST be rejected (403)
curl -si https://<ORIGIN_HOST>/api/v1/auth/me | head -n 20
```

### Desktop verification (`>= 1280px`)
1. Open the admin panel (`/admin/` or `/painel.html`), confirm login works and session cookie (`Set-Cookie` / `Cookie`) persists across reload.
2. Confirm `X-Requested-With` CSRF header is preserved on mutation tests (only safe read/audit or non-destructive actions).
3. Verify vault status loads cleanly with honest error/empty states and zero secret values displayed.
4. Verify WhatsApp thread UI, minimized cards, and WCAG contrast.

### Mobile verification (`360px` – `390px`)
1. Open the admin panel on a mobile viewport (`360×800`).
2. Confirm login, reload persistence, and zero horizontal overflow.
3. Confirm vault cards and WhatsApp thread layout remain readable and interactive.
