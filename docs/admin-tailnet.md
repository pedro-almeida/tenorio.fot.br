<!--
[PT-BR]: Runbook para operar tenorio.fot.br/admin exclusivamente dentro da tailnet (offline fora dela).
[EN-GB]: Runbook for operating tenorio.fot.br/admin exclusively inside the tailnet (offline outside it).
[AI-CTX]:
@llm-context: Operational runbook at docs/admin-tailnet.md paired with infra/tailnet/ templates.
@llm-invariant: Zero real IPs, zero Tailscale hostnames, zero secrets; production changes require Pedro approval.
@llm-security: Enforces verified backup before changes, DNS-01 cert renewal, split-DNS exact-screen approval, and decommissioning of public api-admin/Worker/origin secret only after tailnet proof.
-->

# Admin Tailnet-Only Runbook (`tenorio.fot.br/admin`)

## Status

- **PR artifacts only — production HOLD.**
- Do **not** change DNS, Tailscale admin settings, Cloudflare Workers, or live Nginx configs until Pedro reviews and approves.
- Public GitHub Pages no longer ships `admin/index.html`, so `https://tenorio.fot.br/admin/` returns `404` outside the tailnet.

## Architecture

- **Outside tailnet (public internet):**
  - `tenorio.fot.br` serves the static public site via GitHub Pages.
  - `tenorio.fot.br/admin/` returns `404`.
  - Any public API endpoint is **webhook-only** and MUST deny `/admin/`, `/painel.html`, `/api/v1/admin/`, and `/api/v1/admin/vault/`.
- **Inside tailnet (split-DNS):**
  - CoreDNS ([`infra/tailnet/Corefile.template`](../infra/tailnet/Corefile.template)) bound only to `TAILNET_IP:53` resolves `tenorio.fot.br` and `www.tenorio.fot.br` to `TAILNET_IP`.
  - Nginx ([`infra/tailnet/nginx-tenorio-tailnet.conf.template`](../infra/tailnet/nginx-tenorio-tailnet.conf.template)) bound only to `TAILNET_IP:443` serves `/admin/` -> `painel.html` and proxies `/api/` to `127.0.0.1:8091` with `Cache-Control: no-store`, `X-Robots-Tag: noindex, nofollow, noarchive`, and preserved auth/CSRF headers.

## Pre-Production Checklist

1. **Verified Backup (mandatory before any production change):**
   - Run a fresh database and config backup.
   - Verify integrity with `pg_restore --list` and `sha256sum`.
   - Confirm off-box backup copy exists and is readable.

2. **TLS Certificate via DNS-01 Renewal:**
   - Provision/renew `tenorio.fot.br` wildcard or apex+`www` certificate using ACME **DNS-01** challenge (no public HTTP-01 port 80 exposure needed for tailnet).
   - Confirm automated renewal timer is active and reloads Nginx (`nginx -t && systemctl reload nginx`).

3. **Tailnet Deployment of Templates:**
   - Replace `TAILNET_IP` placeholder in both templates with the host's private Tailscale IPv4 address (never commit real IPs).
   - Confirm listeners are bound strictly to `TAILNET_IP:443`, `TAILNET_IP:53`, and `127.0.0.1:8091` (never `0.0.0.0` or `[::]`).
   - Run `nginx -t` before reloading.

4. **Tailscale Admin Split-DNS (requires Pedro exact-screen approval):**
   - In Tailscale Admin Console -> DNS -> Nameservers -> Add Restricted Nameserver:
     - Domain: `tenorio.fot.br`
     - Nameserver IP: `TAILNET_IP`
   - Pause and obtain **Pedro's exact-screen approval** before clicking Save.
   - Caveats: disable browser DoH/Secure DNS override for `tenorio.fot.br` on admin devices; keep empty AAAA response in CoreDNS to prevent public IPv6 fallback; keep MagicDNS enabled.

## Verification Tests (Inside & Outside Tailnet)

- **Inside tailnet:**
  - `nslookup tenorio.fot.br` resolves to `TAILNET_IP`.
  - `curl -I https://tenorio.fot.br/admin/` returns `200` with `Cache-Control: no-store` and `X-Robots-Tag: noindex, nofollow, noarchive`.
  - Login, CSRF (`X-Requested-With`), and `/api/v1/admin/vault/status` work normally.
- **Outside tailnet (mobile data / non-tailnet host):**
  - `curl -I https://tenorio.fot.br/admin/` returns `404`.
  - `curl -I https://tenorio.fot.br/` returns `200` (public site unaffected).
  - Any public webhook API endpoint returns `404` for `/api/v1/admin/` and `/api/v1/admin/vault/`.

## Decommission Public Admin Path (ONLY after tailnet proof)

Once inside/outside tests pass:
1. Remove the `tenorio.fot.br/api/v1/*` route and deactivate the `tenorio-admin-proxy` Cloudflare Worker.
2. Remove the `api-admin.tenorio.fot.br` DNS record / tunnel ingress.
3. Delete/rotate the `ORIGIN_SECRET` binding so no stale public origin secret remains active.

## Rollback

1. In Tailscale Admin Console, remove the `tenorio.fot.br` restricted nameserver.
2. Stop/disable the tailnet CoreDNS instance and remove the `nginx-tenorio-tailnet.conf` vhost (`nginx -t && systemctl reload nginx`).
3. Verify public `tenorio.fot.br` continues serving normally from GitHub Pages.
4. Restore database/config from the pre-production verified backup if any runtime state changed.
