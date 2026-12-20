#!/usr/bin/env bash
# [PT-BR]: Helper CLI local opcional e isolado para rodar Graphify (graphifyy==0.9.132) apenas em AST local, com busca literal de fallback e sem Obsidian, MCP, hooks, instalador global ou artefatos no Git.
# [EN-GB]: Optional isolated local CLI helper to run pinned Graphify (graphifyy==0.9.132) in AST-only mode with exact-literal fallback search and zero Obsidian, MCP, hooks, global installers, or committed graph artefacts.
# [AI-CTX]:
# @llm-context: Hardened local developer helper at scripts/graphify-local.sh for large-context architecture queries and exact-literal fallback searches.
# @llm-invariant: Pins graphifyy==0.9.132 inside an isolated venv (default /tmp/graphify-tenorio-venv) with GRAPHIFY_NO_AUTO_REFRESH=1 and isolated output (default /tmp/graphify-tenorio-out); refuses unsafe paths, global/hook/Obsidian/MCP/skill modes, and unsets credential env vars.
# @llm-security: No global installers, no hooks, no Obsidian, no MCP, no SKILL.md auto-install, no credentials, no outbound network beyond the audited pinned package fetch on build/update.

set -euo pipefail

PINNED_PKG="graphifyy==0.9.132"
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "${SCRIPT_DIR}/.." && pwd)"
VENV_DIR="${GRAPHIFY_VENV:-/tmp/graphify-tenorio-venv}"
OUT_DIR="${GRAPHIFY_OUT:-/tmp/graphify-tenorio-out}"

usage() {
  cat <<'EOF'
Usage: scripts/graphify-local.sh <command> [args...]

Isolated AST-only Graphify helper (pinned graphifyy==0.9.132).
No global install, no Obsidian, no MCP, no hooks, no SKILL.md auto-install.

Commands:
  build                 Create isolated venv (if missing) and build/refresh graph
  update                Alias for build (refresh graph as the codebase grows)
  query <terms...>      Query the local AST graph (requires prior build)
  def <symbol>          Look up symbol definition in the AST graph
  callers <symbol>      Find callers in the AST graph
  callees <symbol>      Find callees in the AST graph
  outline <path>        Show file outline from the AST graph
  importers <path>      Show importers from the AST graph
  god-nodes             List highest-degree nodes in the AST graph
  search <literal> [path...]
                        Targeted exact-string-literal fallback search (rg/grep)
                        Use after graph queries for headers, routes, config, env names
  status                Show pinned version, isolated paths, and build status
  clean                 Remove isolated venv and output directory
  help                  Show this usage message

Workflow (graph first, fallback search for exact literals):
  1. ./scripts/graphify-local.sh build
  2. ./scripts/graphify-local.sh query "AppState"
  3. ./scripts/graphify-local.sh search "X-Gallery-Token"
  4. ./scripts/graphify-local.sh clean

Environment overrides (must remain isolated):
  GRAPHIFY_VENV         Default: /tmp/graphify-tenorio-venv
  GRAPHIFY_OUT          Default: /tmp/graphify-tenorio-out
EOF
}

resolve_abs() {
  local target="$1"
  if command -v python3 >/dev/null 2>&1; then
    python3 -c 'import os, sys; print(os.path.realpath(sys.argv[1]))' "${target}"
  else
    readlink -f "${target}" 2>/dev/null || printf '%s\n' "${target}"
  fi
}

validate_isolated_dir() {
  local label="$1"
  local raw="$2"

  if [[ -z "${raw}" ]]; then
    echo "Error: ${label} must not be empty." >&2
    exit 2
  fi

  local abs_target abs_repo abs_home
  abs_target="$(resolve_abs "${raw}")"
  abs_repo="$(resolve_abs "${REPO_ROOT}")"
  abs_home="$(resolve_abs "${HOME:-/nonexistent}")"

  if [[ "${abs_target}" == "/" || "${abs_target}" == "${abs_home}" || "${abs_target}" == "${abs_repo}" ]]; then
    echo "Error: refusing unsafe ${label} path: ${abs_target}" >&2
    exit 2
  fi

  if [[ "${abs_target}" == "${abs_repo}/.git" || "${abs_target}" == "${abs_repo}/.git/"* ]]; then
    echo "Error: refusing ${label} inside .git: ${abs_target}" >&2
    exit 2
  fi

  if [[ "${abs_target}" == "${abs_repo}/"* ]]; then
    case "${abs_target}" in
      "${abs_repo}/graphify-out"|"${abs_repo}/graphify-out/"*|\
      "${abs_repo}/.graphify"|"${abs_repo}/.graphify/"*|\
      "${abs_repo}/.graphify-venv"|"${abs_repo}/.graphify-venv/"*)
        ;;
      *)
        echo "Error: ${label} inside repository must use a gitignored folder (graphify-out/, .graphify/, or .graphify-venv/): ${abs_target}" >&2
        exit 2
        ;;
    esac
  fi
}

