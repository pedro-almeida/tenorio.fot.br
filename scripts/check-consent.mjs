#!/usr/bin/env node
import fs from 'node:fs';
import path from 'node:path';
import assert from 'node:assert/strict';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const __filename = fileURLToPath(import.meta.url);
const __dirname = path.dirname(__filename);
const require = createRequire(import.meta.url);

const repoRoot = path.resolve(__dirname, '..');
const jsonPath = path.join(repoRoot, 'assets/data/consent-registry.json');
const portfolioDir = path.join(repoRoot, 'assets/img/portfolio');
const consent = require(path.join(repoRoot, 'assets/js/consent-registry.js'));

const jsonRegistry = JSON.parse(fs.readFileSync(jsonPath, 'utf8'));

// 1. JSON and JS registries must stay identical
assert.deepStrictEqual(
  consent.items,
  jsonRegistry.items,
  'assets/js/consent-registry.js e assets/data/consent-registry.json estão fora de sincronia.'
);

// 2. Every file in assets/img/portfolio/ must exist in the registry and pass consent check
const filesOnDisk = fs
  .readdirSync(portfolioDir)
  .filter((name) => !name.startsWith('.'))
  .sort();

const authorizedItems = consent.filterAuthorizedPortfolio(consent.items, 'todos');
const authorizedPaths = new Set(authorizedItems.map((item) => item.src));

for (const fileName of filesOnDisk) {
  const relPath = `assets/img/portfolio/${fileName}`;
  assert.ok(
    authorizedPaths.has(relPath),
    `Arquivo em disco sem registro autorizado de consentimento: ${relPath}`
  );
}

// 3. Every registered authorized photo must exist on disk and use simple human title (serviço · cidade)
for (const item of authorizedItems) {
  const absPath = path.join(repoRoot, item.src);
  assert.ok(fs.existsSync(absPath), `Arquivo ausente no disco: ${item.src}`);
  assert.ok(item.alt && item.alt.trim().length >= 12, `Texto alt ausente ou curto demais em ${item.id}`);
  assert.ok(
    item.title === `${item.service} · ${item.city}`,
    `Título fora do padrão simples "serviço · cidade" em ${item.id}: "${item.title}"`
  );
}

// 4. Negative tests: unconsented, unsigned, minors, and blocked clients MUST be rejected automatically
const rejectedFixtures = [
  {
    id: 'sem-aceite',
    client: 'Cliente Teste',
    contractSigned: true,
    marketingConsent: false,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'sem-contrato',
    client: 'Cliente Teste',
    contractSigned: false,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'crianca-bloqueada',
    client: 'Ensaio Infantil',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: true,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'dayane-bloqueada',
    client: 'Dayane Holanda',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'carla-bloqueada',
    client: 'Carla Luiza',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'magda-bloqueada',
    client: 'Magda',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  },
  {
    id: 'agna-bloqueada',
    client: 'Agna Sabrina',
    contractSigned: true,
    marketingConsent: true,
    containsMinor: false,
    src: 'assets/img/portfolio/retrato-rafaela-pb.webp'
  }
];

for (const fixture of rejectedFixtures) {
  assert.strictEqual(
    consent.isAuthorizedForPortfolio(fixture),
    false,
    `Portão de consentimento falhou ao bloquear: ${fixture.id}`
  );
}

console.log(
  `OK: ${authorizedItems.length} fotos autorizadas verificadas em disco, 0 fotos sem aceite, ${rejectedFixtures.length} casos negativos bloqueados automaticamente.`
);
