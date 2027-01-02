/**
 * [PT-BR]: Script de empacotamento estático para Pages que copia apenas arquivos públicos e exclui explicitamente docs/ofertas-rascunho.
 * [EN-GB]: Static Pages packaging script that copies only public files and explicitly excludes docs/ofertas-rascunho.
 * [AI-CTX]:
 * @llm-context: Standalone Node.js packager at scripts/package-pages.mjs (issue #132); zero npm dependencies.
 * @llm-invariant: Uses an explicit public allowlist and fails closed if any file under docs/ofertas-rascunho appears in the output artifact.
 * @llm-security: Excludes docs/ofertas-rascunho, docs/, backend/, infra/, scripts/, .agents/, .github/, .git/, and non-public root HTML pilots.
 */

import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');

const args = process.argv.slice(2);
const outIdx = args.indexOf('--out');
const outDir = path.resolve(
  outIdx !== -1 && args[outIdx + 1] ? args[outIdx + 1] : path.join(repoRoot, 'dist', 'pages')
);

const PUBLIC_FILES = [
  'index.html',
  '404.html',
  'galeria.html',
  'linktree.html',
  'privacidade.html',
  'termos.html',
  'svitanok.html',
  'svitlo.html',
  'robots.txt',
  'sitemap.xml',
  'CNAME',
  '.nojekyll',
];

const PUBLIC_DIRS = ['assets', '.well-known'];

const EXCLUDED_PREFIXES = [
  'docs/ofertas-rascunho',
  'docs/',
  'backend/',
  'infra/',
  'scripts/',
  '.agents/',
  '.github/',
  '.git/',
  'cloudflare/',
];

function copyDirRecursive(src, dest) {
  fs.mkdirSync(dest, { recursive: true });
  for (const entry of fs.readdirSync(src, { withFileTypes: true })) {
    const srcPath = path.join(src, entry.name);
    const destPath = path.join(dest, entry.name);
    const rel = path.relative(repoRoot, srcPath).replaceAll(path.sep, '/');
    if (EXCLUDED_PREFIXES.some((prefix) => rel === prefix || rel.startsWith(prefix))) {
      continue;
    }
    if (entry.isDirectory()) {
      copyDirRecursive(srcPath, destPath);
    } else if (entry.isFile()) {
      fs.copyFileSync(srcPath, destPath);
    }
  }
}

function listAllFiles(dir, base = dir) {
  const results = [];
  for (const entry of fs.readdirSync(dir, { withFileTypes: true })) {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) {
      results.push(...listAllFiles(full, base));
    } else {
      results.push(path.relative(base, full).replaceAll(path.sep, '/'));
    }
  }
  return results;
}

fs.rmSync(outDir, { recursive: true, force: true });
fs.mkdirSync(outDir, { recursive: true });

for (const file of PUBLIC_FILES) {
  const src = path.join(repoRoot, file);
  if (fs.existsSync(src)) {
    fs.copyFileSync(src, path.join(outDir, file));
  }
}

for (const dir of PUBLIC_DIRS) {
  const src = path.join(repoRoot, dir);
  if (fs.existsSync(src)) {
    copyDirRecursive(src, path.join(outDir, dir));
  }
}

const packagedFiles = listAllFiles(outDir);
const forbiddenHits = packagedFiles.filter(
  (rel) =>
    rel.includes('ofertas-rascunho') ||
    rel.startsWith('docs/') ||
    rel.startsWith('backend/') ||
    rel.startsWith('infra/') ||
    rel.startsWith('scripts/') ||
    rel.startsWith('.agents/') ||
    rel.startsWith('.github/') ||
    rel === 'curadoria-elogios.html' ||
    rel === 'piloto-inbound.html'
);

if (forbiddenHits.length > 0) {
  console.error(`ERROR: Forbidden files found in Pages package: ${forbiddenHits.join(', ')}`);
  process.exit(1);
}

console.log(
  `OK: Packaged ${packagedFiles.length} public files into ${path.relative(repoRoot, outDir)} (docs/ofertas-rascunho explicitly excluded).`
);
