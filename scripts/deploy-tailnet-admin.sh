#!/usr/bin/env bash
# [PT-BR]: Script auditável de pré-checagem, backup verificado, deploy tailnet-only (Nginx + CoreDNS), rollback automático e pré-prova curl --resolve para tenorio.fot.br/admin.
# [EN-GB]: Auditable preflight, verified backup, tailnet-only deploy (Nginx + CoreDNS), automatic rollback, and pre-split-DNS curl --resolve proof script for tenorio.fot.br/admin.
# [AI-CTX]:
# @llm-context: Tailnet deploy script at scripts/deploy-tailnet-admin.sh paired with infra/tailnet/ templates and docs/admin-tailnet.md.
# @llm-invariant: Supports --dry-run and --preflight-only, idempotent execution, never prints cookies/tokens/secrets, fails closed on preflight (Tailscale Serve :443, wildcard Nginx listen 80/443, missing CoreDNS binary/unit), archives+checksums+restore-tests backup before touching configs, rolls back automatically if validation or proof fails.
# @llm-security: Binds strictly to TAILNET_IP:443 and TAILNET_IP:53; keeps galeria.html public; reports HTTP status lines only.

set -euo pipefail

REPO_DIR="${REPO_DIR:-/opt/tenorio/tenorio.fot.br}"
BACKEND_ADDR="${BACKEND_ADDR:-127.0.0.1:8091}"
BACKUP_ROOT="${BACKUP_ROOT:-/var/backups/tenorio-tailnet}"
NGINX_SITES_AVAILABLE="${NGINX_SITES_AVAILABLE:-/etc/nginx/sites-available}"
NGINX_SITES_ENABLED="${NGINX_SITES_ENABLED:-/etc/nginx/sites-enabled}"
NGINX_CONF_D="${NGINX_CONF_D:-/etc/nginx/conf.d}"
NGINX_VHOST_NAME="${NGINX_VHOST_NAME:-tenorio-tailnet-admin.conf}"
COREDNS_BIN="${COREDNS_BIN:-}"
COREDNS_CONF_PATH="${COREDNS_CONF_PATH:-/etc/coredns/Corefile}"
COREDNS_SERVICE="${COREDNS_SERVICE:-coredns}"
SYSTEMD_UNIT_PATHS="${SYSTEMD_UNIT_PATHS:-/etc/systemd/system:/lib/systemd/system:/usr/lib/systemd/system}"
TAILSCALE_BIN="${TAILSCALE_BIN:-tailscale}"
SS_BIN="${SS_BIN:-ss}"
TLS_CERT_PATH="${TLS_CERT_PATH:-/etc/letsencrypt/live/tenorio.fot.br/fullchain.pem}"
TLS_KEY_PATH="${TLS_KEY_PATH:-/etc/letsencrypt/live/tenorio.fot.br/privkey.pem}"
TAILNET_IP="${TAILNET_IP:-}"
DRY_RUN=false
PREFLIGHT_ONLY=false

usage() {
  cat <<'EOF'
Usage: scripts/deploy-tailnet-admin.sh [--tailnet-ip <100.x.y.z>] [--repo-dir <path>] [options]

Options:
  --tailnet-ip <ip>        Tailscale IPv4 in 100.64.0.0/10 (auto-detected via `tailscale ip -4` if omitted)
  --repo-dir <path>        Local tenorio.fot.br clone (e.g. /opt/tenorio-projeto on VPS)
  --tls-cert <path>        TLS fullchain PEM path (default: /etc/letsencrypt/live/tenorio.fot.br/fullchain.pem)
  --tls-key <path>         TLS privkey PEM path (default: /etc/letsencrypt/live/tenorio.fot.br/privkey.pem)
  --coredns-conf <path>    CoreDNS Corefile path (default: /etc/coredns/Corefile)
  --backup-root <path>     Backup root directory (default: /var/backups/tenorio-tailnet)
  --preflight-only         Run non-destructive preflight checks only and exit
  --dry-run                Print planned actions without modifying the VPS
  -h, --help               Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --tailnet-ip) TAILNET_IP="${2:-}"; shift 2 ;;
    --repo-dir) REPO_DIR="${2:-}"; shift 2 ;;
    --tls-cert) TLS_CERT_PATH="${2:-}"; shift 2 ;;
    --tls-key) TLS_KEY_PATH="${2:-}"; shift 2 ;;
    --coredns-conf) COREDNS_CONF_PATH="${2:-}"; shift 2 ;;
    --backup-root) BACKUP_ROOT="${2:-}"; shift 2 ;;
    --preflight-only) PREFLIGHT_ONLY=true; shift ;;
    --dry-run) DRY_RUN=true; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "ERROR: unknown argument: $1" >&2; usage; exit 2 ;;
  esac
