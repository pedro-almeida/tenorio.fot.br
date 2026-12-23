#!/usr/bin/env node
/*
[PT-BR]: Gerador de traduções do site via MCP oficial DeepL (traduzir_deepl) para pt-BR, en-GB, uk, it e es.
[EN-GB]: Site translation builder calling the official DeepL MCP tool (traduzir_deepl) for pt-BR, en-GB, uk, it, and es.
[AI-CTX]:
@llm-context: Build-time translation script at scripts/build-i18n-deepl.mjs outputting assets/data/i18n.json and assets/js/i18n-data.js.
@llm-invariant: Strictly uses DeepL via Mriya MCP (traduzir_deepl); never substitutes another translator silently; never logs MCP_TOKEN; preserves BRL prices and proper names.
@llm-mcp: Calls https://mcp.espectroipe.com.br/mcp using process.env.MCP_TOKEN.
*/
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const repoRoot = path.resolve(__dirname, '..');
const MCP_URL = 'https://mcp.espectroipe.com.br/mcp';
const MCP_TOKEN = process.env.MCP_TOKEN;

if (!MCP_TOKEN) {
  console.error('ERROR: MCP_TOKEN environment variable is required for DeepL MCP translation.');
  process.exit(1);
}

const SOURCE_PT_BR = {
  'meta.title': 'Tenório Fotografias — Retratos com identidade e clareza no Cariri',
  'meta.description': 'Pedro Tenório, fotógrafo em Juazeiro do Norte, Crato e Barbalha. Retrato profissional, formatura, gestante e família com direção simples, preço aberto e privacidade. Pacotes a partir de R$ 299,90 no Pix.',
  'nav.services': 'Serviços',
  'nav.portfolio': 'Galeria',
  'nav.packages': 'Valores',
  'nav.quote': 'Orçamento',
  'nav.langLabel': 'Idioma',
  'hero.kicker': 'Pedro Tenório · Fotógrafo no Cariri',
  'hero.title': 'Retratos com identidade e clareza.',
  'hero.tagline': 'O que o olho esquece, a luz guarda.',
  'hero.lead': 'Fotografia autêntica em Juazeiro do Norte, Crato e Barbalha, com direção simples de postura, expressão e luz, preço aberto antes de fechar e privacidade respeitada.',
  'hero.ctaPrimary': 'Falar com Pedro',
  'hero.ctaSecondary': 'Ver ensaios',
  'services.kicker': 'Serviços e produtos',
  'services.title': 'Ensaios fotográficos para cada fase.',
  'service.retrato.title': 'Retrato profissional',
  'service.retrato.alt': 'Retrato profissional em fundo neutro de mulher de blusa preta sorrindo para a câmera',
  'service.formatura.title': 'Formatura',
  'service.formatura.alt': 'Arthur sorrindo de capelo preto e beca preta com jabô branco e laço azul, segurando o canudo de formatura da Universidade Federal do Cariri em primeiro plano',
  'service.gestante.title': 'Gestante e família',
  'service.gestante.alt': 'Casal sorrindo em ensaio gestante ao ar livre na grama sob luz dourada de fim de tarde',
  'portfolio.kicker': 'O olhar no Cariri',
  'portfolio.title': 'Trabalho real, gente real.',
  'portfolio.filter.all': 'Todos',
  'portfolio.filter.retrato': 'Retrato',
  'portfolio.filter.formatura': 'Formatura',
  'portfolio.filter.gestante': 'Gestante e família',
  'packages.kicker': 'Valores',
  'packages.title': 'Preço claro, sem surpresa.',
  'packages.extraNote': 'Foto extra tratada: R$ 10,00 por foto além do pacote.',
  'testimonials.kicker': 'Depoimentos',
  'testimonials.title': 'Relatos reais, somente com autorização.',
  'testimonials.lead': 'Apenas comentários reais do Instagram ou enviados após a entrega, publicados com autorização expressa de quem participou do ensaio.',
  'testimonials.empty': 'Nenhum depoimento autorizado publicado ainda. Esta seção exibe apenas relatos reais com autorização expressa.',
  'quote.kicker': 'Orçamento',
  'quote.title': 'Me conta a tua data.',
  'quote.submit': 'Enviar orçamento pelo WhatsApp',
  'contract.summary.title': 'Resumo do contrato',
  'linktree.pageTitle': 'Perfil público corporativo — Tenório Fotografias',
  'linktree.heading': 'Links e contato',
  'linktree.selfEditTitle': 'Painel de edição simples (desativado por padrão)',
  'linktree.selfEditNote': 'Disponível apenas para pacotes Completo e Premium mediante autorização expressa em contrato. Valor de manutenção pendente de aprovação do Pedro.',
  'a11y.toggle': 'Acessibilidade'
};

const TARGETS = [
  { key: 'en-GB', deepl: 'EN-GB' },
  { key: 'uk', deepl: 'UK' },
  { key: 'it', deepl: 'IT' },
  { key: 'es', deepl: 'ES' }
];

