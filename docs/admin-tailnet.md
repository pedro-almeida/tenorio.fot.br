<!--
[PT-BR]: Runbook para operar tenorio.fot.br/admin exclusivamente dentro da tailnet (offline fora dela, sem painel.html nem ativos do dashboard na raiz pública).
[EN-GB]: Runbook for operating tenorio.fot.br/admin exclusively inside the tailnet (offline outside it, with zero painel.html or dashboard assets in the public root).
[AI-CTX]:
@llm-context: Operational runbook at docs/admin-tailnet.md paired with infra/tailnet/ templates and scripts/deploy-tailnet-admin.sh.
@llm-invariant: Zero real IPs, zero Tailscale hostnames, zero secrets; admin shell and assets live strictly under infra/tailnet/admin/; galeria.html remains public.
@llm-security: Enforces preflight checks (Tailscale Serve :443 off, no wildcard listen 80/443 conflict, CoreDNS binary+unit present), verified backup archive + SHA-256 + restore-test before changes, DNS-01 cert renewal, pre-split-DNS curl --resolve proof, split-DNS exact-screen approval by Pedro, and decommissioning of public api-admin/Worker/origin secret after tailnet proof.
-->

# Admin Tailnet-Only Runbook (`tenorio.fot.br/admin`)

## Architecture

- **Outside tailnet (public internet / GitHub Pages):**
  - `tenorio.fot.br` serves the public static site and client gallery (`galeria.html` returns `200`).
  - `painel.html`, `admin/index.html`, `assets/js/dashboard.js`, and `assets/css/dashboard.css` are **removed** from the public tree; `/painel.html`, `/admin/`, `/assets/js/dashboard.js`, and `/assets/css/dashboard.css` all return `404`.
  - Any public API endpoint is **webhook-only** and MUST deny `/admin/`, `/painel.html`, `/infra/`, `/api/v1/admin/`, and `/api/v1/admin/vault/`.
- **Inside tailnet (split-DNS):**
  - Admin shell and admin-only assets live under `infra/tailnet/admin/` (`index.html`, `dashboard.js`, `dashboard.css`).
  - CoreDNS ([`infra/tailnet/Corefile.template`](../infra/tailnet/Corefile.template)) bound strictly to `TAILNET_IP:53` resolves `tenorio.fot.br` and `www.tenorio.fot.br` to `TAILNET_IP`.
  - Nginx ([`infra/tailnet/nginx-tenorio-tailnet.conf.template`](../infra/tailnet/nginx-tenorio-tailnet.conf.template)) bound strictly to `TAILNET_IP:443`:
    - Serves `/admin/` -> `infra/tailnet/admin/index.html` and `/admin/dashboard.css`, `/admin/dashboard.js` via `root <REPO_DIR>/infra/tailnet; index index.html; try_files $uri $uri/ =404; default_type text/html; autoindex off;` (zero `alias` directives, compatible with Nginx 1.18+) with `Cache-Control: no-store` and `X-Robots-Tag: noindex, nofollow, noarchive` (`301` from `/admin`, `/painel`, and `/painel.html`).
    - Blocks `/infra/` over HTTP (`404`).
    - Proxies `/health` and `/api/` same-origin to `127.0.0.1:8091`, preserving `Cookie`, `Set-Cookie`, and `X-Requested-With` (CSRF).
    - Serves public static files and `galeria.html` normally.

## Friendly Tailnet-Only Route (Link Bonito) & Infra Inventory

- **Canonical friendly route (Tailscale-only):** `https://tenorio.fot.br/admin/`
  - Legacy aliases inside the tailnet (`/admin`, `/painel`, `/painel.html`) return `301` to `/admin/`.
  - Works over Tailscale split-DNS with zero Tailscale MagicDNS hostnames or raw IPs in the URL; returns `404` outside the tailnet (public internet).
- **Infra inventory:**
  - Admin shell & assets: `infra/tailnet/admin/index.html`, `infra/tailnet/admin/dashboard.js`, `infra/tailnet/admin/dashboard.css`
  - Split-DNS & vhost templates: `infra/tailnet/Corefile.template`, `infra/tailnet/nginx-tenorio-tailnet.conf.template`
  - Deploy & preflight script: `scripts/deploy-tailnet-admin.sh`
  - Automated verification: `scripts/test-admin-tailnet.mjs`, `scripts/test-dashboard.mjs`