done

log() {
  printf '[deploy-tailnet-admin] %s\n' "$*"
}

die() {
  printf '[deploy-tailnet-admin] ERROR: %s\n' "$*" >&2
  exit 1
}

validate_tailnet_ip() {
  local ip="$1"
  if [[ ! "$ip" =~ ^([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})\.([0-9]{1,3})$ ]]; then
    die "Invalid IPv4 format for TAILNET_IP: $ip"
  fi
  local a="${BASH_REMATCH[1]}" b="${BASH_REMATCH[2]}" c="${BASH_REMATCH[3]}" d="${BASH_REMATCH[4]}"
  if (( a != 100 || b < 64 || b > 127 || c > 255 || d > 255 )); then
    die "Refusing non-Tailscale IP ($ip); must belong to CGNAT 100.64.0.0/10."
  fi
}

# Preflight checks (fail closed BEFORE any backup or config write)
run_preflight_checks() {
  log "Preflight: verifying Tailscale Serve :443, Nginx wildcard listeners, and CoreDNS installation"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] Preflight 1/3: verify Tailscale Serve / non-nginx process is NOT holding %s:443\n' "$TAILNET_IP"
    printf '[dry-run] Preflight 2/3: verify no enabled Nginx vhost in %s or %s uses wildcard listen 80/443\n' "$NGINX_SITES_ENABLED" "$NGINX_CONF_D"
    printf '[dry-run] Preflight 3/3: verify coredns binary and %s.service systemd unit exist\n' "$COREDNS_SERVICE"
    return 0
  fi

  # (a) Check if Tailscale Serve or any non-nginx process holds TAILNET_IP:443
  if command -v "$TAILSCALE_BIN" >/dev/null 2>&1; then
    local ts_serve_json=""
    ts_serve_json="$("$TAILSCALE_BIN" serve status --json 2>/dev/null || true)"
    if [[ -n "$ts_serve_json" ]] && grep -qE '"TCP"[[:space:]]*:[[:space:]]*\{[^}]*"443"|":443"[[:space:]]*:' <<<"$ts_serve_json"; then
      die "Preflight failed: Tailscale Serve is configured on port 443 (${TAILNET_IP}:443). Back up 'tailscale serve status --json' and disable it with 'tailscale serve --https=443 off' so Nginx can bind ${TAILNET_IP}:443."
    fi
  fi

  if command -v "$SS_BIN" >/dev/null 2>&1; then
    local holder=""
    holder="$("$SS_BIN" -H -tlnp 2>/dev/null | awk -v addr="${TAILNET_IP}:443" '$4 == addr { print $0 }' || true)"
    if [[ -n "$holder" ]] && ! grep -q '"nginx"' <<<"$holder"; then
      die "Preflight failed: ${TAILNET_IP}:443 is already held by a non-nginx listener (${holder}). If Tailscale Serve is active, back up its JSON and run 'tailscale serve --https=443 off'."
    fi
  fi

  # (b) Check enabled Nginx configs for wildcard `listen 80` / `listen 443` conflicting with specific-IP bindings
  local wildcard_hits=()
  local conf_file
  shopt -s nullglob
  for conf_file in "${NGINX_SITES_ENABLED}"/* "${NGINX_CONF_D}"/*.conf; do
    [[ -f "$conf_file" ]] || continue
    [[ "$(basename "$conf_file")" == "$NGINX_VHOST_NAME" ]] && continue
    if sed 's/#.*$//' "$conf_file" | grep -Eq '^[[:space:]]*listen[[:space:]]+((0\.0\.0\.0|\*|\[::\]):)?(80|443)([[:space:];])'; then
      wildcard_hits+=("$conf_file")
    fi
  done
  shopt -u nullglob

  if (( ${#wildcard_hits[@]} > 0 )); then
    die "Preflight failed: wildcard listen 80/443 detected in enabled Nginx config(s): ${wildcard_hits[*]}. Rebind public vhosts to explicit public IPv4/IPv6 addresses before binding ${TAILNET_IP}:443."
  fi

  # (c) Check CoreDNS binary + systemd unit presence
  local resolved_coredns=""
  if [[ -n "$COREDNS_BIN" ]]; then
    [[ -x "$COREDNS_BIN" ]] && resolved_coredns="$COREDNS_BIN"
  elif command -v coredns >/dev/null 2>&1; then
    resolved_coredns="$(command -v coredns)"
  elif [[ -x /usr/local/bin/coredns ]]; then
    resolved_coredns="/usr/local/bin/coredns"
  fi

  if [[ -z "$resolved_coredns" ]]; then
    die "Preflight failed: CoreDNS binary not found. Install a checksum-verified official CoreDNS binary (e.g. /usr/local/bin/coredns) and enable ${COREDNS_SERVICE}.service first."
  fi

  local unit_found=false
  local unit_dir
  IFS=':' read -r -a _unit_dirs <<<"$SYSTEMD_UNIT_PATHS"
  for unit_dir in "${_unit_dirs[@]}"; do
    if [[ -n "$unit_dir" && -f "${unit_dir}/${COREDNS_SERVICE}.service" ]]; then
      unit_found=true
      break
    fi
  done
  if [[ "$unit_found" == false ]] && command -v systemctl >/dev/null 2>&1; then
    if systemctl cat "${COREDNS_SERVICE}.service" >/dev/null 2>&1; then
      unit_found=true
    fi
  fi
  if [[ "$unit_found" == false ]]; then
    die "Preflight failed: systemd unit ${COREDNS_SERVICE}.service not found in ${SYSTEMD_UNIT_PATHS}. Create and enable ${COREDNS_SERVICE}.service before running deploy."
  fi

  log "Preflight checks passed."
}

if [[ "$DRY_RUN" == false && "$PREFLIGHT_ONLY" == false ]]; then
  [[ $EUID -eq 0 ]] || die "Run as root (or via sudo) on the VPS."
fi

if [[ "$DRY_RUN" == false ]]; then
  if [[ -z "$TAILNET_IP" ]]; then
    command -v "$TAILSCALE_BIN" >/dev/null 2>&1 || die "--tailnet-ip not provided and tailscale CLI not found."
    TAILNET_IP="$("$TAILSCALE_BIN" ip -4 | head -n 1 | tr -d '[:space:]')"
  fi
  validate_tailnet_ip "$TAILNET_IP"
  if [[ "$PREFLIGHT_ONLY" == true ]]; then
    run_preflight_checks
    exit 0
  fi
  [[ -d "$REPO_DIR/infra/tailnet/admin" ]] || die "Missing $REPO_DIR/infra/tailnet/admin (pull latest main first; pass --repo-dir if cloned elsewhere, e.g. --repo-dir /opt/tenorio-projeto)."
  [[ -f "$TLS_CERT_PATH" ]] || die "TLS cert not found at $TLS_CERT_PATH"
  [[ -f "$TLS_KEY_PATH" ]] || die "TLS key not found at $TLS_KEY_PATH"
else
  TAILNET_IP="${TAILNET_IP:-100.64.0.1}"
  validate_tailnet_ip "$TAILNET_IP"
  if [[ "$PREFLIGHT_ONLY" == true ]]; then
    run_preflight_checks
    exit 0
  fi
fi

TS="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP_DIR="${BACKUP_ROOT}/${TS}"
ARCHIVE_PATH="${BACKUP_DIR}/tailnet-admin-backup-${TS}.tar.gz"
SUMS_PATH="${BACKUP_DIR}/SHA256SUMS"

# 1. Verified backup archive + SHA-256 + listing & restore-test verification
perform_backup() {
  log "Step 1/4: Creating verified backup archive at $ARCHIVE_PATH"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] install -d -m 0700 %s\n' "$BACKUP_DIR"
    printf '[dry-run] tar -czf %s /etc/nginx %s %s (existing paths)\n' "$ARCHIVE_PATH" "$COREDNS_CONF_PATH" "$REPO_DIR/infra/tailnet"
    printf '[dry-run] sha256sum %s > %s && sha256sum -c %s\n' "$ARCHIVE_PATH" "$SUMS_PATH" "$SUMS_PATH"
    printf '[dry-run] tar -tzf %s > %s/archive.manifest && tar -xzf %s -C <mktemp-dir>\n' "$ARCHIVE_PATH" "$BACKUP_DIR" "$ARCHIVE_PATH"
    return 0
  fi

  install -d -m 0700 "$BACKUP_DIR"
  local stage_dir="${BACKUP_DIR}/stage"
  install -d -m 0700 "${stage_dir}/nginx" "${stage_dir}/coredns" "${stage_dir}/site"

  [[ -d /etc/nginx ]] && cp -a /etc/nginx/. "${stage_dir}/nginx/"
  [[ -f "$COREDNS_CONF_PATH" ]] && cp -a "$COREDNS_CONF_PATH" "${stage_dir}/coredns/"
  [[ -d "$REPO_DIR/infra/tailnet" ]] && cp -a "$REPO_DIR/infra/tailnet" "${stage_dir}/site/"
  [[ -f "$REPO_DIR/galeria.html" ]] && cp -a "$REPO_DIR/galeria.html" "${stage_dir}/site/"
  git -C "$REPO_DIR" rev-parse HEAD > "${stage_dir}/site/git_head.txt"

  tar -C "$stage_dir" -czf "$ARCHIVE_PATH" .
  rm -rf "$stage_dir"
  chmod 0600 "$ARCHIVE_PATH"

  (cd "$BACKUP_DIR" && sha256sum "$(basename "$ARCHIVE_PATH")" > SHA256SUMS && sha256sum -c SHA256SUMS)
  chmod 0600 "$SUMS_PATH"

  # Verify archive by listing AND test-extracting into an isolated temp directory
  tar -tzf "$ARCHIVE_PATH" > "${BACKUP_DIR}/archive.manifest"
  [[ -s "${BACKUP_DIR}/archive.manifest" ]] || die "Backup archive manifest is empty."
  local verify_tmp
  verify_tmp="$(mktemp -d)"
  tar -xzf "$ARCHIVE_PATH" -C "$verify_tmp"
  [[ -f "${verify_tmp}/site/git_head.txt" ]] || { rm -rf "$verify_tmp"; die "Backup restore-test verification failed."; }
  rm -rf "$verify_tmp"

  log "Backup verified: $ARCHIVE_PATH"
  log "SHA-256: $(cat "$SUMS_PATH")"
}

rollback_from_backup() {
  log "ROLLING BACK from verified backup $ARCHIVE_PATH ..."
  if [[ "$DRY_RUN" == true ]]; then
    return 0
  fi
  local restore_tmp
  restore_tmp="$(mktemp -d)"
  tar -xzf "$ARCHIVE_PATH" -C "$restore_tmp"
  rm -f "${NGINX_SITES_ENABLED}/${NGINX_VHOST_NAME}" "${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}"
  if [[ -f "${restore_tmp}/nginx/sites-available/${NGINX_VHOST_NAME}" ]]; then
    cp -a "${restore_tmp}/nginx/sites-available/${NGINX_VHOST_NAME}" "${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}"
    ln -sfn "${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}" "${NGINX_SITES_ENABLED}/${NGINX_VHOST_NAME}"
  fi
  if [[ -f "${restore_tmp}/coredns/$(basename "$COREDNS_CONF_PATH")" ]]; then
    cp -a "${restore_tmp}/coredns/$(basename "$COREDNS_CONF_PATH")" "$COREDNS_CONF_PATH"
    systemctl restart "$COREDNS_SERVICE" || true
  fi
  rm -rf "$restore_tmp"
  nginx -t && systemctl reload nginx
  log "Rollback completed."
}

# 2. Render & validate Nginx + CoreDNS templates bound strictly to TAILNET_IP
deploy_configs() {
  local vhost_avail="${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}"
  local vhost_enabled="${NGINX_SITES_ENABLED}/${NGINX_VHOST_NAME}"
  local nginx_tpl="${REPO_DIR}/infra/tailnet/nginx-tenorio-tailnet.conf.template"
  local core_tpl="${REPO_DIR}/infra/tailnet/Corefile.template"

  log "Step 2/4: Deploying tailnet-only Nginx and CoreDNS configs for ${TAILNET_IP}"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] Render %s -> %s (TAILNET_IP=%s, REPO_DIR=%s)\n' "$nginx_tpl" "$vhost_avail" "$TAILNET_IP" "$REPO_DIR"
    printf '[dry-run] Render %s -> %s (TAILNET_IP=%s)\n' "$core_tpl" "$COREDNS_CONF_PATH" "$TAILNET_IP"
    printf '[dry-run] nginx -t && systemctl reload nginx\n'
    printf '[dry-run] systemctl restart %s && systemctl is-active --quiet %s\n' "$COREDNS_SERVICE" "$COREDNS_SERVICE"
    return 0
  fi

  sed \
    -e "s|TAILNET_IP|${TAILNET_IP}|g" \
    -e "s|/opt/tenorio/tenorio.fot.br|${REPO_DIR}|g" \
    -e "s|/etc/letsencrypt/live/tenorio.fot.br/fullchain.pem|${TLS_CERT_PATH}|g" \
    -e "s|/etc/letsencrypt/live/tenorio.fot.br/privkey.pem|${TLS_KEY_PATH}|g" \
    -e "s|127.0.0.1:8091|${BACKEND_ADDR}|g" \
    "$nginx_tpl" > "$vhost_avail"

  ln -sfn "$vhost_avail" "$vhost_enabled"
  if ! nginx -t; then
    rollback_from_backup
    die "nginx -t failed; rolled back."
  fi
  systemctl reload nginx

  install -d -m 0755 "$(dirname "$COREDNS_CONF_PATH")"
  sed -e "s|TAILNET_IP|${TAILNET_IP}|g" "$core_tpl" > "$COREDNS_CONF_PATH"
  if ! systemctl restart "$COREDNS_SERVICE" || ! systemctl is-active --quiet "$COREDNS_SERVICE"; then
    rollback_from_backup
    die "CoreDNS failed to start cleanly; rolled back."
  fi
}

# 3. Pre-split-DNS curl --resolve proof (HTTP status lines only — zero cookies/tokens/secrets)
status_line_resolve() {
  local path="$1"
  curl -ksS -o /dev/null -D - --resolve "tenorio.fot.br:443:${TAILNET_IP}" "https://tenorio.fot.br${path}" | head -n 1 | tr -d '\r'
}

status_code_resolve() {
  local path="$1"
  curl -ksS -o /dev/null -w '%{http_code}' --resolve "tenorio.fot.br:443:${TAILNET_IP}" "https://tenorio.fot.br${path}"
}

run_pre_split_dns_proof() {
  log "Step 3/4: Running pre-split-DNS curl --resolve tenorio.fot.br:443:${TAILNET_IP} proof (status lines only)"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] curl --resolve tenorio.fot.br:443:%s https://tenorio.fot.br/admin/ -> expect 200\n' "$TAILNET_IP"
    printf '[dry-run] curl --resolve tenorio.fot.br:443:%s https://tenorio.fot.br/admin/dashboard.css -> expect 200\n' "$TAILNET_IP"
    printf '[dry-run] curl --resolve tenorio.fot.br:443:%s https://tenorio.fot.br/admin/dashboard.js -> expect 200\n' "$TAILNET_IP"
    printf '[dry-run] curl --resolve tenorio.fot.br:443:%s https://tenorio.fot.br/api/v1/auth/me -> expect 200/401\n' "$TAILNET_IP"
    printf '[dry-run] curl --resolve tenorio.fot.br:443:%s https://tenorio.fot.br/painel.html -> expect 301 -> /admin/\n' "$TAILNET_IP"
    return 0
  fi

  local c_admin c_css c_js c_api c_painel
  c_admin="$(status_code_resolve '/admin/')"
  c_css="$(status_code_resolve '/admin/dashboard.css')"
  c_js="$(status_code_resolve '/admin/dashboard.js')"
  c_api="$(status_code_resolve '/api/v1/auth/me')"
  c_painel="$(status_code_resolve '/painel.html')"

  printf '  [tailnet /admin/]              %s\n' "$(status_line_resolve '/admin/')"
  printf '  [tailnet /admin/dashboard.css] %s\n' "$(status_line_resolve '/admin/dashboard.css')"
  printf '  [tailnet /admin/dashboard.js]  %s\n' "$(status_line_resolve '/admin/dashboard.js')"
  printf '  [tailnet /api/v1/auth/me]      %s\n' "$(status_line_resolve '/api/v1/auth/me')"
  printf '  [tailnet /painel.html]         %s\n' "$(status_line_resolve '/painel.html')"

  if [[ "$c_admin" != "200" || "$c_css" != "200" || "$c_js" != "200" || "$c_painel" != "301" || ( "$c_api" != "200" && "$c_api" != "401" && "$c_api" != "403" ) ]]; then
    rollback_from_backup
    die "Pre-split-DNS proof failed (codes: admin=$c_admin css=$c_css js=$c_js api=$c_api painel=$c_painel); rolled back."
  fi
}

print_next_step_and_rollback() {
  cat <<EOF

=== STEP 4/4: STOP AT TAILSCALE SPLIT-DNS ADMIN SCREEN (PEDRO MANUAL STEP) ===
Enter in Tailscale Admin Console -> DNS -> Nameservers -> Add nameserver -> Custom:
  - Domain (Restrict to domain ON): tenorio.fot.br
  - Nameserver IP:                  ${TAILNET_IP}

Rollback command (restores from ${ARCHIVE_PATH}):
  rm -f ${NGINX_SITES_ENABLED}/${NGINX_VHOST_NAME} ${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME} && nginx -t && systemctl reload nginx
==============================================================================
EOF
}

run_preflight_checks
perform_backup
deploy_configs
run_pre_split_dns_proof
print_next_step_and_rollback
log "Tailnet admin deploy + pre-proof succeeded (dry-run=${DRY_RUN})."
