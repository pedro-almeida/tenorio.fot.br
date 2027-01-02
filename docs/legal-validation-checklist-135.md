<!--
[PT-BR]: Checklist interno de validação jurídica rastreável à issue #135 e à issue #174, sem dados não verificados e sem alteração de textos legais publicados.
[EN-GB]: Internal legal validation checklist traceable to issue #135 and issue #174, containing zero unverified claims and zero changes to published legal text.
[AI-CTX]:
@llm-context: Internal checklist at docs/legal-validation-checklist-135.md supporting issue #174 and referencing open blocker issue #135.
@llm-invariant: Zero invented data, zero personal/sensitive legal data, zero published legal clauses modified; unverified or lawyer-dependent items are explicitly marked Pendente.
@llm-governance: Does not close #135 or any existing issue; public launch remains blocked until lawyer opinion, Pedro literal approval, and identical publication are recorded.
-->

# Checklist de Validação Jurídica — Referência #135 (Issue #174)

> **Escopo:** Documento interno de conferência e rastreabilidade criado para atender à issue **#174**, com referência à issue **#135** (`docs(legal): revisar pacote jurídico e aviso de desenvolvimento`).
>
> **Limites:** Este arquivo **não** contém texto jurídico final, **não** altera cláusulas ou páginas legais publicadas (`privacidade.html`, `termos.html`, `index.html`) e **não** fecha a issue **#135** nem qualquer outra issue existente.
>
> **Regra de evidência:** Nenhum dado não verificado é registrado como fato. Itens que dependem de informação externa ou parecer jurídico estão marcados explicitamente como **Pendente (a confirmar)**.

## 1. Critérios de Aceite da Issue #135 (Bloqueio de Lançamento Público)

| # | Item | Status | Fonte / Evidência | Observação |
| :--- | :--- | :--- | :--- | :--- |
| 1.1 | Parecer jurídico registrado | **Pendente** | Issue `#135` (`Aceite`) | Nenhum parecer jurídico anexado ou referenciado no repositório ou nas issues `#135` e `#174`. A confirmar após revisão por advogado. |
| 1.2 | Texto literal do aviso de desenvolvimento aprovado por Pedro | **Pendente** | Issue `#135` (`Objetivo` e `Aceite`) | Aguarda aprovação literal explícita de Pedro antes de qualquer publicação. |
| 1.3 | Publicação idêntica ao texto aprovado | **Pendente** | Issue `#135` (`Aceite`) | Depende da conclusão dos itens 1.1 e 1.2. Nenhuma cláusula ou aviso foi alterado neste PR. |
| 1.4 | Lançamento público liberado | **Pendente** | Issue `#135` (`Bloqueia lançamento público.`) | Permanece bloqueado enquanto os itens 1.1–1.3 não forem concluídos e verificados. |

## 2. Inventário Técnico-Legal do Repositório (Somente Fatos Verificados)

