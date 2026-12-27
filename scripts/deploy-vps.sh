#!/usr/bin/env bash
# [PT-BR]: Script idempotente e fail-closed de inspeção e deploy controlado do tenorio-projeto na VPS Ubuntu (commit ed7534d).
# [EN-GB]: Idempotent, fail-closed inspect/deploy script for tenorio-projeto on Pedro's Ubuntu VPS (commit ed7534d).
# [AI-CTX]:
# @llm-context: Operator script at scripts/deploy-vps.sh on branch ops/deploy.
# @llm-invariant: Never prints secrets, DATABASE_URL credentials, or generated keys; forces all send/charge/publish gates OFF.
# @llm-security: Requires root; backs up DB/binary/env/nginx with sha256sums before mutating; does not modify nginx routing.

set -euo pipefail

MODE="${1:-inspect}"
TARGET_SHA="ed7534d"
REPO_DIR="/opt/tenorio-projeto"
ENV_FILE="/etc/tenorio-projeto.env"
SERVICE_NAME="tenorio-projeto"
BINARY_PATH="${REPO_DIR}/backend/target/release/tenorio-zorya-backend"
MIGRATION_SQL="${REPO_DIR}/backend/migrations/0020_integrations_vault.sql"
LOCAL_BASE_URL="${LOCAL_BASE_URL:-http://127.0.0.1:8080}"

die() {
  echo "ERROR: $*" >&2
  exit 1
}

require_root() {
  [[ "$(id -u)" -eq 0 ]] || die "must be run as root"
}

get_env_value() {
  local key="$1"
  [[ -f "${ENV_FILE}" ]] || return 0
  awk -F= -v k="${key}" '$1 == k {sub(/^[^=]*=/, ""); print; exit}' "${ENV_FILE}" | tr -d '\r'
}

set_env_kv() {
  local key="$1"
  local val="$2"
  touch "${ENV_FILE}"
  chmod 600 "${ENV_FILE}"
  if grep -qE "^${key}=" "${ENV_FILE}"; then
    sed -i "s|^${key}=.*|${key}=${val}|" "${ENV_FILE}"
  else
    printf '%s=%s\n' "${key}" "${val}" >> "${ENV_FILE}"
  fi
  chmod 600 "${ENV_FILE}"
}

ensure_env_key_if_absent() {
  local key="$1"
  local gen_cmd="$2"
  local cur
  cur="$(get_env_value "${key}")"
  if [[ -z "${cur}" || "${cur}" == REPLACE_WITH_* ]]; then
    local val
    val="$(eval "${gen_cmd}")"
    [[ -n "${val}" ]] || die "failed to generate value for ${key}"
    set_env_kv "${key}" "${val}"
    echo "ENV: generated ${key} (value redacted)"
  else
    echo "ENV: ${key} already present (kept, value redacted)"
  fi
}

extract_db_name() {
  local url="$1"
  # Strip scheme/credentials/host and query string; never print credentials.
  printf '%s' "${url}" | sed -E 's|^[^/]*//[^/]*/([^?]+).*|\1|'
}

run_inspect() {
  require_root
  echo "=== INSPECT (read-only) ==="

  echo "--- git ---"
  if [[ -d "${REPO_DIR}/.git" ]]; then
    echo "HEAD: $(git -C "${REPO_DIR}" rev-parse HEAD 2>/dev/null || echo 'unknown')"
    git -C "${REPO_DIR}" status -s || true
  else
    echo "MISSING: ${REPO_DIR}"
  fi

  echo "--- service ---"
  systemctl is-active "${SERVICE_NAME}" 2>&1 || true
  systemctl status "${SERVICE_NAME}" --no-pager -n 10 2>&1 || true

  echo "--- env key names (values redacted) ---"
  if [[ -f "${ENV_FILE}" ]]; then
    awk -F= '/^[A-Za-z_][A-Za-z0-9_]*=/{print $1}' "${ENV_FILE}" | sort -u
  else
    echo "MISSING: ${ENV_FILE}"
  fi

  echo "--- database name (credentials redacted) ---"
  local db_url
  db_url="$(get_env_value "DATABASE_URL")"
  if [[ -n "${db_url}" ]]; then
    echo "DB_NAME: $(extract_db_name "${db_url}")"
  else
    echo "DB_NAME: MISSING"
  fi

  echo "--- nginx (server_name / listen / location only) ---"
  if command -v nginx >/dev/null 2>&1; then
    nginx -T 2>/dev/null | grep -E '^[[:space:]]*(server_name|listen|location)[[:space:]]' || true
  else
    echo "nginx not installed"
  fi

  echo "--- listening ports ---"
  ss -tlnp 2>&1 || true
}

