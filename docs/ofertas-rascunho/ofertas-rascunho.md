<!--
[PT-BR]: RASCUNHO NÃO PUBLICADO — Espelho consolidado em Markdown das cinco ofertas em rascunho (Tenório Fotografia, Zorya, Svitanok, Svitlo e Pacote Local Combinado), com hipóteses de preços em três faixas, regras de desconto piloto e condições de validade.
[EN-GB]: UNPUBLISHED DRAFT (RASCUNHO) — Consolidated Markdown mirror of the five draft offers (Tenório Photography, Zorya, Svitanok, Svitlo, and Combined Local Package), with three-tier test pricing hypotheses, pilot discount rules, and validity conditions.
[AI-CTX]:
@llm-context: Consolidated Markdown draft at docs/ofertas-rascunho/ofertas-rascunho.md synchronized with docs/ofertas-rascunho/tabela-precos-teste.json and the five draft HTML pages.
@llm-invariant: Strictly RASCUNHO (unpublished, noindex, unlinked from production); test price hypotheses pending Pedro Tenório's approval; Mriya2 isolated systems only (no SSO, no shared session, Argon2id, Rust + PostgreSQL, no Docker).
@llm-governance: Zero payments, zero real gates, zero secrets, zero literal personal data, zero artificial urgency or deceptive copy.
-->

# RASCUNHO — Propostas de Ofertas e Hipóteses de Preços (Não Publicado)

> **AVISO LITERAL (`RASCUNHO`):** Este documento é um rascunho local não publicado (`noindex`, sem link na navegação de produção). Todos os valores abaixo são **hipóteses de teste para aprovação de Pedro Tenório** e não representam ofertas publicadas, cobranças ativas ou propostas vinculantes.
> **Fonte estruturada:** [`tabela-precos-teste.json`](tabela-precos-teste.json)

## 1. Tenório Fotografia — Pacotes de Sessão (`RASCUNHO`)

*Página HTML local:* [`tenorio-fotografia.html`](tenorio-fotografia.html)
*Referência:* Alinhado às faixas visíveis do catálogo estático (`Pix` com 10% sobre o valor-base em cartão; foto extra de referência: `R$ 15,00`). Fluxo de reserva pública permanece **desligado por padrão** (`BOOKING_PUBLIC_ENABLED=false`).

| Faixa | Valor no Pix (10% desc.) | Valor-base no Cartão | Piloto | Entregáveis principais |
| :--- | :--- | :--- | :--- | :--- |
| **Essencial** | R$ 301,41 | R$ 334,90 | Não aplicável | 20 fotos tratadas, direção leve sem pose forçada, galeria privada por token, opção de foto extra (R$ 15,00) |
| **Completo** | R$ 400,41 | R$ 444,90 | Não aplicável | 30 fotos tratadas + 5 de bônus (35 fotos), direção leve, galeria privada, consentimento de imagem explícito (`SIM`/`NÃO`) |
| **Premium** | R$ 503,91 | R$ 559,90 | Não aplicável | 40 fotos tratadas + 10 de bônus (50 fotos), sessão ampliada, galeria privada, atendimento humano direto com Pedro Tenório |

---

## 2. Zorya — Galeria Local de Clientes (`RASCUNHO`)

*Página HTML local:* [`zorya-galeria.html`](zorya-galeria.html)
*Fronteira Mriya2:* Sistema isolado em **Rust + PostgreSQL**, **sem Docker**, **sem SSO** e **sem sessão compartilhada**. Acesso de cliente por `X-Gallery-Token` revogável por galeria; operador com **Argon2id** e sessão isolada.

| Faixa | Valor no Pix (hipótese) | Valor-base no Cartão (hipótese) | Exemplo Piloto (-25% s/ cartão) | Entregáveis principais |
| :--- | :--- | :--- | :--- | :--- |
| **Básico Local** | R$ 495,00 | R$ 550,00 | R$ 412,50 | Instalação nativa local, `X-Gallery-Token`, exportação `selections.json`, remoção de EXIF e portão humano de publicação |
| **Profissional Local** | R$ 891,00 | R$ 990,00 | R$ 742,50 | Tudo do Básico + fila local de edição, controle de liberações de impressão (`print releases`) e sessão Argon2id + CSRF |
| **Estúdio Expandido** | R$ 1.485,00 | R$ 1.650,00 | R$ 1.237,50 | Tudo do Profissional + papéis locais (`owner`/`member`/`viewer`), onboarding com dados sintéticos e guia de backup PostgreSQL |

---

## 3. Svitanok — Fila Operacional de Trabalhos (`RASCUNHO`)

*Página HTML local:* [`svitanok-operacoes.html`](svitanok-operacoes.html)
*Fronteira Mriya2:* Sistema isolado em **Rust + PostgreSQL**, **sem Docker**, **sem SSO** e **sem sessão compartilhada**. Sessão própria (`svitanok_session`) com **Argon2id** e proteção CSRF.

