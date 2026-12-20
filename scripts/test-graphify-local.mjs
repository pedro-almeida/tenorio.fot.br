#!/usr/bin/env node
/*
[PT-BR]: Testes sintéticos locais e de CI para o helper isolado scripts/graphify-local.sh (sem downloads, sem rede, sem artefatos no Git).
[EN-GB]: Synthetic local and CI tests for the isolated scripts/graphify-local.sh helper (zero downloads, zero network, zero committed artefacts).
[AI-CTX]:
@llm-context: Pure Node.js synthetic test suite at scripts/test-graphify-local.mjs verifying the Graphify CLI wrapper contract and .gitignore hygiene.
@llm-invariant: Must run offline with zero pip/package downloads; verifies exact pin graphifyy==0.9.132, Mozok headers, disallowed mode/flag rejection, unsafe path blocking, missing-graph guidance, and exact literal fallback search.
@llm-security: Confirms global/hook/Obsidian/MCP/skill modes are refused before any venv or network access.
*/
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const repoRoot = path.resolve(__dirname, '..');
const helperPath = path.join(repoRoot, 'scripts/graphify-local.sh');

function runHelper(args, extraEnv = {}) {
  return spawnSync(helperPath, args, {
    cwd: repoRoot,
    encoding: 'utf8',
    env: { ...process.env, ...extraEnv }
  });
}

// 1. Helper exists and is executable
assert.ok(fs.existsSync(helperPath), 'Missing scripts/graphify-local.sh');
fs.accessSync(helperPath, fs.constants.X_OK);

// 2. Exact pinned version present, no unsafe installers in script
const helperSrc = fs.readFileSync(helperPath, 'utf8');
assert.ok(
  helperSrc.includes('PINNED_PKG="graphifyy==0.9.132"'),
  'scripts/graphify-local.sh must pin graphifyy==0.9.132 exactly'
);
for (const forbidden of [
  /pip install(?! --no-cache-dir --quiet "\$\{PINNED_PKG\}")/,
  /npm install -g/,
  /graphify install/,
  /graphify antigravity install/,
  /graphify hook install/
]) {
  assert.ok(!forbidden.test(helperSrc), `Forbidden command pattern ${forbidden} found in scripts/graphify-local.sh`);
}

// 3. Trilingual Mozok headers on all Graphify-related files
const domainTagRegex = /@llm-(?:consent|ethics|security|design|governance|mcp|workflow|ui):/;
for (const relPath of [
  'scripts/graphify-local.sh',
  'scripts/test-graphify-local.mjs',
  'docs/graphify-local.md',
  'docs/graphify-audit-benchmark.md',
  '.gitignore'
]) {
  const absPath = path.join(repoRoot, relPath);
  assert.ok(fs.existsSync(absPath), `Missing file: ${relPath}`);
  const content = fs.readFileSync(absPath, 'utf8');
  for (const marker of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(marker), `Missing Mozok header marker "${marker}" in ${relPath}`);
  }
  assert.ok(domainTagRegex.test(content), `Missing domain @llm-* tag in ${relPath}`);
}

// 4. .gitignore covers Graphify local artefacts
const gitignore = fs.readFileSync(path.join(repoRoot, '.gitignore'), 'utf8');
for (const entry of ['graphify-out/', '.graphify/', '.graphify-venv/', 'GRAPH_REPORT.md']) {
  assert.ok(
    gitignore.split(/\r?\n/).includes(entry),
    `.gitignore must include "${entry}"`
  );
}

// 5. help and status work offline with exit 0
const helpRes = runHelper(['help']);
assert.strictEqual(helpRes.status, 0, `help failed: ${helpRes.stderr}`);
assert.ok(helpRes.stdout.includes('search <literal>'), 'help must document search fallback');

const statusRes = runHelper(['status'], {
  GRAPHIFY_VENV: path.join(os.tmpdir(), `graphify-ci-venv-${process.pid}`),
  GRAPHIFY_OUT: path.join(os.tmpdir(), `graphify-ci-out-${process.pid}`)
});
assert.strictEqual(statusRes.status, 0, `status failed: ${statusRes.stderr}`);
assert.ok(statusRes.stdout.includes('graphifyy==0.9.132'), 'status must report pinned version');

// 6. Disallowed commands and flags are rejected with exit != 0
for (const cmd of ['install', 'hook', 'antigravity', 'mcp', 'obsidian', 'skill', 'add', 'llm']) {
  const res = runHelper([cmd]);
  assert.notStrictEqual(res.status, 0, `Expected disallowed command "${cmd}" to fail`);
  assert.match(res.stderr, /disallowed command/i, `Expected clear rejection message for "${cmd}"`);
}
for (const flag of ['--obsidian', '--mcp', '--hook', '--global']) {
  const res = runHelper(['status', flag]);
  assert.notStrictEqual(res.status, 0, `Expected disallowed flag "${flag}" to fail`);
  assert.match(res.stderr, /disallowed flag/i, `Expected clear rejection message for "${flag}"`);
}

// 7. Unsafe GRAPHIFY_OUT paths are rejected
for (const badOut of ['/', path.join(repoRoot, '.git')]) {
  const res = runHelper(['status'], { GRAPHIFY_OUT: badOut });
  assert.notStrictEqual(res.status, 0, `Expected unsafe GRAPHIFY_OUT="${badOut}" to fail`);
  assert.match(res.stderr, /refusing/i, `Expected refusal message for unsafe GRAPHIFY_OUT="${badOut}"`);
}

// 8. Query before build gives actionable error offline (no download)
const missingOut = path.join(os.tmpdir(), `graphify-ci-missing-${process.pid}`);
const queryRes = runHelper(['query', 'AppState'], { GRAPHIFY_OUT: missingOut });
assert.notStrictEqual(queryRes.status, 0, 'query without graph.json must fail');
assert.match(queryRes.stderr, /build/i, 'query failure must guide user to run build');

// 9. Exact-literal fallback search works on repo and synthetic fixture
const searchSelf = runHelper(['search', 'graphifyy==0.9.132', 'scripts/graphify-local.sh']);
assert.strictEqual(searchSelf.status, 0, `search failed: ${searchSelf.stderr}`);
assert.ok(searchSelf.stdout.includes('graphifyy==0.9.132'), 'search output must include exact match');

const tmpFixtureDir = fs.mkdtempSync(path.join(os.tmpdir(), 'graphify-search-fixture-'));
try {
  const fixtureFile = path.join(tmpFixtureDir, 'sample.txt');
  const needle = 'X-Synthetic-Header-Token-42';
  fs.writeFileSync(fixtureFile, `line-one\nheader: ${needle}\nline-three\n`, 'utf8');
  const fixtureRes = runHelper(['search', needle, tmpFixtureDir]);
  assert.strictEqual(fixtureRes.status, 0, `fixture search failed: ${fixtureRes.stderr}`);
  assert.ok(fixtureRes.stdout.includes(needle), 'fixture search must match exact synthetic literal');
} finally {
  fs.rmSync(tmpFixtureDir, { recursive: true, force: true });
}

console.log(
  'OK: scripts/graphify-local.sh verified (pinned graphifyy==0.9.132, Mozok headers, .gitignore hygiene, disallowed modes/flags blocked, unsafe paths blocked, offline missing-graph guidance, exact literal search fallback).'
);