- **Host guard (defense-in-depth only):**
  - `isLocalOrTailscaleHost` and `evaluateAdminAccessGuard` in `infra/tailnet/admin/dashboard.js` allow loopback and `100.64.0.0/10` (plus MagicDNS suffixes for helper tests), deny public hosts (`non_tailscale_host`), and deny unauthenticated access (`missing_session`).
  - Real enforcement sits strictly at CoreDNS split-DNS + Nginx `TAILNET_IP:443` + server-side session/RBAC.
- **Mobile viewport verification (`320px`, `375px`, `414px`, `768px`):**
  - Static viewport/overflow/reduced-motion guards (`<meta name="viewport" content="width=device-width, initial-scale=1">`, `overflow-x: clip`, `min-width: 0`, `max-width: 100%`, `@media (max-width: 900px)`, `@media (max-width: 680px)`, `@media (prefers-reduced-motion: reduce)`) are verified in CI without real login or secrets.
  - Live logged-in mobile verification inside the tailnet: **`PENDENTE NITRO`** (cloud runners have no tailnet access).

## Mandatory VPS Preconditions (Enforced by Preflight)

`scripts/deploy-tailnet-admin.sh` runs three non-destructive preflight checks and aborts **before** modifying any file if any precondition is not met:

1. **Tailscale Serve NOT holding `TAILNET_IP:443`:**
   - If `tailscale serve` previously proxied `:443` (e.g. to `:8443`), `tailscaled` holds `TAILNET_IP:443` and prevents Nginx from binding `TAILNET_IP:443`.
   - Back up the current configuration (`tailscale serve status --json > /var/backups/tenorio-tailnet/tailscale-serve-before.json`) and disable port `443` (`tailscale serve --https=443 off`) before deploying.
2. **No wildcard `listen 80;` / `listen 443 ssl;` vhost conflicts:**
   - Pre-existing public Nginx vhosts must bind explicitly to the host's public IPv4/IPv6 (`listen <PUBLIC_IPV4>:80;` / `listen <PUBLIC_IPV4>:443 ssl;`) rather than wildcard `listen 80;` / `listen 443 ssl;`, so public vhosts and the `TAILNET_IP:443` vhost bind cleanly to disjoint sockets.
3. **CoreDNS binary and `coredns.service` unit installed:**
   - Install an official checksum-verified CoreDNS release binary (e.g. CoreDNS `v1.15.0` at `/usr/local/bin/coredns`) with dedicated `sysusers`/`tmpfiles` and an enabled `coredns.service` systemd unit reading `/etc/coredns/Corefile`.

> **Clone path note:** On the production VPS, the repository clone lives at `/opt/tenorio-projeto` (pass `--repo-dir /opt/tenorio-projeto` to `scripts/deploy-tailnet-admin.sh`).

## Deployment Steps (`scripts/deploy-tailnet-admin.sh`)

1. **Verified Backup (mandatory before touching VPS configs):**
   - `scripts/deploy-tailnet-admin.sh` archives `/etc/nginx`, `/etc/coredns/Corefile`, `infra/tailnet/`, `galeria.html`, and `git rev-parse HEAD` into `/var/backups/tenorio-tailnet/<UTC_TS>/tailnet-admin-backup-<UTC_TS>.tar.gz` (`0600`).
   - Computes and verifies `SHA256SUMS`, lists archive entries (`tar -tzf`), and test-restores into an isolated temporary directory before modifying any config.
   - Database backup verification (`pg_dump -Fc` + `pg_restore --list` + `sha256sum`) remains mandatory before any backend/DB update.

2. **TLS Certificate via DNS-01 Renewal:**
   - Provision/renew `tenorio.fot.br` + `www.tenorio.fot.br` certificate using ACME **DNS-01** challenge (no public HTTP-01 port 80 exposure needed for tailnet).
   - Confirm automated renewal timer reloads Nginx (`nginx -t && systemctl reload nginx`).