async function translateBatch(lines, targetLang, id) {
  const joined = lines.join('\n[[[SEP]]]\n');
  const res = await fetch(MCP_URL, {
    method: 'POST',
    headers: {
      Authorization: `Bearer ${MCP_TOKEN}`,
      'Content-Type': 'application/json',
      Accept: 'application/json, text/event-stream'
    },
    body: JSON.stringify({
      jsonrpc: '2.0',
      id,
      method: 'tools/call',
      params: {
        name: 'traduzir_deepl',
        arguments: {
          texto: joined,
          idioma_origem: 'PT',
          idioma_destino: targetLang
        }
      }
    })
  });
  if (!res.ok) {
    throw new Error(`DeepL MCP HTTP ${res.status} for ${targetLang}`);
  }
  const payload = await res.json();
  if (payload.error || payload.result?.isError) {
    throw new Error(`DeepL MCP error for ${targetLang}: ${JSON.stringify(payload.error || payload.result)}`);
  }
  const text = payload.result?.content?.[0]?.text;
  if (typeof text !== 'string' || !text.trim()) {
    throw new Error(`Empty DeepL MCP response for ${targetLang}`);
  }
  const parts = text.split(/\s*\[\[\[SEP\]\]\]\s*/);
  if (parts.length !== lines.length) {
    // Fallback to per-line DeepL calls if separator count shifted.
    const singleResults = [];
    for (let i = 0; i < lines.length; i += 1) {
      const oneRes = await fetch(MCP_URL, {
        method: 'POST',
        headers: {
          Authorization: `Bearer ${MCP_TOKEN}`,
          'Content-Type': 'application/json',
          Accept: 'application/json, text/event-stream'
        },
        body: JSON.stringify({
          jsonrpc: '2.0',
          id: id * 1000 + i,
          method: 'tools/call',
          params: {
            name: 'traduzir_deepl',
            arguments: {
              texto: lines[i],
              idioma_origem: 'PT',
              idioma_destino: targetLang
            }
          }
        })
      });
      if (!oneRes.ok) throw new Error(`DeepL MCP HTTP ${oneRes.status} for ${targetLang}[${i}]`);
      const oneJson = await oneRes.json();
      const oneText = oneJson.result?.content?.[0]?.text;
      if (typeof oneText !== 'string' || !oneText.trim()) {
        throw new Error(`Empty DeepL MCP response for ${targetLang}[${i}]`);
      }
      singleResults.push(oneText.trim());
    }
    return singleResults;
  }
  return parts.map((p) => p.trim());
}

const keys = Object.keys(SOURCE_PT_BR);
const values = keys.map((k) => SOURCE_PT_BR[k]);

const translations = { 'pt-BR': { ...SOURCE_PT_BR } };
let reqId = 10;
for (const target of TARGETS) {
  const translated = await translateBatch(values, target.deepl, reqId++);
  const map = {};
  for (let i = 0; i < keys.length; i += 1) {
    map[keys[i]] = translated[i];
  }
  translations[target.key] = map;
  console.log(`Translated ${keys.length} keys to ${target.key} via DeepL MCP.`);
}

const doc = {
  _mozok: [
    '[PT-BR]: Dicionário multilíngue do site gerado via DeepL MCP (traduzir_deepl) em pt-BR, en-GB, uk, it e es.',
    '[EN-GB]: Multilingual site dictionary generated via DeepL MCP (traduzir_deepl) in pt-BR, en-GB, uk, it, and es.',
    '[AI-CTX]: @llm-context: Generated i18n data at assets/data/i18n.json. | @llm-invariant: Every key exists and is non-empty in all 5 languages; BRL prices and proper names preserved; DeepL MCP provenance recorded. | @llm-ui: Powers client-side language switcher in assets/js/i18n.js.'
  ],
  meta: {
    provider: 'DeepL via Mriya MCP (traduzir_deepl)',
    sourceLanguage: 'pt-BR',
    languages: ['pt-BR', 'en-GB', 'uk', 'it', 'es'],
    generatedAt: new Date().toISOString()
  },
  translations
};

fs.writeFileSync(
  path.join(repoRoot, 'assets/data/i18n.json'),
  `${JSON.stringify(doc, null, 2)}\n`,
  'utf8'
);

const jsBanner = `/*
[PT-BR]: Dados multilíngues embutidos para uso estático no GitHub Pages (gerados via DeepL MCP).
[EN-GB]: Embedded multilingual dictionary for static GitHub Pages usage (generated via DeepL MCP).
[AI-CTX]:
@llm-context: Generated static data module at assets/js/i18n-data.js synced with assets/data/i18n.json.
@llm-invariant: Zero fetch dependency; all 5 languages (pt-BR, en-GB, uk, it, es) complete and non-empty.
@llm-ui: Consumed by assets/js/i18n.js.
*/
window.TENORIO_I18N_DATA = ${JSON.stringify(doc, null, 2)};
`;
fs.writeFileSync(path.join(repoRoot, 'assets/js/i18n-data.js'), jsBanner, 'utf8');
console.log('OK: Wrote assets/data/i18n.json and assets/js/i18n-data.js');