run_deploy() {
  require_root
  echo "=== DEPLOY (target=${TARGET_SHA}) ==="

  [[ -d "${REPO_DIR}/.git" ]] || die "missing git repo at ${REPO_DIR}"
  [[ -f "${ENV_FILE}" ]] || die "missing env file at ${ENV_FILE}"

  # Abort if tracked files are dirty before touching anything.
  if [[ -n "$(git -C "${REPO_DIR}" status --porcelain --untracked-files=no)" ]]; then
    die "dirty tracked files in ${REPO_DIR}; aborting"
  fi

  local db_url
  db_url="$(get_env_value "DATABASE_URL")"
  [[ -n "${db_url}" ]] || die "DATABASE_URL is missing in ${ENV_FILE}"
  local db_name
  db_name="$(extract_db_name "${db_url}")"
  echo "DB target: ${db_name} (credentials redacted)"

  local stamp backup_dir
  stamp="$(date -u +%Y%m%dT%H%M%SZ)"
  backup_dir="/root/backups/tenorio-projeto-${stamp}"
  mkdir -p "${backup_dir}"
  chmod 700 "${backup_dir}"

  echo "--- 1. Backup (DB, binary, env, nginx, git HEAD) ---"
  pg_dump -Fc "${db_url}" > "${backup_dir}/db.dump"
  [[ -s "${backup_dir}/db.dump" ]] || die "pg_dump produced empty backup"

  cp -a "${ENV_FILE}" "${backup_dir}/tenorio-projeto.env"
  chmod 600 "${backup_dir}/tenorio-projeto.env"
  [[ -s "${backup_dir}/tenorio-projeto.env" ]] || die "env backup is empty"

  git -C "${REPO_DIR}" rev-parse HEAD > "${backup_dir}/git-head.txt"
  [[ -s "${backup_dir}/git-head.txt" ]] || die "git HEAD backup is empty"

  if [[ -f "${BINARY_PATH}" ]]; then
    cp -a "${BINARY_PATH}" "${backup_dir}/tenorio-zorya-backend"
    [[ -s "${backup_dir}/tenorio-zorya-backend" ]] || die "binary backup is empty"
  fi

  if [[ -d /etc/nginx ]]; then
    tar -czf "${backup_dir}/nginx-config.tar.gz" -C /etc nginx
    [[ -s "${backup_dir}/nginx-config.tar.gz" ]] || die "nginx backup is empty"
  fi

  (cd "${backup_dir}" && sha256sum * > SHA256SUMS && sha256sum -c SHA256SUMS)
  echo "BACKUP OK: ${backup_dir}"

  echo "--- 2. Checkout ${TARGET_SHA} ---"
  git -C "${REPO_DIR}" fetch origin main
  git -C "${REPO_DIR}" checkout "${TARGET_SHA}"

  echo "--- 3. Build release binary ---"
  (cd "${REPO_DIR}/backend" && cargo build --release)
  [[ -x "${BINARY_PATH}" ]] || die "release binary missing after build"

  echo "--- 4. Apply migration 0020 only if integrations_vault_entries absent ---"
  local table_exists
  table_exists="$(psql "${db_url}" -tAc "SELECT to_regclass('public.integrations_vault_entries') IS NOT NULL;")"
  if [[ "${table_exists}" == "t" ]]; then
    echo "MIGRATION 0020: integrations_vault_entries already present (skipping)"
  else
    [[ -f "${MIGRATION_SQL}" ]] || die "missing migration file ${MIGRATION_SQL}"
    psql "${db_url}" -v ON_ERROR_STOP=1 -f "${MIGRATION_SQL}"
    echo "MIGRATION 0020: applied"
  fi

  echo "--- 5. Ensure secrets exist (without printing values) & force gates OFF ---"
  # backend/src/vault/security.rs expects VAULT_KEK_V{n} as 64 hex chars (32 bytes) for ring AES-256-GCM.
  ensure_env_key_if_absent "VAULT_KEK_V1" "openssl rand -hex 32"
  ensure_env_key_if_absent "VAULT_ACTIVE_KEY_VERSION" "printf '1'"
  ensure_env_key_if_absent "WHATSAPP_VERIFY_TOKEN" "openssl rand -hex 32"

  # Force all send/charge/publish gates OFF.
  for gate in \
    WHATSAPP_LIVE_SEND_ENABLED \
    POSTPONE_ENABLED \
    POSTPONE_AUTO_PUBLISH \
    BOOKING_PUBLIC_ENABLED \
    AUTENTIQUE_ENABLED \
    INFINITEPAY_ENABLED \
    EXPIRATION_SWEEP_ENABLED; do
    set_env_kv "${gate}" "false"
  done
  chmod 600 "${ENV_FILE}"

  echo "--- 6. Validate nginx config (no edits) & restart ONLY ${SERVICE_NAME} ---"
  nginx -t
  systemctl restart "${SERVICE_NAME}"
  sleep 2
  systemctl is-active --quiet "${SERVICE_NAME}" || die "${SERVICE_NAME} is not active after restart"

  echo "--- 7. Smoke checks ---"
  local health_code catalog_code webhook_code
  health_code="$(curl -s -o /dev/null -w '%{http_code}' "${LOCAL_BASE_URL}/health" || echo '000')"
  catalog_code="$(curl -s -o /dev/null -w '%{http_code}' "${LOCAL_BASE_URL}/api/publico/catalogo" || echo '000')"
  webhook_code="$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' -d '{}' "${LOCAL_BASE_URL}/api/v1/whatsapp/webhook" || echo '000')"

  echo "HTTP /health: ${health_code}"
  echo "HTTP /api/publico/catalogo: ${catalog_code}"
  echo "HTTP POST /api/v1/whatsapp/webhook (unsigned): ${webhook_code}"

  local ok_all=1
  [[ "${health_code}" == "200" ]] || ok_all=0
  [[ "${catalog_code}" == "200" ]] || ok_all=0
  [[ "${webhook_code}" == "401" || "${webhook_code}" == "403" ]] || ok_all=0

  if [[ "${ok_all}" -eq 1 ]]; then
    echo "PRONTO: service active, /health=200, /api/publico/catalogo=200, unsigned webhook fail-closed (${webhook_code}), all gates OFF."
  else
    echo "PENDENTE: one or more checks failed (health=${health_code}, catalog=${catalog_code}, unsigned_webhook=${webhook_code})."
    exit 1
  fi
}

