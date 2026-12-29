#!/usr/bin/env bash
# [PT-BR]: Script auditável de deploy do painel administrativo (PR #78) na VPS com backup verificado, allowlist Nginx e travas de segurança.
# [EN-GB]: Auditable VPS deploy script for the admin backend (PR #78) with verified backup, Nginx origin allowlist, and safety gate checks.
# [AI-CTX]:
# @llm-context: Runbook script at scripts/deploy-admin.sh for /opt/tenorio-projeto (systemd tenorio-projeto on 127.0.0.1:8091).
# @llm-invariant: Supports --dry-run, idempotent execution, never prints secrets/env values, aborts before any change if backup fails, fails if send/charge/publish/InfinitePay gates are true.
# @llm-security: Enforces Cloudflare IP allowlist, X-Tenorio-Origin-Secret from root-only file, exact API prefix allowlist (404 otherwise), no-store/noindex, and masked vault counts only.

set -euo pipefail

# Defaults (all hostnames and secret paths are parameterized; never guessed or printed)
APP_DIR="${APP_DIR:-/opt/tenorio-projeto}"
SERVICE_NAME="${SERVICE_NAME:-tenorio-projeto}"
BIND_ADDR="${BIND_ADDR:-127.0.0.1:8091}"
ENV_FILE="${ENV_FILE:-/etc/tenorio-projeto.env}"
PG_DB="${PG_DB:-tenorio_projeto}"
BACKUP_ROOT="${BACKUP_ROOT:-/var/backups/tenorio-projeto}"
NGINX_SITES_AVAILABLE="${NGINX_SITES_AVAILABLE:-/etc/nginx/sites-available}"
NGINX_SITES_ENABLED="${NGINX_SITES_ENABLED:-/etc/nginx/sites-enabled}"
NGINX_VHOST_NAME="${NGINX_VHOST_NAME:-tenorio-admin-origin.conf}"
ORIGIN_HOST="${ORIGIN_HOST:-}"
TLS_CERT_PATH="${TLS_CERT_PATH:-}"
TLS_KEY_PATH="${TLS_KEY_PATH:-}"
ORIGIN_SECRET_FILE="${ORIGIN_SECRET_FILE:-/etc/tenorio-projeto/origin-secret}"
DRY_RUN=false

usage() {
  cat <<'EOF'
Usage: scripts/deploy-admin.sh --origin-host <fqdn> --tls-cert <path> --tls-key <path> [options]

Options:
  --origin-host <fqdn>       Origin hostname for the Nginx vhost (required unless --dry-run)
  --tls-cert <path>          Path to TLS certificate fullchain PEM (required unless --dry-run)
  --tls-key <path>           Path to TLS private key PEM (required unless --dry-run)
  --app-dir <path>           Repo directory on VPS (default: /opt/tenorio-projeto)
  --service <name>           systemd unit name (default: tenorio-projeto)
  --bind-addr <host:port>    Backend listen address (default: 127.0.0.1:8091)
  --env-file <path>          Environment file (default: /etc/tenorio-projeto.env)
  --pg-db <name>             PostgreSQL database name (default: tenorio_projeto)
  --backup-root <path>       Backup directory root (default: /var/backups/tenorio-projeto)
  --origin-secret-file <p>   Root-only file storing X-Tenorio-Origin-Secret (default: /etc/tenorio-projeto/origin-secret)
  --dry-run                  Print planned actions without modifying the VPS
  -h, --help                 Show this help message
EOF
}

while [[ $# -gt 0 ]]; do
  case "$1" in
    --origin-host) ORIGIN_HOST="${2:-}"; shift 2 ;;
    --tls-cert) TLS_CERT_PATH="${2:-}"; shift 2 ;;
    --tls-key) TLS_KEY_PATH="${2:-}"; shift 2 ;;
    --app-dir) APP_DIR="${2:-}"; shift 2 ;;
    --service) SERVICE_NAME="${2:-}"; shift 2 ;;
    --bind-addr) BIND_ADDR="${2:-}"; shift 2 ;;
    --env-file) ENV_FILE="${2:-}"; shift 2 ;;
    --pg-db) PG_DB="${2:-}"; shift 2 ;;
    --backup-root) BACKUP_ROOT="${2:-}"; shift 2 ;;
    --origin-secret-file) ORIGIN_SECRET_FILE="${2:-}"; shift 2 ;;
    --dry-run) DRY_RUN=true; shift ;;
    -h|--help) usage; exit 0 ;;
    *) echo "ERROR: unknown argument: $1" >&2; usage; exit 2 ;;
  esac