clear_credentials() {
  unset OPENAI_API_KEY ANTHROPIC_API_KEY GEMINI_API_KEY GOOGLE_API_KEY ESPECTROIPE_MCP_TOKEN || true
}

reject_disallowed_flags() {
  local arg
  for arg in "$@"; do
    case "${arg}" in
      --install|--hook|--hooks|--mcp|--obsidian|--skill|--global|--llm|--semantic|--auto-refresh|--export-obsidian)
        echo "Error: disallowed flag '${arg}'. Graphify is restricted to isolated AST-only CLI mode." >&2
        exit 2
        ;;
    esac
  done
}

if [[ $# -lt 1 ]]; then
  usage >&2
  exit 2
fi

CMD="$1"
shift

case "${CMD}" in
  help|-h|--help)
    usage
    exit 0
    ;;
  install|antigravity|hook|hooks|mcp|obsidian|skill|skills|serve|watch|add|llm|semantic|export|daemon|global)
    echo "Error: disallowed command '${CMD}'. Graphify is restricted to isolated AST-only CLI mode (no global install, Obsidian, MCP, hooks, SKILL.md auto-install, or LLM/network commands)." >&2
    exit 2
    ;;
esac

reject_disallowed_flags "$@"
validate_isolated_dir "GRAPHIFY_VENV" "${VENV_DIR}"
validate_isolated_dir "GRAPHIFY_OUT" "${OUT_DIR}"

BIN="${VENV_DIR}/bin/graphify"
GRAPH_FILE="${OUT_DIR}/graph.json"

case "${CMD}" in
  status)
    echo "Pinned package: ${PINNED_PKG}"
    echo "GRAPHIFY_VENV:  ${VENV_DIR} ($([[ -x "${BIN}" ]] && echo "installed" || echo "not installed"))"
    echo "GRAPHIFY_OUT:   ${OUT_DIR} ($([[ -f "${GRAPH_FILE}" ]] && echo "graph.json present" || echo "graph.json missing"))"
    echo "Auto-refresh:   disabled (GRAPHIFY_NO_AUTO_REFRESH=1)"
    exit 0
    ;;
  clean)
    rm -rf "${VENV_DIR}" "${OUT_DIR}"
    echo "Removed ${VENV_DIR} and ${OUT_DIR}."
    exit 0
    ;;
  search)
    if [[ $# -lt 1 ]]; then
      echo "Error: search requires an exact literal pattern." >&2
      echo "Usage: scripts/graphify-local.sh search <literal> [path...]" >&2
      exit 2
    fi
    LITERAL="$1"
    shift
    if [[ $# -eq 0 ]]; then
      TARGETS=("${REPO_ROOT}")
    else
      TARGETS=("$@")
    fi
    if command -v rg >/dev/null 2>&1; then
      exec rg --fixed-strings --line-number --no-heading \
        --glob '!.git/**' \
        --glob '!backend/target/**' \
        --glob '!graphify-out/**' \
        --glob '!.graphify/**' \
        --glob '!.graphify-venv/**' \
        -- "${LITERAL}" "${TARGETS[@]}"
    elif command -v grep >/dev/null 2>&1; then
      exec grep -rnF \
        --exclude-dir=.git \
        --exclude-dir=target \
        --exclude-dir=graphify-out \
        --exclude-dir=.graphify \
        --exclude-dir=.graphify-venv \
        -- "${LITERAL}" "${TARGETS[@]}"
    else
      echo "Error: neither rg nor grep is available for fallback literal search." >&2
      exit 1
    fi
    ;;
  build|update)
    if [[ ! -x "${BIN}" ]]; then
      if ! command -v python3 >/dev/null 2>&1; then
        echo "Error: python3 is required to create the isolated Graphify venv." >&2
        exit 1
      fi
      echo "Creating isolated venv at ${VENV_DIR} and installing ${PINNED_PKG}..."
      python3 -m venv "${VENV_DIR}"
      "${VENV_DIR}/bin/pip" install --no-cache-dir --quiet "${PINNED_PKG}"
    fi
    mkdir -p "${OUT_DIR}"
    clear_credentials
    export GRAPHIFY_NO_AUTO_REFRESH=1
    export GRAPHIFY_OUT="${OUT_DIR}"
    exec "${BIN}" update "${REPO_ROOT}"
    ;;
  query|def|callers|callees|outline|importers|god-nodes)
    if [[ ! -f "${GRAPH_FILE}" ]]; then
      echo "Error: graph not built yet at ${GRAPH_FILE}. Run: scripts/graphify-local.sh build" >&2
      exit 2
    fi
    if [[ ! -x "${BIN}" ]]; then
      echo "Error: isolated Graphify binary not found at ${BIN}. Run: scripts/graphify-local.sh build" >&2
      exit 2
    fi
    clear_credentials
    export GRAPHIFY_NO_AUTO_REFRESH=1
    export GRAPHIFY_OUT="${OUT_DIR}"
    exec "${BIN}" "${CMD}" "$@"
    ;;
  *)
    echo "Error: unknown command '${CMD}'." >&2
    usage >&2
    exit 2
    ;;
esac
