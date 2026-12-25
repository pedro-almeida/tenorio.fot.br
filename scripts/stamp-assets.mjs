#!/usr/bin/env node
/*
[PT-BR]: Carimba uma versão nova nos endereços de CSS, JavaScript e favicon das páginas, para o navegador buscar os arquivos novos sem Ctrl+F5, inclusive no celular.
[EN-GB]: Stamps a new version on CSS, JavaScript and favicon URLs in every page, so browsers fetch fresh files without Ctrl+F5, including on phones.
[AI-CTX]:
@llm-context: Release helper at scripts/stamp-assets.mjs, run before every site publish with a new version argument.
@llm-invariant: Only local assets/css, assets/js and favicon references in root HTML files are rewritten; external URLs and page content stay untouched.
@llm-workflow: Usage: node scripts/stamp-assets.mjs 20261225-1
*/
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const repoRoot = path.resolve(path.dirname(fileURLToPath(import.meta.url)), '..');
const version = process.argv[2];

if (!version || !/^[A-Za-z0-9][A-Za-z0-9._-]*$/.test(version)) {
  console.error('Usage: node scripts/stamp-assets.mjs <new-version>');
  console.error('Example: node scripts/stamp-assets.mjs 20261225-1');
  process.exit(1);
}

const assetPattern = /((?:href|src)=")(\/?assets\/(?:css|js)\/[^"?]+\.(?:css|js)|\/?assets\/img\/favicon\.(?:png|svg))(?:\?v=[^"]*)?(")/g;

let changedFiles = 0;
let stampedRefs = 0;

for (const name of fs.readdirSync(repoRoot).filter((entry) => entry.endsWith('.html')).sort()) {
  const filePath = path.join(repoRoot, name);
  const before = fs.readFileSync(filePath, 'utf8');
  const after = before.replace(assetPattern, (_match, prefix, assetPath, suffix) => {
    stampedRefs += 1;
    return `${prefix}${assetPath}?v=${version}${suffix}`;
  });
  if (after !== before) {
    fs.writeFileSync(filePath, after);
    changedFiles += 1;
    console.log(`stamped ${name}`);
  }
}

console.log(`OK: ${stampedRefs} asset references now use ?v=${version} (${changedFiles} files changed).`);
