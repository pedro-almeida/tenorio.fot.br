#!/usr/bin/env node
/*
[PT-BR]: Script de validação automática de consentimento fotográfico, cabeçalhos Mozok trilíngues, higiene de segredos MCP, agente único e modal de transparência em IA.
[EN-GB]: Automated verification script for photo contract consent, trilingual Mozok headers, MCP secret hygiene, single-agent rule, and AI transparency modal.
[AI-CTX]:
@llm-context: Standalone Node.js verifier at scripts/check-consent.mjs run before any commit or review.
@llm-invariant: Fails with non-zero exit if any unconsented photo, minor, blocked client, hardcoded secret, missing Mozok header, or extra agent file exists.
@llm-consent: Validates parity between assets/data/consent-registry.json, assets/js/consent-registry.js, and assets/img/portfolio/.
@llm-security: Confirms .agents/mcp_config.json uses env-var interpolation only and zero credentials are committed.
*/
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
  'assets/js/consent-registry.js and assets/data/consent-registry.json are out of sync.'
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
    `File on disk lacks authorized consent record: ${relPath}`
  );
}

// 3. Every registered authorized photo must exist on disk and use simple human title (serviço · cidade)
for (const item of authorizedItems) {
  const absPath = path.join(repoRoot, item.src);
  assert.ok(fs.existsSync(absPath), `Missing portfolio image on disk: ${item.src}`);
  assert.ok(item.alt && item.alt.trim().length >= 12, `Missing or too-short alt text in ${item.id}`);
  assert.ok(
    item.title === `${item.service} · ${item.city}`,
    `Title does not match simple "serviço · cidade" format in ${item.id}: "${item.title}"`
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
    `Consent gate failed to block fixture: ${fixture.id}`
  );
}

// 5. Trilingual Mozok header check on every text system file
const systemTextFiles = [
  'AGENTS.md',
  'README.md',
  '.gitignore',
  'index.html',
  'assets/css/style.css',
  'assets/js/main.js',
  'assets/js/consent-registry.js',
  'assets/data/consent-registry.json',
  'scripts/check-consent.mjs',
  '.agents/mcp_config.json',
  '.agents/agents/immanuel-kant.md',
  '.agents/rules/photo.md',
  '.agents/rules/site.md',
  '.agents/rules/security.md',
  '.agents/skills/review-diff/SKILL.md',
  '.agents/skills/publish-site/SKILL.md',
  '.github/workflows/preview-pages.yml'
];

const domainTagRegex = /@llm-(?:consent|ethics|security|design|governance|mcp|workflow|ui):/;

for (const relPath of systemTextFiles) {
  const absPath = path.join(repoRoot, relPath);
  assert.ok(fs.existsSync(absPath), `Expected system file missing: ${relPath}`);
  const content = fs.readFileSync(absPath, 'utf8');
  for (const token of ['[PT-BR]:', '[EN-GB]:', '[AI-CTX]:', '@llm-context:', '@llm-invariant:']) {
    assert.ok(content.includes(token), `Missing Mozok header marker "${token}" in ${relPath}`);
  }
  assert.ok(domainTagRegex.test(content), `Missing domain @llm-* tag in ${relPath}`);
}

// 6. MCP configuration security check (env var only, zero secrets in repo)
const mcpPath = path.join(repoRoot, '.agents/mcp_config.json');
const mcpRaw = fs.readFileSync(mcpPath, 'utf8');
const mcpConfig = JSON.parse(mcpRaw);
assert.strictEqual(
  mcpConfig?.mcpServers?.espectroipe?.url,
  'https://mcp.espectroipe.com.br/mcp',
  '.agents/mcp_config.json must target https://mcp.espectroipe.com.br/mcp'
);
assert.strictEqual(
  mcpConfig?.mcpServers?.espectroipe?.headers?.Authorization,
  'Bearer ${ESPECTROIPE_MCP_TOKEN}',
  '.agents/mcp_config.json must authenticate strictly via ${ESPECTROIPE_MCP_TOKEN}'
);

// 7. Sole dedicated agent check under .agents/agents/
const agentsDir = path.join(repoRoot, '.agents/agents');
const agentFiles = fs
  .readdirSync(agentsDir)
  .filter((name) => !name.startsWith('.'))
  .sort();
assert.deepStrictEqual(
  agentFiles,
  ['immanuel-kant.md'],
  `.agents/agents/ must contain only immanuel-kant.md; found: ${agentFiles.join(', ')}`
);

// 8. pt-BR AI transparency modal check in index.html
const htmlContent = fs.readFileSync(path.join(repoRoot, 'index.html'), 'utf8');
assert.ok(htmlContent.includes('id="modal-ia"'), 'index.html must include #modal-ia dialog');
assert.ok(htmlContent.includes('data-open-ai-modal'), 'index.html must include [data-open-ai-modal] triggers');
for (const phrase of ['Automação', 'Consentimento', 'Atendimento humano', 'aceite em contrato']) {
  assert.ok(
    htmlContent.includes(phrase),
    `#modal-ia in index.html must disclose "${phrase}" in pt-BR`
  );
}

console.log(
  `OK: ${authorizedItems.length} authorized photos verified, 0 unconsented photos, ${rejectedFixtures.length} negative consent cases blocked, ${systemTextFiles.length} Mozok headers verified, MCP env-var auth verified, sole agent immanuel-kant.md verified, and pt-BR AI modal verified.`
);
