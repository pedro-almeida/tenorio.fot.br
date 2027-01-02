<!--
[PT-BR]: Registro da validação local e isolada da sintaxe Nginx/Tailscale (issue #175, referência #132), sem reload ou alteração em produção.
[EN-GB]: Local isolated syntax validation record for Nginx/Tailscale configuration (issue #175, reference #132), with zero production reload or changes.
[AI-CTX]:
@llm-context: Validation record at docs/runbooks/nginx-tailscale-local-validation-175.md for issue #175 referencing issue #132.
@llm-invariant: Zero secrets, zero Tailscale hostnames, zero real production/private IPs (RFC 6598 / RFC 5737 / RFC 3849 synthetic placeholders only); issue #132 remains untouched.
@llm-security: Documents exact local validation commands, environment, passing static/structural/preflight checks, and the explicit blocker preventing execution of the real `nginx -t` binary in this sandbox.
-->

# Local Nginx / Tailscale Syntax Validation (`#175` / `#132`)

**Issue:** `#175` — `chore(nginx): validar sintaxe local do nginx/Tailscale da #132 sem reload em produção`
**Reference:** `#132` — `infra(nginx): persistir o nginx no deploy (borda pública mínima)` (not modified or closed by this change)
**Scope:** Local, isolated validation only. No production access, no `nginx` reload/restart, no DNS/deploy/ACL/gate changes, and PR `#186` untouched.

## 1. Environment

- **OS:** Ubuntu 24.04.5 LTS (`x86_64`)
- **Node.js:** `v22.23.5`
- **Bash:** `GNU bash, version 5.2.21(1)-release`
- **`nginx` binary:** **Not installed** (`which nginx`, `/usr/sbin/nginx`, `/sbin/nginx`, and `/var/cache/apt/archives/nginx*` absent; `docker images` empty)
- **Apt archive access:** **Blocked in sandbox** (`sudo -n DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends nginx-core` exited `100`: `Temporary failure resolving 'us-central1.gce.archive.ubuntu.com'`)

## 2. Validated Files (Unmodified)

- [`infra/tailnet/nginx-tenorio-tailnet.conf.template`](../../infra/tailnet/nginx-tenorio-tailnet.conf.template)
- [`infra/nginx/public-edge-minimal.conf.template`](../../infra/nginx/public-edge-minimal.conf.template)
- [`scripts/deploy-tailnet-admin.sh`](../../scripts/deploy-tailnet-admin.sh)
- [`docs/runbooks/nginx-public-edge-persist.md`](nginx-public-edge-persist.md)
- [`docs/admin-tailnet.md`](../admin-tailnet.md)

## 3. Commands Executed and Results

| Command | Result | Key Output |
| :--- | :--- | :--- |
| `node scripts/test-nginx-public-edge.mjs` | **PASS** (`exit 0`) | Mozok headers, zero secrets, 9 gates `false`, placeholders preserved, rollback/`nginx -t`/200/404/grep-0 verified |
| `node scripts/test-admin-tailnet.mjs` | **PASS** (`exit 0`) | 38 public files scanned, `/admin/` `alias` regression blocked, 6 isolated VPS preflight cases verified, host guard + mobile/doc invariants checked |
| `node scripts/check-consent.mjs` | **PASS** (`exit 0`) | Consent, Mozok headers, security invariants, and a11y checks passed |
| `bash -n scripts/deploy-tailnet-admin.sh` | **PASS** (`exit 0`) | Shell syntax valid |
| `bash scripts/deploy-tailnet-admin.sh --dry-run --tailnet-ip 100.64.0.42 --repo-dir /opt/tenorio-projeto` | **PASS** (`exit 0`) | Preflight 1/3–3/3, backup/SHA256SUMS, render, `nginx -t` gate, `curl --resolve`, stop step, and rollback output verified using RFC 6598 synthetic IP `100.64.0.42` |
| Isolated Node.js structural syntax check (rendered templates using RFC 6598 `100.64.0.42`, RFC 5737 `198.51.100.10`, RFC 3849 `2001:db8::10`, and `/tmp/synthetic-*` paths) | **PASS** (`exit 0`) | `nginx-tenorio-tailnet.conf.template`: `blocks=9, statements=51, final_depth=0`, unresolved placeholders: `none`; `public-edge-minimal.conf.template`: `blocks=26, statements=22, final_depth=0`, unresolved placeholders: `none` |
| `sudo -n apt-get update -qq && sudo -n DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends nginx-core && nginx -v` | **BLOCKED** (`exit 100`) | `Temporary failure resolving 'us-central1.gce.archive.ubuntu.com'` — real `nginx -t` binary unavailable in this sandbox |

## 4. Non-Blocking Observations (No Template Changes Made)

- **`listen ... ssl http2;`:** Valid syntax on Nginx `1.18`–`1.24`. On Nginx `>= 1.25.1`, `http2` as a `listen` parameter emits a deprecation warning (still accepted); switching to `http2 on;` can be considered later if the target VPS upgrades past `1.24`.
- **`add_header` inheritance in `nginx-tenorio-tailnet.conf.template`:** Locations `= /painel`, `= /painel.html`, `= /admin`, and `= /health` declare location-level `add_header` directives, which suppress server-level `Referrer-Policy` (and `X-Content-Type-Options` on the three `301` redirects). This is a minor hardening note, not a syntax error.

## 5. Remaining Blocker, Retry Log & Next Step

- **Blocker:** Real `nginx -t -c <rendered-isolated-conf>` could **not** run inside this network-restricted VM because `nginx` is not preinstalled and `apt-get` cannot resolve any external package repository host. No system DNS, apt repo, or sandbox restriction was modified or bypassed.
- **Retry verification executed (same session, isolated VM):**
  - `find / -xdev -name nginx -type f -executable 2>/dev/null`: **0 matches**
  - `ls -la /var/cache/apt/archives/*nginx*`: **no cached nginx `.deb`**
  - `docker images`: **empty** (no local images)
  - 3 retries of `sudo -n apt-get update -o Acquire::Retries=1 -qq && sudo -n DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends -o Acquire::Retries=1 nginx-core` with 5s sleep between attempts:
    1. `2027-01-02T09:17:32Z` — **FAIL** (`Temporary failure resolving` on `download.docker.com`, `ppa.launchpadcontent.net`, and `us-central1.gce.archive.ubuntu.com`; `E: Unable to fetch some archives`)
    2. `2027-01-02T09:17:41Z` — **FAIL** (same `Temporary failure resolving` errors across all 9 packages including `nginx_1.24.0-2ubuntu7.19_amd64.deb` and `nginx-core_1.24.0-2ubuntu7.19_all.deb`)
    3. `2027-01-02T09:17:50Z` — **FAIL** (same `Temporary failure resolving` errors across all 9 packages)
  - (Initial attempt earlier in the same session exited `100` with the identical error.)
- **Required outside this sandbox (single next step):** Run real `nginx -t` against isolated, rendered copies of both templates (using synthetic IPs and self-signed test certificates inside a temporary directory, without touching `/etc/nginx` or reloading any service) on a host or CI runner that already has `nginx` available.

## 6. Untouched Boundaries

- Production server: **not accessed, not reloaded, not restarted, not modified.**
- Issue `#132`: **not modified or closed.**
- PR `#186` (`feat/issue-183-resend-mailflow`): **not edited, commented, closed, merged, or reused.**
- DNS (system and repo), deploy pipelines, safety gates (all `false`), Tailscale ACLs, and public exposure: **unchanged.**