| # | Item | Status | Fonte / Evidência | Observação |
| :--- | :--- | :--- | :--- | :--- |
| 2.1 | Páginas legais base existentes (`privacidade.html`, `termos.html`) | **Verificado** | `privacidade.html`, `termos.html` (`main` em `5e567be`) | Existem no repositório e não foram alteradas por este PR. Conteúdo jurídico final depende de revisão da `#135`. |
| 2.2 | Seções estruturais presentes em `privacidade.html` | **Verificado** | `privacidade.html` linhas 61–97 | Títulos verificados: `1. Identificação`, `2. Quais dados são tratados no site público`, `3. Portfólio, consentimento e menores de idade`, `4. Compartilhamento técnico`, `5. Uso de automação e inteligência artificial`. Validação jurídica do conteúdo: **Pendente**. |
| 2.3 | Seções estruturais presentes em `termos.html` | **Verificado** | `termos.html` linhas 61–81 | Títulos verificados: `1. Identificação`, `2. Objeto e funcionamento do site`, `3. Preços e formas de pagamento`, `4. Propriedade intelectual`, `5. Privacidade`. Validação jurídica do conteúdo: **Pendente**. |
| 2.4 | Invariante de ausência de dados cadastrais/sensíveis inventados no front-end | **Verificado** | Cabeçalho Mozok de `privacidade.html` e `termos.html` (`@llm-invariant`) | Registra ausência de CNPJ, endereço, contato, SLA ou marcadores `[PENDENTE: ...]` no front-end e ausência de trackers/`innerHTML`. |
| 2.5 | Portfólio restrito a fotos autorizadas e sem EXIF | **Verificado** | `node scripts/check-consent.mjs` (exit code 0) | Confirmou `12 authorized photos verified (A01, A03-A12; A02 excluded)`, `0 unconsented photos`, `EXIF-free <=1080px WebP verified` e `11 negative consent cases blocked`. |
| 2.6 | Gates externos em estado default-OFF | **Verificado** | `docs/AGENT_CONTEXT.md` §1 e `node scripts/test-compliance-flags.mjs` (exit code 0) | `BOOKING_PUBLIC_ENABLED=false`, `AUTENTIQUE_ENABLED=false`, `INFINITEPAY_ENABLED=false`, `GOOGLE_CALENDAR_ENABLED=false`, `EXPIRATION_SWEEP_ENABLED=false`, `CORPORATE_LINKTREE_ENABLED=false`. Não foram alterados por este PR. |
| 2.7 | Formulário público de orçamento sem backend/e-mail público | **Verificado** | `AGENTS.md` §1 e `node scripts/check-consent.mjs` | `#form-orcamento` opera via WhatsApp deep-link client-side (`SITE_CONFIG`) com zero requisições de backend e sem e-mail público exposto. |
| 2.8 | Cabeçalhos trilíngues Mozok e checagens de acessibilidade | **Verificado** | `node scripts/check-consent.mjs` (exit code 0) | Confirmou `57 Mozok headers verified` e `10 HTML pages passed a11y landmarks/labels/alt/consent checks`. |

## 3. Itens Dependentes de Validação Jurídica ou Dados Externos

| # | Item | Status | Fonte / Evidência | Observação |
| :--- | :--- | :--- | :--- | :--- |
| 3.1 | Qualificação formal da controladora/responsável (CNPJ/CPF, endereço, canal oficial de encarregado/DPO) | **Pendente** | `privacidade.html` §1 (`1. Identificação`), `termos.html` §1 (`1. Identificação`) | Dados não presentes no front-end por regra do repositório e não inventados aqui. A confirmar com Pedro e advogado. |
| 3.2 | Base legal, retenção e direitos dos titulares (LGPD) para site público e futuro agendamento | **Pendente** | Issue `#135`, `privacidade.html` §§2–5 | Requer validação por advogado antes de publicação definitiva ou ativação de gates de agendamento. |
| 3.3 | Redação jurídica de termos comerciais, preços, pagamento, cancelamento e propriedade intelectual | **Pendente** | Issue `#135`, `termos.html` §§2–4 | Requer validação por advogado. Nenhuma cláusula criada ou alterada neste PR. |
| 3.4 | Revisão jurídica do aviso de desenvolvimento e da transparência de automação/IA | **Pendente** | Issue `#135`, `privacidade.html` §5 | Aguarda parecer jurídico e aprovação literal de Pedro. |
| 3.5 | Contratos e fluxo de assinatura digital (`Autentique`) e pagamento (`InfinitePay`) | **Não aplicável** (no estado atual com gates OFF) / **Pendente** (antes de ativar) | `docs/AGENT_CONTEXT.md` §1 (`AUTENTIQUE_ENABLED=false`, `INFINITEPAY_ENABLED=false`) | Gates permanecem desligados; validação jurídica completa será obrigatória antes de qualquer ativação. |

## 4. Rastreabilidade e Limites Operacionais Deste PR

- **Issue de origem:** `#174` (`docs(legal): checklist de validação da #135 sem dado não verificado`)
- **Issue de referência (mantida aberta):** `#135` (`docs(legal): revisar pacote jurídico e aviso de desenvolvimento`)
- **Fora de escopo:** PR `#186`, DNS, deploy, alteração de gates/configurações de gates, alteração de textos legais publicados, fechamento de issues existentes.