3. **Deploy Nginx + CoreDNS (Tailnet-Only Bind):**
   ```bash
   git -C /opt/tenorio-projeto pull --ff-only
   sudo /opt/tenorio-projeto/scripts/deploy-tailnet-admin.sh --repo-dir /opt/tenorio-projeto
   ```
   - Runs preflight checks first, creates and restore-tests the verified backup archive, renders `TAILNET_IP` (`100.64.0.0/10` validated), validates `nginx -t` and CoreDNS service health, and rolls back automatically from the verified backup archive if validation or pre-proof fails.

4. **Pre-Split-DNS Proof (`curl --resolve` before changing Tailscale DNS):**
   - Inside VPS/tailnet context (status lines only — never print cookies/tokens/secrets):
     - `curl -ksS -o /dev/null -D - --resolve tenorio.fot.br:443:<TAILNET_IP> https://tenorio.fot.br/admin/ | head -n 1` -> `200`
     - `curl -ksS -o /dev/null -D - --resolve tenorio.fot.br:443:<TAILNET_IP> https://tenorio.fot.br/admin/dashboard.css | head -n 1` -> `200`
     - `curl -ksS -o /dev/null -D - --resolve tenorio.fot.br:443:<TAILNET_IP> https://tenorio.fot.br/admin/dashboard.js | head -n 1` -> `200`
     - `curl -ksS -o /dev/null -D - --resolve tenorio.fot.br:443:<TAILNET_IP> https://tenorio.fot.br/api/v1/auth/me | head -n 1` -> `200` or `401`
     - `curl -ksS -o /dev/null -D - --resolve tenorio.fot.br:443:<TAILNET_IP> https://tenorio.fot.br/painel.html | head -n 1` -> `301` (`Location: /admin/`)
   - Outside tailnet (public internet):
     - `https://tenorio.fot.br/painel.html` -> `404`
     - `https://tenorio.fot.br/admin/` -> `404`
     - `https://tenorio.fot.br/assets/js/dashboard.js` -> `404`
     - `https://tenorio.fot.br/assets/css/dashboard.css` -> `404`
     - `https://tenorio.fot.br/galeria.html` -> `200`

5. **STOP — Tailscale Admin Split-DNS (Pedro manual exact-screen approval):**
   - In Tailscale Admin Console -> **DNS** -> **Nameservers** -> **Add nameserver** -> **Custom**:
     - **Restrict to domain:** `ON` -> **Domain:** `tenorio.fot.br`
     - **Nameserver:** `<TAILNET_IP>` (VPS Tailscale IPv4 from `tailscale ip -4`)
   - Caveats:
     - **DoH / Secure DNS:** Disable browser DoH override on admin devices so `tenorio.fot.br` uses Tailscale split-DNS.
     - **IPv6:** CoreDNS returns empty `NOERROR` for `AAAA` on `tenorio.fot.br` and `www.tenorio.fot.br` so dual-stack clients do not fall back to public IPv6.
     - **MagicDNS:** Keep MagicDNS enabled alongside the restricted nameserver.

## Post-Split-DNS Verification & Public Decommission

Once split-DNS is saved and `https://tenorio.fot.br/admin/` works from a tailnet device while remaining `404` on mobile data (outside tailnet):
1. Remove the `tenorio.fot.br/api/v1/*` route and deactivate the `tenorio-admin-proxy` Cloudflare Worker.
2. Remove the `api-admin.tenorio.fot.br` DNS record / tunnel ingress.
3. Delete/rotate the `ORIGIN_SECRET` binding so no public origin secret remains active.

## Rollback

1. In Tailscale Admin Console -> DNS, delete the `tenorio.fot.br` restricted nameserver.
2. On the VPS, remove the tailnet vhost and reload Nginx (or restore from `/var/backups/tenorio-tailnet/<UTC_TS>/tailnet-admin-backup-<UTC_TS>.tar.gz`):
   ```bash
   sudo rm -f /etc/nginx/sites-enabled/tenorio-tailnet-admin.conf /etc/nginx/sites-available/tenorio-tailnet-admin.conf
   sudo nginx -t && sudo systemctl reload nginx
   sudo systemctl stop coredns || true
   ```
3. Confirm `https://tenorio.fot.br/` and `https://tenorio.fot.br/galeria.html` continue serving `200` from GitHub Pages.
