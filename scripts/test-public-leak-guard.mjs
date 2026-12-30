#!/usr/bin/env node
/*
[PT-BR]: Guard automatizado de CI que bloqueia vazamento de documentos internos (docs/rascunho-interno/ e docs/checklist-lancamento.md) no artefato publicado pelo GitHub Pages.
[EN-GB]: Automated CI guard blocking leakage of internal documents (docs/rascunho-interno/ and docs/checklist-lancamento.md) in the GitHub Pages published root/artifact.
[AI-CTX]:
@llm-context: Standalone Node.js leak guard at scripts/test-public-leak-guard.mjs run in CI; supports --root <dir> to scan a staged artifact directory.
@llm-invariant: Fails if docs/rascunho-interno/, arrependimento-nao-publicar.md, or docs/checklist-lancamento.md exist in the real published root or any simulated fixture artifact.
@llm-security: Prevents internal NÃO PUBLICAR drafts and checklists from being served by legacy branch-root GitHub Pages (build_type=legacy, main:/).
*/
import assert from 'node:assert/strict';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');

const FORBIDDEN_PATHS = [
  'docs/checklist-lancamento.md',
  'docs/rascunho-interno'
];

const FORBIDDEN_BASENAMES = [
  'arrependimento-nao-publicar.md',
  'checklist-lancamento.md'
];

function walkRelativePaths(rootDir, currentDir = rootDir, out = []) {
  if (!fs.existsSync(currentDir)) return out;
  for (const entry of fs.readdirSync(currentDir, { withFileTypes: true })) {
    if (entry.name === '.git' || entry.name === 'target' || entry.name === 'node_modules') continue;
    const full = path.join(currentDir, entry.name);
    const rel = path.relative(rootDir, full).split(path.sep).join('/');
    out.push({ rel, name: entry.name, isDir: entry.isDirectory() });
    if (entry.isDirectory()) {
      walkRelativePaths(rootDir, full, out);
    }
  }
  return out;
}

export function findLeakedInternalDocs(rootDir) {
  const entries = walkRelativePaths(rootDir);
  const leaks = [];
  for (const entry of entries) {
    for (const forbidden of FORBIDDEN_PATHS) {
      if (entry.rel === forbidden || entry.rel.startsWith(`${forbidden}/`)) {
        leaks.push(`forbidden path: ${entry.rel}`);
      }
    }
    if (!entry.isDir && FORBIDDEN_BASENAMES.includes(entry.name)) {
      const msg = `forbidden filename: ${entry.rel}`;
      if (!leaks.includes(msg)) leaks.push(msg);
    }
  }
  return leaks;
}

export function assertNoInternalDocLeaks(rootDir, label = rootDir) {
  const leaks = findLeakedInternalDocs(rootDir);
  if (leaks.length > 0) {
    throw new Error(`Public leak guard failed for ${label}: ${leaks.join('; ')}`);
  }
}

// Parse optional --root <dir> flag for staged artifact verification
let scanRoot = repoRoot;
const rootArgIdx = process.argv.indexOf('--root');
if (rootArgIdx !== -1 && process.argv[rootArgIdx + 1]) {
  scanRoot = path.resolve(process.argv[rootArgIdx + 1]);
}

// 1. Check real target root (repo root = GitHub Pages legacy main:/ source, or staged --root dir)
assertNoInternalDocLeaks(scanRoot, scanRoot === repoRoot ? 'repo-root (Pages main:/)' : scanRoot);

// 2. Negative self-tests using temporary simulated leak artifacts (cleaned up in finally)
const tmpBase = fs.mkdtempSync(path.join(os.tmpdir(), 'tenorio-leak-guard-'));
try {
  const simDraftDir = path.join(tmpBase, 'sim-draft');
  fs.mkdirSync(path.join(simDraftDir, 'docs', 'rascunho-interno'), { recursive: true });
  fs.writeFileSync(
    path.join(simDraftDir, 'docs', 'rascunho-interno', 'arrependimento-nao-publicar.md'),
    '# SIMULATED LEAK FIXTURE\n'
  );
  assert.throws(
    () => assertNoInternalDocLeaks(simDraftDir, 'simulated-draft-leak'),
    /Public leak guard failed/,
    'Expected guard to FAIL on simulated docs/rascunho-interno/arrependimento-nao-publicar.md leak'
  );

  const simChecklistDir = path.join(tmpBase, 'sim-checklist');
  fs.mkdirSync(path.join(simChecklistDir, 'docs'), { recursive: true });
  fs.writeFileSync(
    path.join(simChecklistDir, 'docs', 'checklist-lancamento.md'),
    '# SIMULATED CHECKLIST LEAK FIXTURE\n'
  );
  assert.throws(
    () => assertNoInternalDocLeaks(simChecklistDir, 'simulated-checklist-leak'),
    /Public leak guard failed/,
    'Expected guard to FAIL on simulated docs/checklist-lancamento.md leak'
  );

  const simCleanDir = path.join(tmpBase, 'sim-clean');
  fs.mkdirSync(simCleanDir, { recursive: true });
  fs.writeFileSync(path.join(simCleanDir, 'index.html'), '<!doctype html><title>ok</title>\n');
  assertNoInternalDocLeaks(simCleanDir, 'simulated-clean-artifact');
} finally {
  fs.rmSync(tmpBase, { recursive: true, force: true });
}

console.log(
  `OK: public leak guard passed (root=${path.relative(process.cwd(), scanRoot) || '.'} clean, 2 simulated leak fixtures rejected, 1 clean fixture accepted).`
);
