<!--
[PT-BR]: Runbook de persistência do snippet sanitizado Nginx (borda pública mínima api-admin/site) no deploy, com backup, rollback, nginx -t, reload condicional e verificações futuras sem segredos.
[EN-GB]: Runbook for persisting the sanitized minimal public-edge Nginx snippet (api-admin/site) across deploys, covering backup, rollback, nginx -t, conditional reload, and secret-free post-deploy verification checks.
[AI-CTX]:
@llm-context: Operational runbook at docs/runbooks/nginx-public-edge-persist.md paired with infra/nginx/public-edge-minimal.conf.template (issue #132).
@llm-invariant: Zero real hosts, IPs, paths, tokens, or secrets; all feature flags and webhook gates remain false; final endpoint stays blocked until live config validation is completed.
@llm-security: Requires verified backup + SHA-256 checksums before changes, idempotent install, mandatory `nginx -t` gate before `systemctl reload nginx`, explicit rollback, and secret-free log grep checks returning 0 matches.
-->

# Runbook: Persist Minimal Public-Edge Nginx Config (`api-admin` / `site`)

**Issue:** `#132` — `infra(nginx): persistir o nginx no deploy (borda pública mínima)`
**Template:** [`infra/nginx/public-edge-minimal.conf.template`](../../infra/nginx/public-edge-minimal.conf.template)
**Guard test:** [`scripts/test-nginx-public-edge.mjs`](../../scripts/test-nginx-public-edge.mjs)

> [!IMPORTANT]
> **Status:** **PENDING LIVE CONFIG VALIDATION.** This runbook and template do **not** contain real production hosts, IPs, filesystem paths, credentials, or secrets. Enabling the final webhook endpoint remains **blocked** until the live Nginx configuration is inspected and validated.

## 1. Non-Negotiable Safety Gates (Keep `false`)

All external and webhook gates must remain `false` in `.env` / `/etc/tenorio-projeto.env` during persistence work:

- `AUTENTIQUE_WEBHOOK_TEST_ENABLED=false`
- `AUTENTIQUE_ENABLED=false`
- `BOOKING_PUBLIC_ENABLED=false`
- `INFINITEPAY_ENABLED=false`
- `INFINITEPAY_TEST_LINK_ENABLED=false`
- `WHATSAPP_LIVE_SEND_ENABLED=false`
- `DELIVERY_EMAIL_ENABLED=false`
- `POSTPONE_AUTO_PUBLISH=false`
- `EXPIRATION_SWEEP_ENABLED=false`

Do **not** uncomment the `location ^~ /api/booking/webhooks/autentique-test/` block in the template until live config validation is signed off and Pedro explicitly approves enabling that gate.

## 2. Placeholders Requiring Live Config Validation

Never invent live values. Fill every placeholder exclusively from the validated live VPS Nginx configuration before applying changes:

| Placeholder | Source / Meaning | Live Status |
| :--- | :--- | :--- |
| `<PUBLIC_IPV4>` | Public IPv4 socket bound by the live edge (avoid wildcard `0.0.0.0` / `*`) | `PENDING LIVE CONFIG VALIDATION` |
| `<PUBLIC_IPV6>` | Public IPv6 socket bound by the live edge (omit line if IPv4-only) | `PENDING LIVE CONFIG VALIDATION` |
| `<PUBLIC_SITE_HOST>` | Public site hostname(s) (`server_name` for static site) | `PENDING LIVE CONFIG VALIDATION` |
| `<API_ADMIN_HOST>` | Minimal public edge hostname (`server_name` for `api-admin`) | `PENDING LIVE CONFIG VALIDATION` |
| `<TLS_CERT_PATH>` | Existing fullchain TLS certificate PEM path | `PENDING LIVE CONFIG VALIDATION` |
| `<TLS_KEY_PATH>` | Existing TLS private key PEM path | `PENDING LIVE CONFIG VALIDATION` |
| `<SITE_WEB_ROOT>` | Static document root serving the public site | `PENDING LIVE CONFIG VALIDATION` |
| `<BACKEND_BIND_ADDR>` | Loopback backend bind address (verify against live unit/config; commented out while endpoint is disabled) | `PENDING LIVE CONFIG VALIDATION` |
| `<NGINX_BACKUP_ROOT>` | Root directory for timestamped Nginx backups (e.g., repo convention `/var/backups/...`) | `PENDING LIVE CONFIG VALIDATION` |
| `<NGINX_TARGET_CONF>` | Target file under `/etc/nginx/sites-available/` (or included snippet dir) | `PENDING LIVE CONFIG VALIDATION` |
| `<NGINX_ENABLED_LINK>` | Symlink path under `/etc/nginx/sites-enabled/` | `PENDING LIVE CONFIG VALIDATION` |
| `<FICTIONAL_PATH>` | Non-existent path used only to verify `404` fail-closed behavior | Defined at check time |

## 3. Why Deploy Must Persist This Snippet

Deploy scripts that rewrite Nginx vhosts (for example, [`scripts/deploy-admin.sh`](../../scripts/deploy-admin.sh) writing `tenorio-admin-origin.conf` or [`scripts/deploy-tailnet-admin.sh`](../../scripts/deploy-tailnet-admin.sh) managing `tenorio-tailnet-admin.conf`) must **not** delete or overwrite the minimal public-edge vhost file.

Persist it using a **dedicated filename** (`<NGINX_TARGET_CONF>`) managed independently with:

1. Timestamped backup + `SHA256SUMS` before any write.
2. Idempotent install/update from the versioned template after substituting validated live placeholders.
3. Mandatory `nginx -t` check **before** any reload.
4. `systemctl reload nginx` executed **only** if `nginx -t` succeeds (`exit 0`).

## 4. Future VPS Execution Procedure (Do Not Run in Cloud)

> [!CAUTION]
> Do **not** run these commands from cloud agents or CI. Execute on the VPS only after Pedro approves the live maintenance window and all placeholders above are validated.

### 4.1 Backup Existing Nginx State (Mandatory First Step)

```bash
TS="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP_DIR="<NGINX_BACKUP_ROOT>/nginx-public-edge-${TS}"
sudo install -d -m 0700 "${BACKUP_DIR}"
sudo cp -a /etc/nginx "${BACKUP_DIR}/etc-nginx"
(cd "${BACKUP_DIR}" && sudo find etc-nginx -type f -print0 | sort -z | sudo xargs -0 sha256sum | sudo tee SHA256SUMS >/dev/null && sudo sha256sum -c SHA256SUMS)
sudo chmod 0600 "${BACKUP_DIR}/SHA256SUMS"
```

Abort immediately if any backup or checksum verification command fails.

### 4.2 Idempotent Install / Update From Versioned Template

Render placeholders into a temporary file (never commit the rendered live file to git), confirm no `<...>` placeholder remains, install with strict permissions (`0644`), and link atomically:

```bash
RENDERED="$(mktemp)"
trap 'rm -f "${RENDERED}"' EXIT

# Replace placeholders from validated live values (never store secrets in git or shell history)
# Write the rendered config to "${RENDERED}" and verify zero unresolved placeholders:
if grep -qE '<[A-Z0-9_]+>' "${RENDERED}"; then
  echo "ERROR: unresolved placeholder(s) remain in rendered Nginx config; aborting." >&2
  exit 1
fi

# Idempotent install (only replaces content cleanly; preserves no stray backup files inside sites-enabled/)
sudo install -m 0644 "${RENDERED}" "<NGINX_TARGET_CONF>"
sudo ln -sfn "<NGINX_TARGET_CONF>" "<NGINX_ENABLED_LINK>"
```

### 4.3 Test Before Reload (`nginx -t` Gate)

Never reload Nginx without a passing syntax and config test:

```bash
if sudo nginx -t; then
  sudo systemctl reload nginx
  echo "OK: nginx -t passed and nginx reloaded."
else
  echo "ERROR: nginx -t failed; reload skipped. Proceed to Rollback (Section 5)." >&2
  exit 1
fi
```

## 5. Rollback Procedure

If `nginx -t` fails, `reload` fails, or any verification check in Section 6 fails, restore the backup taken in Section 4.1 and reload **only** after `nginx -t` passes:

```bash
# Point BACKUP_DIR to the timestamped directory created in Section 4.1
BACKUP_DIR="<NGINX_BACKUP_ROOT>/nginx-public-edge-<UTC_TS>"

if [ -f "${BACKUP_DIR}/etc-nginx/sites-available/$(basename "<NGINX_TARGET_CONF>")" ]; then
  sudo cp -a "${BACKUP_DIR}/etc-nginx/sites-available/$(basename "<NGINX_TARGET_CONF>")" "<NGINX_TARGET_CONF>"
  sudo ln -sfn "<NGINX_TARGET_CONF>" "<NGINX_ENABLED_LINK>"
else
  sudo rm -f "<NGINX_ENABLED_LINK>" "<NGINX_TARGET_CONF>"
fi

sudo nginx -t && sudo systemctl reload nginx
```

After rollback, re-verify the public site returns `200` (Section 6.1).

## 6. Future Post-Deploy Verification Checks (Not Executed in Cloud)

### 6.1 Public Site Returns `200`

```bash
SITE_CODE="$(curl -sS -o /dev/null -w '%{http_code}' "https://<PUBLIC_SITE_HOST>/")"
echo "site=${SITE_CODE}"
# Expected: site=200
```

### 6.2 Fictional Path and Denied Routes Return `404`

```bash
for path in "/<FICTIONAL_PATH>" "/admin/" "/painel.html" "/infra/" "/api/v1/admin/" "/api/v1/admin/vault/"; do
  code="$(curl -sS -o /dev/null -w '%{http_code}' "https://<API_ADMIN_HOST>${path}")"
  echo "api_admin ${path} -> ${code}"
done
# Expected: every path returns 404
```

### 6.3 Logs Contain `0` Sensitive Occurrences

Inspect recent Nginx access/error logs using **pattern classes only** (never pass real secrets or tokens on the command line):

```bash
SENSITIVE_RE='(autentique-test|X-Tenorio-Origin-Secret|Authorization:|Cookie:|Set-Cookie:|Bearer |tskey-|ghp_|sk-)'
COUNT="$(sudo grep -cE "${SENSITIVE_RE}" /var/log/nginx/access.log /var/log/nginx/error.log 2>/dev/null | awk -F: '{s+=$NF} END {print s+0}')"
echo "sensitive_log_hits=${COUNT}"
# Expected: sensitive_log_hits=0
```

> [!NOTE]
> Use `grep -cE` (counts only) so no sensitive line is ever echoed to terminal output or chat logs. If `sensitive_log_hits` is non-zero, rotate any potentially exposed credential immediately without printing its value, investigate log configuration (`access_log off;` on secret-bearing routes), and verify `0` hits after remediation.

## 7. Pending Live Validation Checklist (Blocks Final Endpoint)

- [ ] Inspect live `/etc/nginx/sites-enabled/` and `/etc/nginx/conf.d/` for existing wildcard `listen 80;` / `listen 443;` directives.
- [ ] Confirm live `<PUBLIC_IPV4>`, optional `<PUBLIC_IPV6>`, `<PUBLIC_SITE_HOST>`, `<API_ADMIN_HOST>`, `<TLS_CERT_PATH>`, `<TLS_KEY_PATH>`, and `<SITE_WEB_ROOT>`.
- [ ] Confirm no deploy script deletes or overwrites `<NGINX_TARGET_CONF>` / `<NGINX_ENABLED_LINK>`.
- [ ] Verify backup + `SHA256SUMS` + rollback on the live host.
- [ ] Execute `nginx -t` and conditional `systemctl reload nginx`.
- [ ] Verify site `200`, fictional/denied paths `404`, and `sensitive_log_hits=0`.
- [ ] Keep all safety gates `false` until Pedro explicitly approves the next issue/slice for the final endpoint.