done

log() {
  printf '[deploy-admin] %s\n' "$*"
}

die() {
  printf '[deploy-admin] ERROR: %s\n' "$*" >&2
  exit 1
}

run_cmd() {
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] %s\n' "$*"
  else
    "$@"
  fi
}

# Exact API prefixes derived from assets/js/dashboard.js and backend/src/ routes.
# Keep in sync with cloudflare/admin-proxy-worker.js (verified by scripts/test-deploy-toolkit.mjs).
ALLOWED_API_PREFIXES=(
  "/api/v1/auth/"
  "/api/v1/users"
  "/api/v1/admin/vault/"
  "/api/v1/whatsapp/conversations"
  "/api/v1/finance/"
  "/api/v1/booking/"
  "/api/v1/catalogo/auditoria"
  "/api/v1/galleries/"
  "/api/v1/jobs"
  "/api/v1/study/"
)

# Safety gates that MUST remain OFF (names only are ever printed).
FORBIDDEN_TRUE_GATES=(
  "WHATSAPP_LIVE_SEND_ENABLED"
  "DELIVERY_EMAIL_ENABLED"
  "POSTPONE_AUTO_PUBLISH"
  "INFINITEPAY_ENABLED"
  "INFINITEPAY_TEST_LINK_ENABLED"
  "BOOKING_PUBLIC_ENABLED"
  "EXPIRATION_SWEEP_ENABLED"
)

if [[ "$DRY_RUN" == false ]]; then
  [[ $EUID -eq 0 ]] || die "Run as root (or via sudo) on the VPS."
  [[ -n "$ORIGIN_HOST" ]] || die "--origin-host (or ORIGIN_HOST) is required."
  [[ -n "$TLS_CERT_PATH" ]] || die "--tls-cert (or TLS_CERT_PATH) is required."
  [[ -n "$TLS_KEY_PATH" ]] || die "--tls-key (or TLS_KEY_PATH) is required."
  [[ -d "$APP_DIR/.git" ]] || die "Git repository not found at $APP_DIR"
  [[ -f "$ENV_FILE" ]] || die "Env file not found at $ENV_FILE"
  [[ -f "$TLS_CERT_PATH" ]] || die "TLS cert not found at $TLS_CERT_PATH"
  [[ -f "$TLS_KEY_PATH" ]] || die "TLS key not found at $TLS_KEY_PATH"
else
  ORIGIN_HOST="${ORIGIN_HOST:-<ORIGIN_HOST>}"
  TLS_CERT_PATH="${TLS_CERT_PATH:-<TLS_CERT_PATH>}"
  TLS_KEY_PATH="${TLS_KEY_PATH:-<TLS_KEY_PATH>}"
fi

