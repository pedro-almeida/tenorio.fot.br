<!--
[PT-BR]: RASCUNHO NÃO PUBLICADO — Índice local das páginas de oferta em rascunho e da tabela de hipóteses de preços para revisão de Pedro Tenório.
[EN-GB]: UNPUBLISHED DRAFT (RASCUNHO) — Local index of draft offer pages and test pricing hypotheses table pending Pedro Tenório's approval.
[AI-CTX]:
@llm-context: Local index at docs/ofertas-rascunho/README.md for unpublished draft offer pages and test pricing JSON on branch feat/ofertas_precos_rascunho.
@llm-invariant: Strictly RASCUNHO, noindex, never linked from production navigation (index.html, 404.html, sitemap.xml); zero payments, zero real gates, zero personal data, zero secrets.
@llm-governance: Enforces Mriya2 isolation (no SSO, no shared session, Argon2id, Rust + PostgreSQL, no Docker) and requires Pedro Tenório's explicit approval before any publication or external quote.
-->

# RASCUNHO — Ofertas Locais e Tabela de Preços de Teste (Não Publicado)

> **STATUS: RASCUNHO INTERNO (`noindex`, não vinculado à navegação de produção).**
> Todos os preços e faixas desta pasta são **hipóteses de teste** para revisão e aprovação expressa de **Pedro Tenório**. Nada aqui constitui oferta pública, cobrança ativa ou proposta comercial enviada a terceiros.

## Arquivos deste rascunho

- **Tabela de preços de teste (JSON):** [`tabela-precos-teste.json`](tabela-precos-teste.json) — 5 ofertas, 3 faixas por oferta em centavos inteiros (`BRL`), regras de desconto piloto e condições de validade.
- **Resumo consolidado em Markdown:** [`ofertas-rascunho.md`](ofertas-rascunho.md) — espelho literal em Markdown das 5 ofertas, faixas, descontos piloto e condições de validade.
- **Páginas locais em HTML (`noindex, nofollow`, Modelo B P&B):**
  1. [`tenorio-fotografia.html`](tenorio-fotografia.html) — Tenório Fotografia (Pacotes de Sessão)
  2. [`zorya-galeria.html`](zorya-galeria.html) — Zorya (Galeria Local de Clientes)
  3. [`svitanok-operacoes.html`](svitanok-operacoes.html) — Svitanok (Fila Operacional de Trabalhos)
  4. [`svitlo-estudos.html`](svitlo-estudos.html) — Svitlo (Caderno de Estudos Isolado)
  5. [`pacote-local-combinado.html`](pacote-local-combinado.html) — Pacote Local Combinado (Suíte Mriya2 Isolada)
- **Estilo local escopado:** [`rascunho.css`](rascunho.css)

## Travas de Governança e Regras Mriya2

- **Isolamento estrito:** Sistemas isolados apenas; sem SSO, sem sessão compartilhada, **Argon2id** onde há senha, **Rust + PostgreSQL** nativos e **sem Docker**.
- **Sem vínculo de produção:** Nenhum link em `index.html`, `404.html`, `sitemap.xml` ou páginas públicas aponta para `docs/ofertas-rascunho/`.
- **Sem portões reais ou dados pessoais:** Zero links de pagamento, zero formulários ativos de envio externo, zero chaves/segredos, zero dados pessoais literais e zero fotografias de clientes.
- **Aprovação obrigatória:** Qualquer publicação, ajuste de preço, envio externo ou ativação de portão depende de aprovação explícita de Pedro Tenório e revisão deontológica de `immanuel-kant`.