| Faixa | Valor no Pix (hipótese) | Valor-base no Cartão (hipótese) | Exemplo Piloto (-25% s/ cartão) | Entregáveis principais |
| :--- | :--- | :--- | :--- | :--- |
| **Fila Essencial** | R$ 441,00 | R$ 490,00 | R$ 367,50 | Instalação nativa local, fila priorizada de trabalhos, entregas versionadas sem disparo automático externo |
| **Operação e Garantias** | R$ 801,00 | R$ 890,00 | R$ 667,50 | Tudo da Fila Essencial + janelas de garantia, comandos em lote idempotentes (`Idempotency-Key`) e trilha local sem PII |
| **Operação Completa** | R$ 1.341,00 | R$ 1.490,00 | R$ 1.117,50 | Tudo de Operação e Garantias + onboarding sintético, runbook de backup/rollback PostgreSQL e revisão de acessibilidade |

---

## 4. Svitlo — Caderno de Estudos Isolado (`RASCUNHO`)

*Página HTML local:* [`svitlo-estudos.html`](svitlo-estudos.html)
*Fronteira Mriya2:* Sistema isolado em **Rust + PostgreSQL**, **sem Docker**, **sem SSO** e **sem sessão compartilhada**. Autenticação própria com **Argon2id**, bloqueio de tentativas e suporte a segundo fator. **Acervo** com consentimento explícito de fontes, **Diálogo** com citações verificáveis e **Bancada**.

| Faixa | Valor no Pix (hipótese) | Valor-base no Cartão (hipótese) | Exemplo Piloto (-25% s/ cartão) | Entregáveis principais |
| :--- | :--- | :--- | :--- | :--- |
| **Caderno Individual** | R$ 351,00 | R$ 390,00 | R$ 292,50 | Instalação nativa local, Acervo com consentimento de fonte, Diálogo com citações verificáveis e Bancada (revisão espaçada e cadernos) |
| **Pesquisa Aprofundada** | R$ 711,00 | R$ 790,00 | R$ 592,50 | Tudo do Caderno Individual + quizzes, sínteses rastreáveis, acompanhamento de áudio e proteção Argon2id + 2FA |
| **Escritório Local** | R$ 1.251,00 | R$ 1.390,00 | R$ 1.042,50 | Tudo de Pesquisa Aprofundada + contas locais isoladas, onboarding LGPD de fontes consentidas e runbook de backup PostgreSQL |

---

## 5. Pacote Local Combinado — Suíte Mriya2 Isolada (`RASCUNHO`)

*Página HTML local:* [`pacote-local-combinado.html`](pacote-local-combinado.html)
*Fronteira Mriya2:* Implantação lado a lado de sistemas estritamente isolados — **sem SSO**, **sem sessão compartilhada**, **Argon2id** onde há senha, **Rust + PostgreSQL** nativos e **sem Docker**.

| Faixa | Valor no Pix (hipótese) | Valor-base no Cartão (hipótese) | Exemplo Piloto (-25% s/ cartão) | Sistemas isolados incluídos |
| :--- | :--- | :--- | :--- | :--- |
| **Estúdio Enxuto** | R$ 1.161,00 | R$ 1.290,00 | R$ 967,50 | Tenório (estático) + Zorya + Svitanok |
| **Estúdio Completo** | R$ 1.971,00 | R$ 2.190,00 | R$ 1.642,50 | Tenório + Zorya + Svitanok + Hedla (centavos inteiros) + Mistse (agenda interna) |
| **Suíte Mriya2 Completa** | R$ 2.601,00 | R$ 2.890,00 | R$ 2.167,50 | Estúdio Completo + Svitlo (Acervo, Diálogo e Bancada) + onboarding e runbook de rollback |

---

## 6. Regras de Desconto Piloto (`RASCUNHO`)

- **Teto de hipótese:** Até **25%** sobre o valor-base em cartão, aplicável apenas às ofertas de software local (`Zorya`, `Svitanok`, `Svitlo` e `Pacote Local Combinado`). Não se aplica aos pacotes de sessão fotográfica Tenório.
- **Não cumulatividade:** O desconto piloto **não acumula** com o desconto de 10% no Pix; aplica-se o maior benefício único aprovado por escrito por Pedro Tenório.
- **Limite de vagas piloto (hipótese):** Até 3 implantações piloto iniciais para validação técnica real (sem escassez artificial ou contagem regressiva).
- **Critérios objetivos:**
  1. Demonstração local prévia concluída com dados sintéticos.
  2. Aceite escrito de escopo piloto, arquitetura nativa Rust + PostgreSQL sem Docker e sistemas isolados sem SSO.
  3. Retorno técnico opcional e transparente (sem exigência de depoimento forçado ou cessão de imagem).
  4. Aprovação expressa de Pedro Tenório caso a caso antes de qualquer envio externo.

## 7. Condições de Validade (`RASCUNHO`)

- **Rascunho sem vínculo:** Nenhum valor acima é válido para contratação até aprovação explícita de Pedro Tenório.
- **Validade pós-aprovação (hipótese):** 15 dias corridos após emissão formal de proposta aprovada.
- **Transparência de meios de pagamento:** Sempre exibir lado a lado o valor no Pix e o valor-base no cartão, sem taxas ocultas.
- **Portões externos desligados:** `BOOKING_PUBLIC_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED`, `GOOGLE_CALENDAR_ENABLED` e `EXPIRATION_SWEEP_ENABLED` permanecem `false` por padrão.
- **Infraestrutura local:** A máquina local, energia e cópia física de backup permanecem sob controle do cliente; nuvem de terceiros não é obrigatória nem incluída por padrão.
