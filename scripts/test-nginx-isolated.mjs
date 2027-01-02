/**
 * [PT-BR]: Testes automatizados da configuração Nginx isolada e do empacotamento Pages (excluindo docs/ofertas-rascunho).
 * [EN-GB]: Automated tests for the isolated Nginx configuration and Pages packaging (excluding docs/ofertas-rascunho).
 * [AI-CTX]:
 * @llm-context: Standalone Node.js verifier at scripts/test-nginx-isolated.mjs run in CI (issue #132).
 * @llm-invariant: Zero network calls, zero root required, zero production Nginx reload; runs nginx -t when nginx binary is available.
 * @llm-security: Enforces Mozok headers, loopback-only bind, zero alias directives, 404 denies, and absence of docs/ofertas-rascunho in Pages artifact.
 */

import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import fs from 'node:fs';
import os from 'node:os';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

const isolatedConfPath = path.join(repoRoot, 'infra/nginx/isolated/pages-preview.conf');
const packagerPath = path.join(repoRoot, 'scripts/package-pages.mjs');

for (const filePath of [isolatedConfPath, packagerPath]) {
  assert.ok(fs.existsSync(filePath), `Expected file to exist: ${path.relative(repoRoot, filePath)}`);
}

const conf = fs.readFileSync(isolatedConfPath, 'utf8');
const packager = fs.readFileSync(packagerPath, 'utf8');

// 1. Trilingual Mozok headers
const mozokMarkers = ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:', '@llm-security:'];
for (const [label, content] of [
  ['isolated nginx config', conf],
  ['package-pages script', packager],
]) {
  for (const marker of mozokMarkers) {
    assert.ok(content.includes(marker), `Missing Mozok marker "${marker}" in ${label}`);
  }
}

// 2. Isolated Nginx security & structural invariants
const uncommented = conf.replace(/#.*$/gm, '');
assert.ok(uncommented.includes('listen 127.0.0.1:8088;'), 'Isolated config must listen only on 127.0.0.1:8088');
assert.ok(!/\balias\s+/m.test(uncommented), 'Isolated config must not use alias directives');
assert.ok(!/\blisten\s+(0\.0\.0\.0|\*|\[::\]|80|443)\b/m.test(uncommented), 'Isolated config must not bind public/wildcard ports');
assert.ok(uncommented.includes('server_tokens off;'), 'Isolated config must set server_tokens off');
assert.ok(uncommented.includes('location ^~ /docs/ofertas-rascunho/ { return 404; }'), 'Isolated config must deny /docs/ofertas-rascunho/ with 404');
assert.ok(uncommented.includes('location ^~ /docs/'), 'Isolated config must deny /docs/ with 404');
assert.ok(uncommented.includes('location ^~ /admin/'), 'Isolated config must deny /admin/ with 404');
assert.ok(uncommented.includes('location = /api/v1/mailflow'), 'Isolated config must deny /api/v1/mailflow with 404');
assert.ok(uncommented.includes('location ^~ /api/v1/mailflow/'), 'Isolated config must deny /api/v1/mailflow/ with 404');

// 3. Test Pages packaging into an ephemeral temp directory
const tmpDir = fs.mkdtempSync(path.join(os.tmpdir(), 'tenorio-pages-test-'));
try {
  execFileSync(process.execPath, [packagerPath, '--out', tmpDir], {
    cwd: repoRoot,
    stdio: 'pipe',
  });
  assert.ok(fs.existsSync(path.join(tmpDir, 'index.html')), 'Pages artifact must contain index.html');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'docs', 'ofertas-rascunho')), 'Pages artifact must NOT contain docs/ofertas-rascunho');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'docs')), 'Pages artifact must NOT contain docs/');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'backend')), 'Pages artifact must NOT contain backend/');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'infra')), 'Pages artifact must NOT contain infra/');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'curadoria-elogios.html')), 'Pages artifact must NOT contain curadoria-elogios.html');
  assert.ok(!fs.existsSync(path.join(tmpDir, 'piloto-inbound.html')), 'Pages artifact must NOT contain piloto-inbound.html');
} finally {
  fs.rmSync(tmpDir, { recursive: true, force: true });
}

// 4. Optional live syntax check via `nginx -t` when nginx is available in PATH
let nginxCheck = 'skipped (nginx binary not installed)';
try {
  execFileSync('nginx', ['-t', '-c', isolatedConfPath, '-e', '/tmp/tenorio-nginx-isolated-error.log'], {
    stdio: 'pipe',
  });
  nginxCheck = 'passed (nginx -t)';
} catch (err) {
  if (err && err.code === 'ENOENT') {
    nginxCheck = 'skipped (nginx binary not installed)';
  } else {
    throw new Error(`nginx -t failed on isolated config: ${err.stderr?.toString() || err.message}`);
  }
}

console.log(
  `OK: test-nginx-isolated passed (Mozok headers, loopback-only bind, 404 denies, docs/ofertas-rascunho excluded from Pages artifact, nginx -t: ${nginxCheck}).`
);