# 1. Fail closed if any send/charge/publish/InfinitePay gate is enabled in ENV_FILE (names only).
check_safety_gates() {
  if [[ "$DRY_RUN" == true && ! -f "$ENV_FILE" ]]; then
    log "[dry-run] Would verify safety gates are OFF in $ENV_FILE: ${FORBIDDEN_TRUE_GATES[*]}"
    return 0
  fi

  local failed_gates=()
  local gate val
  for gate in "${FORBIDDEN_TRUE_GATES[@]}"; do
    # Read last matching assignment without ever printing the value
    val="$(grep -E "^[[:space:]]*(export[[:space:]]+)?${gate}=" "$ENV_FILE" | tail -n 1 | cut -d'=' -f2- | tr -d '[:space:]"'"'" | tr '[:upper:]' '[:lower:]' || true)"
    case "$val" in
      true|1|yes|on) failed_gates+=("$gate") ;;
    esac
  done

  if [[ ${#failed_gates[@]} -gt 0 ]]; then
    die "Safety gates enabled (names only): ${failed_gates[*]}"
  fi
  log "Safety gates verified OFF: ${FORBIDDEN_TRUE_GATES[*]}"
}

# 2. Verified backup FIRST (abort on any failure)
TS="$(date -u +%Y%m%dT%H%M%SZ)"
BACKUP_DIR="${BACKUP_ROOT}/${TS}"

perform_backup() {
  log "Creating verified backup at $BACKUP_DIR"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] mkdir -p %s && chmod 700 %s\n' "$BACKUP_DIR" "$BACKUP_DIR"
    printf '[dry-run] pg_dump -Fc %s > %s/%s.dump && pg_restore --list %s/%s.dump > %s/pg_restore.list\n' "$PG_DB" "$BACKUP_DIR" "$PG_DB" "$BACKUP_DIR" "$PG_DB" "$BACKUP_DIR"
    printf '[dry-run] install -m 0600 %s %s/tenorio-projeto.env\n' "$ENV_FILE" "$BACKUP_DIR"
    printf '[dry-run] cp -a %s/%s %s/nginx-vhost.bak (if exists)\n' "$NGINX_SITES_AVAILABLE" "$NGINX_VHOST_NAME" "$BACKUP_DIR"
    printf '[dry-run] git -C %s rev-parse HEAD > %s/git_head.txt\n' "$APP_DIR" "$BACKUP_DIR"
    printf '[dry-run] (cd %s && sha256sum *) > %s/SHA256SUMS\n' "$BACKUP_DIR" "$BACKUP_DIR"
    return 0
  fi

  install -d -m 0700 "$BACKUP_DIR"

  # PostgreSQL custom-format dump + verification via pg_restore --list
  local dump_file="${BACKUP_DIR}/${PG_DB}.dump"
  su - postgres -c "pg_dump -Fc ${PG_DB}" > "$dump_file" || die "pg_dump failed; aborting."
  [[ -s "$dump_file" ]] || die "pg_dump produced empty file; aborting."
  pg_restore --list "$dump_file" > "${BACKUP_DIR}/pg_restore.list" || die "pg_restore --list verification failed; aborting."

  # Env backup with strict 0600 permissions
  install -m 0600 "$ENV_FILE" "${BACKUP_DIR}/tenorio-projeto.env" || die "Env backup failed; aborting."

  # Nginx config copy if present
  if [[ -f "${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}" ]]; then
    cp -a "${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}" "${BACKUP_DIR}/nginx-vhost.bak" || die "Nginx backup failed; aborting."
  fi

  # Current git HEAD
  git -C "$APP_DIR" rev-parse HEAD > "${BACKUP_DIR}/git_head.txt" || die "git rev-parse HEAD failed; aborting."

  # SHA-256 checksums of all backup artifacts
  (cd "$BACKUP_DIR" && sha256sum ./* > SHA256SUMS && sha256sum -c SHA256SUMS) || die "Backup checksum verification failed; aborting."
  chmod 0600 "${BACKUP_DIR}/SHA256SUMS"
  log "Backup verified at $BACKUP_DIR"
}

# 3. Ensure root-only origin secret file exists (never printed)
ensure_origin_secret() {
  local secret_dir
  secret_dir="$(dirname "$ORIGIN_SECRET_FILE")"
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] Ensure %s exists (mode 0600, root:root); generate via openssl rand -hex 32 if missing (never printed)\n' "$ORIGIN_SECRET_FILE"
    return 0
  fi
  install -d -m 0700 "$secret_dir"
  if [[ ! -s "$ORIGIN_SECRET_FILE" ]]; then
    (umask 077 && openssl rand -hex 32 > "$ORIGIN_SECRET_FILE")
    chown root:root "$ORIGIN_SECRET_FILE"
    chmod 0600 "$ORIGIN_SECRET_FILE"
    log "Generated new root-only origin secret file at $ORIGIN_SECRET_FILE (value not printed)."
  else
    chown root:root "$ORIGIN_SECRET_FILE"
    chmod 0600 "$ORIGIN_SECRET_FILE"
    log "Origin secret file already exists at $ORIGIN_SECRET_FILE (value not printed)."
  fi
}

# 4. Pull latest code (--ff-only) and rebuild only if backend/ changed
pull_and_rebuild() {
  if [[ "$DRY_RUN" == true ]]; then
    printf '[dry-run] git -C %s pull --ff-only\n' "$APP_DIR"
    printf '[dry-run] If backend/ changed between prev HEAD and new HEAD: cargo build --release && systemctl restart %s\n' "$SERVICE_NAME"
    return 0
  fi

  local prev_head new_head
  prev_head="$(git -C "$APP_DIR" rev-parse HEAD)"
  git -C "$APP_DIR" pull --ff-only
  new_head="$(git -C "$APP_DIR" rev-parse HEAD)"

  if [[ "$prev_head" != "$new_head" ]]; then
    if git -C "$APP_DIR" diff --name-only "$prev_head" "$new_head" | grep -q '^backend/'; then
      log "backend/ changed ($prev_head -> $new_head); rebuilding release binary..."
      (cd "$APP_DIR/backend" && cargo build --release)
      systemctl restart "$SERVICE_NAME"
    else
      log "No changes under backend/ ($prev_head -> $new_head); skipping Rust rebuild."
    fi
  else
    log "Already at latest HEAD ($new_head); skipping pull rebuild."
  fi
}

# 5. Write Nginx origin vhost with Cloudflare IP allowlist, origin secret check, exact allowlist, rate limit, no-store/noindex
write_nginx_vhost() {
  local vhost_path="${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME}"
  local enabled_path="${NGINX_SITES_ENABLED}/${NGINX_VHOST_NAME}"
  local secret_map_file="/etc/nginx/conf.d/tenorio-origin-secret.conf"

  local locations=""
  local prefix
  for prefix in "${ALLOWED_API_PREFIXES[@]}"; do
    locations+="
    location ^~ ${prefix} {
        limit_req zone=tenorio_admin_api burst=30 nodelay;
        if (\$tenorio_origin_ok != 1) { return 403; }

        proxy_pass http://${BIND_ADDR};
        proxy_http_version 1.1;
        proxy_set_header Host \$host;
        proxy_set_header X-Real-IP \$remote_addr;
        proxy_set_header X-Forwarded-For \$proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto https;
        proxy_set_header X-Requested-With \$http_x_requested_with;
        proxy_set_header Cookie \$http_cookie;
        proxy_pass_header Set-Cookie;

        add_header Cache-Control \"no-store\" always;
        add_header X-Robots-Tag \"noindex, nofollow, noarchive\" always;
        add_header X-Content-Type-Options \"nosniff\" always;
    }
"
  done

  if [[ "$DRY_RUN" == true ]]; then
    log "[dry-run] Would write $secret_map_file (root-only 0600, never printed) and $vhost_path for $ORIGIN_HOST"
    log "[dry-run] Allowed prefixes: ${ALLOWED_API_PREFIXES[*]}"
    log "[dry-run] Would run: nginx -t && systemctl reload nginx"
    return 0
  fi

  local secret_val
  secret_val="$(tr -d '[:space:]' < "$ORIGIN_SECRET_FILE")"
  [[ -n "$secret_val" ]] || die "Origin secret file is empty: $ORIGIN_SECRET_FILE"

  # Write root-only Nginx map snippet (value never printed to stdout/stderr)
  (
    umask 077
    cat > "$secret_map_file" <<EOF
limit_req_zone \$binary_remote_addr zone=tenorio_admin_api:10m rate=10r/s;
map \$http_x_tenorio_origin_secret \$tenorio_origin_ok {
    default 0;
    "${secret_val}" 1;
}
EOF
  )
  unset secret_val
  chmod 0600 "$secret_map_file"

  cat > "$vhost_path" <<EOF
# Managed by scripts/deploy-admin.sh — do not print or commit origin secret.
server {
    listen 443 ssl http2;
    server_name ${ORIGIN_HOST};

    ssl_certificate ${TLS_CERT_PATH};
    ssl_certificate_key ${TLS_KEY_PATH};
    ssl_protocols TLSv1.2 TLSv1.3;

    # Cloudflare IPv4 allowlist (official ranges)
    allow 173.245.48.0/20;
    allow 103.21.244.0/22;
    allow 103.22.200.0/22;
    allow 103.31.4.0/22;
    allow 141.101.64.0/18;
    allow 108.162.192.0/18;
    allow 190.93.240.0/20;
    allow 188.114.96.0/20;
    allow 197.234.240.0/22;
    allow 198.41.128.0/17;
    allow 162.158.0.0/15;
    allow 104.16.0.0/13;
    allow 104.24.0.0/14;
    allow 172.64.0.0/13;
    allow 131.0.72.0/22;
    # Cloudflare IPv6 allowlist
    allow 2400:cb00::/32;
    allow 2606:4700::/32;
    allow 2803:f800::/32;
    allow 2405:b500::/32;
    allow 2405:8100::/32;
    allow 2a06:98c0::/29;
    allow 2c0f:f248::/32;
    deny all;

    add_header Cache-Control "no-store" always;
    add_header X-Robots-Tag "noindex, nofollow, noarchive" always;
    ${locations}
    location / {
        return 404;
    }
}
EOF

  ln -sfn "$vhost_path" "$enabled_path"
  nginx -t || die "nginx -t failed; inspect $vhost_path"
  systemctl reload nginx
  log "Nginx origin vhost configured and reloaded for $ORIGIN_HOST"
}

# 6. Health checks & masked vault DB counts (zero secret values)
verify_health_and_vault() {
  if [[ "$DRY_RUN" == true ]]; then
    log "[dry-run] Would check: curl -fsS http://${BIND_ADDR}/health"
    log "[dry-run] Would run masked vault DB count query (integration, field_name, count(*)) with zero values"
    return 0
  fi

  curl -fsS "http://${BIND_ADDR}/health" >/dev/null || die "Backend health check failed on http://${BIND_ADDR}/health"
  log "Backend health check OK on http://${BIND_ADDR}/health"

  log "Masked vault entry counts (integration | field_name | count — zero values):"
  su - postgres -c "psql -d ${PG_DB} -c \"SELECT integration, field_name, COUNT(*) AS entries FROM integrations_vault_entries GROUP BY integration, field_name ORDER BY integration, field_name;\""
}

# 7. Print rollback instructions
print_rollback() {
  cat <<EOF

--- ROLLBACK COMMANDS (backup: ${BACKUP_DIR}) ---
# 1) Restore code revision:
git -C ${APP_DIR} checkout "\$(cat ${BACKUP_DIR}/git_head.txt)"
# 2) Restore env file (mode 0600):
install -m 0600 ${BACKUP_DIR}/tenorio-projeto.env ${ENV_FILE}
# 3) Restore Nginx vhost (if backed up):
if [ -f ${BACKUP_DIR}/nginx-vhost.bak ]; then cp -a ${BACKUP_DIR}/nginx-vhost.bak ${NGINX_SITES_AVAILABLE}/${NGINX_VHOST_NAME} && nginx -t && systemctl reload nginx; fi
# 4) Restart service:
systemctl restart ${SERVICE_NAME}
# 5) Restore PostgreSQL (ONLY if schema/data rollback is required):
# su - postgres -c "pg_restore --clean --if-exists -d ${PG_DB}" < ${BACKUP_DIR}/${PG_DB}.dump
--------------------------------------------------
EOF
}

check_safety_gates
perform_backup
ensure_origin_secret
pull_and_rebuild
write_nginx_vhost
verify_health_and_vault
print_rollback
log "Deploy completed successfully (dry-run=${DRY_RUN})."