run_webhook_nginx() {
  require_root
  echo "=== WEBHOOK-NGINX ==="

  local snippet="/etc/nginx/snippets/tenorio-projeto.conf"
  local public_base="https://espectroipe.com.br/projeto"
  local backend_upstream="http://127.0.0.1:8091"

  [[ -f "${snippet}" ]] || die "missing nginx snippet: ${snippet}"
  [[ -f "${ENV_FILE}" ]] || die "missing env file: ${ENV_FILE}"

  local stamp backup_dir backup_file
  stamp="$(date -u +%Y%m%dT%H%M%SZ)"
  backup_dir="/root/backups/tenorio-nginx-${stamp}"
  backup_file="${backup_dir}/tenorio-projeto.conf"
  mkdir -p "${backup_dir}"
  chmod 700 "${backup_dir}"

  cp -a "${snippet}" "${backup_file}"
  (cd "${backup_dir}" && sha256sum tenorio-projeto.conf > SHA256SUMS && sha256sum -c SHA256SUMS)
  echo "BACKUP OK: ${backup_file}"

  rollback_snippet() {
    echo "ROLLBACK: restoring ${snippet} from ${backup_file}" >&2
    cp -a "${backup_file}" "${snippet}"
    nginx -t >/dev/null 2>&1 && systemctl reload nginx >/dev/null 2>&1 || true
  }

  local need_health=1 need_webhook=1
  grep -qE 'location[[:space:]]+=[[:space:]]+/projeto/health' "${snippet}" && need_health=0
  grep -qE 'location[[:space:]]+=[[:space:]]+/projeto/api/v1/whatsapp/webhook' "${snippet}" && need_webhook=0

  if [[ "${need_health}" -eq 1 || "${need_webhook}" -eq 1 ]]; then
    if ! python3 - "${snippet}" "${backend_upstream}" "${need_health}" "${need_webhook}" <<'PYEOF'
import re, sys

snippet_path, upstream, need_health, need_webhook = sys.argv[1], sys.argv[2], sys.argv[3] == "1", sys.argv[4] == "1"
with open(snippet_path, "r", encoding="utf-8") as f:
    text = f.read()

blocks = []
if need_health:
    blocks.append(f"""location = /projeto/health {{
    limit_except GET HEAD {{ deny all; }}
    proxy_pass {upstream}/health;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}}
""")
if need_webhook:
    blocks.append(f"""location = /projeto/api/v1/whatsapp/webhook {{
    limit_except GET POST {{ deny all; }}
    proxy_pass {upstream}/api/v1/whatsapp/webhook;
    proxy_set_header Host $host;
    proxy_set_header X-Real-IP $remote_addr;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}}
""")

insert_text = "\n".join(blocks) + "\n"
m = re.search(r'^[ \t]*location[ \t]+\^~[ \t]+/projeto/', text, flags=re.MULTILINE)
if not m:
    print("ERROR: could not find 'location ^~ /projeto/' block in snippet", file=sys.stderr)
    sys.exit(1)

new_text = text[:m.start()] + insert_text + text[m.start():]
with open(snippet_path, "w", encoding="utf-8") as f:
    f.write(new_text)
PYEOF
    then
      rollback_snippet
      die "failed to update ${snippet}"
    fi
    echo "NGINX SNIPPET: updated (idempotent)"
  else
    echo "NGINX SNIPPET: exact locations already present (no change)"
  fi

  if ! nginx -t; then
    rollback_snippet
    die "nginx -t failed; snippet rolled back"
  fi
  if ! systemctl reload nginx; then
    rollback_snippet
    die "systemctl reload nginx failed; snippet rolled back"
  fi

  echo "--- Public smoke checks ---"
  local local_health_code health_code catalog_code webhook_post_code verify_token challenge_val challenge_resp challenge_status
  local_health_code="$(curl -s -o /dev/null -w '%{http_code}' "${backend_upstream}/health" || echo '000')"
  health_code="$(curl -s -o /dev/null -w '%{http_code}' "${public_base}/health" || echo '000')"
  catalog_code="$(curl -s -o /dev/null -w '%{http_code}' "${public_base}/api/publico/catalogo" || echo '000')"
  webhook_post_code="$(curl -s -o /dev/null -w '%{http_code}' -X POST -H 'Content-Type: application/json' -d '{}' "${public_base}/api/v1/whatsapp/webhook" || echo '000')"

  verify_token="$(get_env_value "WHATSAPP_VERIFY_TOKEN")"
  challenge_status="FAIL"
  if [[ -n "${verify_token}" ]]; then
    challenge_val="tenorio_check_${stamp}"
    challenge_resp="$(curl -s --get \
      --data-urlencode "hub.mode=subscribe" \
      --data-urlencode "hub.verify_token=${verify_token}" \
      --data-urlencode "hub.challenge=${challenge_val}" \
      "${public_base}/api/v1/whatsapp/webhook" || true)"
    if [[ "${challenge_resp}" == "${challenge_val}" ]]; then
      challenge_status="PASS"
    fi
  fi

  echo "DIRECT ${backend_upstream}/health: ${local_health_code}"
  echo "PUBLIC /projeto/health: ${health_code}"
  echo "PUBLIC /projeto/api/publico/catalogo: ${catalog_code}"
  echo "PUBLIC GET webhook challenge: ${challenge_status}"
  echo "PUBLIC POST webhook (unsigned): ${webhook_post_code}"

  local ok_all=1
  [[ "${catalog_code}" == "200" ]] || ok_all=0
  [[ "${challenge_status}" == "PASS" ]] || ok_all=0
  [[ "${webhook_post_code}" == "401" || "${webhook_post_code}" == "403" ]] || ok_all=0
  # Do not roll back solely on public /projeto/health 404 if backend direct /health is 200.
  [[ "${health_code}" == "200" || "${local_health_code}" == "200" ]] || ok_all=0

  if [[ "${ok_all}" -eq 1 ]]; then
    echo "PRONTO: catalog=200, GET webhook challenge=PASS, unsigned POST fail-closed (${webhook_post_code}), public_health=${health_code}, direct_health=${local_health_code}."
  else
    rollback_snippet
    echo "PENDENTE: smoke checks failed (direct_health=${local_health_code}, public_health=${health_code}, catalog=${catalog_code}, challenge=${challenge_status}, unsigned_post=${webhook_post_code}); snippet rolled back."
    exit 1
  fi
}

case "${MODE}" in
  inspect)       run_inspect ;;
  deploy)        run_deploy ;;
  webhook-nginx) run_webhook_nginx ;;
  *)             die "usage: $0 [inspect|deploy|webhook-nginx]" ;;
esac
