#!/usr/bin/env bash
# [PT-BR]: Helper CLI local opcional e isolado para rodar Graphify (graphifyy==0.9.132) apenas em AST local, sem Obsidian, MCP, hooks ou artefatos no Git.
# [EN-GB]: Optional isolated local CLI helper to run pinned Graphify (graphifyy==0.9.132) in AST-only mode with zero Obsidian, MCP, hooks, or committed graph artefacts.
# [AI-CTX]:
# @llm-context: Minimal local developer helper at scripts/graphify-local.sh for large-context architecture queries.
# @llm-invariant: Uses pinned graphifyy==0.9.132 inside /tmp/graphify-tenorio-venv with GRAPHIFY_NO_AUTO_REFRESH=1 and GRAPHIFY_OUT=/tmp/graphify-tenorio-out; never writes to repo, ~/.gemini, or .git/hooks.
# @llm-security: No global installers, no hooks, no Obsidian, no MCP, no network calls for AST commands.

set -euo pipefail

PINNED_PKG="graphifyy==0.9.132"
VENV_DIR="${GRAPHIFY_VENV:-/tmp/graphify-tenorio-venv}"
OUT_DIR="${GRAPHIFY_OUT:-/tmp/graphify-tenorio-out}"
BIN="${VENV_DIR}/bin/graphify"

if [[ $# -lt 1 ]]; then
  echo "Usage: $0 <build|query|def|callers|callees|outline|importers|clean> [args...]"
  exit 2
fi

CMD="$1"
shift

if [[ "${CMD}" == "clean" ]]; then
  rm -rf "${VENV_DIR}" "${OUT_DIR}"
  echo "Removed ${VENV_DIR} and ${OUT_DIR}."
  exit 0
fi

if [[ ! -x "${BIN}" ]]; then
  echo "Creating isolated venv at ${VENV_DIR} and installing ${PINNED_PKG}..."
  python3 -m venv "${VENV_DIR}"
  "${VENV_DIR}/bin/pip" install --no-cache-dir --quiet "${PINNED_PKG}"
fi

mkdir -p "${OUT_DIR}"
export GRAPHIFY_NO_AUTO_REFRESH=1
export GRAPHIFY_OUT="${OUT_DIR}"

if [[ "${CMD}" == "build" ]]; then
  exec "${BIN}" update .
else
  exec "${BIN}" "${CMD}" "$@"
fi
