<!--
[PT-BR]: Auditoria pré-lançamento de 35 itens e inventário factual de terceiros, SDKs, analytics e licenças do repositório tenorio.fot.br.
[EN-GB]: Pre-launch 35-item audit and factual third-party, SDK, analytics, and license inventory for tenorio.fot.br.
[AI-CTX]:
@llm-context: Launch readiness audit at docs/checklist-lancamento.md covering static site and Rust backend.
@llm-invariant: Never invents legal compliance; every status is backed by verifiable repo paths or verified absence; unapproved data uses explicit [PENDENTE: ...] placeholders.
@llm-governance: Records exact audit counts, factual third-party/license inventory, and pending approvals for Pedro and a licensed lawyer.
-->

# Checklist de Pré-Lançamento — 35 Itens (`tenorio.fot.br`)

> **Aviso obrigatório:** Este documento é um rascunho técnico e organizacional baseado exclusivamente na inspeção do repositório `pedro-almeida/tenorio.fot.br`. **Este documento não constitui consultoria jurídica** e não atesta conformidade legal com a LGPD, o Código de Defesa do Consumidor (CDC), o Marco Civil da Internet, o ECA Digital ou a LBI. Todos os textos legais, regras comerciais e definições operacionais exigem aprovação expressa de Pedro Tenório e **revisão por advogado(a) habilitado(a) antes do lançamento**.

---

## Resumo por Status

| Status | Quantidade | Critério |
| --- | ---: | --- |
| `Já existe` | 14 | Verificado no repositório com arquivo, rota ou comando executável |
| `Falta` | 4 | Ausência verificada no repositório; requer implementação ou documentação |
| `Não se aplica` | 6 | Verificado que o recurso/fluxo não existe na arquitetura atual |
| `Aguardando aprovação` | 11 | Depende de aprovação de Pedro (dados/regras) e/ou revisão jurídica |
| **Total** | **35** | **100% dos itens auditados** |

---

## Auditoria Completa (35 Itens)

### Bloco 1: Dados e Privacidade (LGPD, Marco Civil, ECA Digital)

| # | Item | Status | Evidência no repositório | Próximo passo / Bloqueio |
| --- | --- | --- | --- | --- |
| 01 | Política de Privacidade acessível e em linguagem simples | `Aguardando aprovação` | Rascunho criado em `privacidade.html` com banner `RASCUNHO — PENDENTE DE REVISÃO JURÍDICA` e link no rodapé de `index.html`; antes não havia página dedicada (apenas `#modal-ia` em `index.html`). | Aprovar razão social, endereço e contato em `privacidade.html` e submeter à revisão jurídica. |
| 02 | Termos de Uso com caixa "Li e aceito" desmarcada por padrão | `Aguardando aprovação` | Rascunho criado em `termos.html` e vinculado ao rodapé de `index.html`. Não há cadastro público (`backend/src/auth/routes.rs`) nem checkout online em `index.html`. | Aprovar texto de `termos.html` com advogado(a); se houver cadastro/checkout futuro, adicionar checkbox desmarcado por padrão. |
| 03 | Aceite registrado de forma auditável (data/hora, versão do termo, ID do usuário) | `Não se aplica` | `backend/migrations/0006_auth_users_sessions.sql` (`users`) não possui colunas de aceite; `backend/src/auth/routes.rs` proíbe auto-cadastro público; `index.html` (`#form-orcamento`) não grava dados em banco. | Reavaliar apenas se o sistema passar a oferecer contas públicas de clientes ou contratação online. |
| 04 | Aviso de cookies com bloqueio prévio (rastreadores só carregam após aceite) | `Não se aplica` | Busca (`rg`) em `index.html`, `galeria.html`, `painel.html`, `404.html` e `assets/js/*.js` confirma zero analytics, zero pixels e zero cookies não essenciais. `backend/src/auth/middleware.rs` usa apenas cookie de sessão `HttpOnly; SameSite=Lax` estritamente necessário para equipe local. | Manter sem banner enquanto não houver rastreadores não essenciais. |
| 05 | Consentimento separado (opt-in) para marketing e descadastro fácil | `Aguardando aprovação` | Portfólio exige `marketingConsent: true` em `assets/data/consent-registry.json`, `assets/js/consent-registry.js` e `scripts/check-consent.mjs`. `#form-orcamento` não inscreve em listas de marketing. Falta canal formal de descadastro/contato aprovado em `privacidade.html`. | Pedro aprovar `[PENDENTE: CONTATO APROVADO]` e advogado(a) validar cláusula de opt-out. |
| 06 | Política de retenção e descarte de dados definida e documentada | `Aguardando aprovação` | `backend/migrations/0006_auth_users_sessions.sql` e `0007_gallery_access_tokens.sql` definem `expires_at` para sessões/tokens locais, mas não existe tabela/política documentada de retenção para contratos, fotos e registros operacionais. | Pedro definir prazos operacionais para `[PENDENTE: PRAZOS DE RETENÇÃO E DESCARTE APROVADOS]` em `privacidade.html` e validar com advogado(a). |
| 07 | Visualização e exportação de dados pessoais pelo cliente (quando houver conta) | `Não se aplica` | Não existem contas públicas de clientes (`backend/src/auth/routes.rs`: `No public self-registration`). Clientes usam `galeria.html` via token temporário (`X-Gallery-Token`) e já podem copiar/baixar `selections.json` sintético. | Caso sejam criadas contas de clientes no futuro, implementar endpoint e UI de visualização/exportação. |
| 08 | Solicitação e execução de exclusão de dados pelo cliente (quando houver conta) | `Não se aplica` | Não há contas públicas de clientes (`backend/src/auth/routes.rs`), e `index.html` não armazena dados de orçamento (`assets/js/main.js`). Solicitação geral de exclusão consta como rascunho em `privacidade.html`. | Aprovar `[PENDENTE: CONTATO APROVADO]` em `privacidade.html`; implementar fluxo em conta apenas se houver cadastro de cliente. |
| 09 | Verificação de idade e consentimento dos pais/responsáveis para dados de crianças e adolescentes (LGPD / ECA Digital) | `Já existe` | `assets/data/consent-registry.json` (`allowMinors: false`), `assets/js/consent-registry.js` e `scripts/check-consent.mjs` (`crianca-bloqueada`) bloqueiam automaticamente qualquer foto com `containsMinor !== false` do portfólio público; não há cadastro/serviço voltado a menores no site. | Caso ensaios infantis passem a ser divulgados no futuro, exigirá contrato assinado pelos responsáveis e revisão jurídica. |
| 10 | Contratos de tratamento de dados (DPA) com operadores/fornecedores que tratam dados | `Falta` | Não há documentos de DPA registrados no repositório para provedores externos (ex.: GitHub Pages, WhatsApp/Meta ou eventual provedor de IA configurado no backend). | Levantar todos os operadores efetivamente usados na operação e obter/arquivar DPAs antes do lançamento. |
| 11 | Lista pública de empresas/subprocessadores que recebem dados | `Aguardando aprovação` | Rascunho incluído na seção 4 de `privacidade.html` listando `GitHub Pages`, `WhatsApp (Meta)` e `[PENDENTE: LISTA DE SUBPROCESSADORES APROVADA]`. | Confirmar todos os serviços externos usados na operação e submeter à revisão jurídica. |
| 12 | Minimização de dados (não coletar dado sem uso real em formulários/bancos) | `Já existe` | `#form-orcamento` (`index.html:355-447`) solicita apenas nome, tipo de ensaio e cidade (obrigatórios), além de contato, pacote, data e detalhes (opcionais), sem gravação em banco (`assets/js/main.js`). | Manter princípio ao evoluir formulários ou backend. |

### Bloco 2: Consumidor, Transparência e Comércio Eletrônico (CDC, Decreto 7.962/2013, Marco Civil)

| # | Item | Status | Evidência no repositório | Próximo passo / Bloqueio |
| --- | --- | --- | --- | --- |
| 13 | Política de reembolso com direito de arrependimento de 7 dias (quando houver venda/cobrança) | `Aguardando aprovação` | O site não realiza cobrança online (`index.html`), mas divulga pacotes pagos. Rascunho `termos.html` (seção 4) contém `[PENDENTE: POLÍTICA DE REEMBOLSO APROVADA]`. | Pedro definir regra de cancelamento/sinal/reembolso (7 dias CDC) e advogado(a) revisar. |
| 14 | Cancelamento fácil e sem fricção (quando houver assinatura/serviço recorrente) | `Não se aplica` | `index.html:260-300` oferece apenas pacotes pontuais (`Essencial`, `Completo`, `Premium`); não há assinatura ou cobrança recorrente no front-end nem em `backend/`. | Reavaliar apenas se houver plano recorrente futuro. |
| 15 | Transparência de preços sem taxa escondida | `Já existe` | `index.html:73-75` e `index.html:260-300` exibem valores exatos no Pix e no cartão para todos os pacotes (`Essencial`, `Completo`, `Premium`). *(Nota de governança: `.agents/rules/site.md` ainda cita valores anteriores `301,41 / 334,90` — alinhar se desejar.)* | Manter consistência entre pacotes exibidos, contrato e documentação interna. |
| 16 | Ausência de cronômetro falso (falsa urgência) | `Já existe` | Inspeção e busca (`rg`) em `index.html`, `galeria.html`, `painel.html`, `404.html` e `assets/js/*.js` confirmam ausência total de contadores regressivos ou urgência artificial. | Preservar regra de honestidade literal. |
| 17 | Ausência de avaliações ou depoimentos falsos | `Já existe` | Inspeção de `index.html` confirma ausência de depoimentos fabricados, notas em estrelas ou avaliações fictícias. | Se incluir depoimentos reais no futuro, exigir autorização documentada. |
| 18 | Ausência de dark patterns na interface | `Já existe` | `index.html`, `galeria.html`, `painel.html` e `assets/js/main.js` não possuem caixas pré-marcadas de marketing/compra, taxas ocultas ou bloqueio de saída; há handoff humano direto para Pedro. | Manter padrão ético em futuras telas. |
| 19 | Identificação do fornecedor: CNPJ/CPF e razão social no site | `Aguardando aprovação` | `index.html:325`, `index.html:501` e `assets/js/main.js:23` exibem `CNPJ 56.152.053/0001-82` e `Tenório Fotografia`, mas a **razão social** oficial não está publicada. `privacidade.html` e `termos.html` usam `[PENDENTE: RAZÃO SOCIAL APROVADA]`. | Pedro confirmar a razão social oficial para exibição pública. |
| 20 | Endereço físico e eletrônico no site | `Aguardando aprovação` | `index.html:501` informa apenas cidades (`Juazeiro do Norte · Crato · Barbalha — Cariri, CE`), sem endereço físico completo e sem endereço eletrônico/e-mail comercial publicado (`.agents/rules/security.md` proíbe e-mail pessoal). `privacidade.html` e `termos.html` usam `[PENDENTE: ENDEREÇO APROVADO]`. | Pedro aprovar endereço físico comercial (ou caixa postal/sede válida) e e-mail institucional. |
| 21 | Canal de contato e atendimento visível | `Aguardando aprovação` | Canais públicos (`WhatsApp 558881260225`, catálogo `wa.me/c/558881260225`, Instagram `@tenorio.fot.br`, Behance) constam em `assets/js/main.js` e `index.html`; porém, canal formal de SAC/e-mail e horário de atendimento aguardam definição em `privacidade.html` e `termos.html`. | Pedro aprovar `[PENDENTE: CONTATO APROVADO]` e horário de atendimento. |
| 22 | Promessa de disponibilidade (SLA / tempo no ar) cumprível | `Aguardando aprovação` | Nenhuma promessa de SLA é feita em `index.html`; `termos.html` (seção 5) traz `[PENDENTE: SLA APROVADO]`. | Pedro e advogado(a) definirem texto realista de disponibilidade do site. |
| 23 | Guarda de registros de acesso e segurança básica (Marco Civil — logs mínimos, proteção de segredos, HTTPS previsto) | `Falta` | Site estático usa `https://tenorio.fot.br/` (`index.html:17`, `CNAME`), zero segredos em Git (`scripts/check-consent.mjs`), e `backend/` usa Argon2id, tokens com hash SHA-256, cookies `HttpOnly; SameSite=Lax` e CORS restrito (`backend/src/routes.rs`). Contudo, falta política/configuração de guarda de logs de acesso (Marco Civil) caso o backend venha a ser exposto em produção. | Definir arquitetura de logs mínimos e retenção com advogado(a) e infra antes de expor qualquer API pública. |

### Bloco 3: Acessibilidade e Inclusão (Lei Brasileira de Inclusão — LBI)

| # | Item | Status | Evidência no repositório | Próximo passo / Bloqueio |
| --- | --- | --- | --- | --- |
| 24 | Contraste adequado de cores em textos, links e botões | `Já existe` | `assets/css/style.css` (`#111111` em `#ffffff` = 18,8:1; `#4a4a4a` em `#ffffff` = 8,9:1; `#4a4a4a` em `#f5f5f5` = 8,1:1) e `assets/css/studio-tokens.css` (`#161514` em `#faf9f7` = 17,5:1; `#524f4a` em `#faf9f7` = 7,7:1) superam WCAG 2.1 AA. | Manter verificação ao adicionar novos componentes. |
| 25 | Texto alternativo (`alt`) em imagens e `aria-label` em ícones interativos | `Já existe` | Verificação automatizada em `index.html` (7 `<img>`), `galeria.html` (1 `<img>`), `painel.html` (1 `<img>`), `404.html` (0 `<img>`) e `assets/js/main.js` (11 cards do portfólio) confirma 0 imagens sem `alt`; botões de ícone (`#lightbox-prev`, `#lightbox-next`, `#lightbox-close`, `#modal-ia-fechar`) possuem `aria-label`. | Manter cobertura em novas páginas/componentes. |
| 26 | Navegação completa por teclado e indicador de foco visível | `Já existe` | `assets/css/style.css:85-88` e `assets/css/studio-tokens.css:63-66` definem `:focus-visible` de 3px; `.skip-link` presente em `index.html`, `galeria.html`, `painel.html`, `privacidade.html` e `termos.html`; `<dialog>` nativo gerencia Escape e retorno de foco em `assets/js/main.js`. | Realizar teste manual com leitor de tela antes do lançamento. |
| 27 | Semântica HTML, rótulos (`<label>`) em formulários e legibilidade/responsividade com zoom | `Já existe` | Todos os 7 campos de `index.html`, 10 de `galeria.html` e 29 de `painel.html` possuem `<label for="...">` correspondente; `html, body { overflow-x: clip; }` evita rolagem horizontal; landmarks `<header>`, `<nav>`, `<main>`, `<footer>` presentes. | Manter em futuras alterações. |

### Bloco 4: Licenças, Propriedade Intelectual, IA e Governança

| # | Item | Status | Evidência no repositório | Próximo passo / Bloqueio |
| --- | --- | --- | --- | --- |
| 28 | Licenças de imagens, vídeos e ilustrações verificadas | `Já existe` | Todas as 11 fotos do portfólio (`a01.webp`, `a03.webp`–`a12.webp`) + `hero-a01.webp` são autorais de Pedro Tenório com consentimento verificado por `node scripts/check-consent.mjs` e `assets/data/consent-registry.json`. Zero bancos de imagem, vídeos ou ilustrações de terceiros. | Manter gate `scripts/check-consent.mjs` ativo no CI. |
| 29 | Licenças de fontes tipográficas verificadas | `Falta` | Fontes locais `assets/fonts/ChakraPetch-Regular.ttf` e `ChakraPetch-Bold.ttf` carregadas via `@font-face` (`assets/css/style.css:9-23`, zero Google Fonts CDN). A família Chakra Petch usa licença SIL OFL 1.1, mas o arquivo `OFL.txt` / registro de licença ainda não está incluído em `assets/fonts/`. | Adicionar o arquivo oficial `OFL.txt` da fonte Chakra Petch em `assets/fonts/` e verificar atribuição. |
| 30 | Licenças de código aberto e dependências auditadas | `Falta` | Front-end estático tem zero dependências npm/CDN. O backend Rust (`backend/Cargo.toml` e `backend/Cargo.lock`) e o helper opcional `scripts/graphify-local.sh` (`graphifyy==0.9.132`, `Apache-2.0`) utilizam pacotes open source, mas ainda não foi executada auditoria formal completa das licenças transitivas (`cargo-license` / `cargo-deny`). | Executar auditoria de licenças do `backend/Cargo.lock` e revisar compatibilidade com advogado(a) se o backend for distribuído/implantado. |
| 31 | Proibição de logos ou marcas de clientes/parceiros sem autorização expressa | `Já existe` | Inspeção de `index.html`, `galeria.html`, `painel.html`, `404.html` e `assets/img/` confirma zero logos de clientes ou parceiros (apenas `assets/img/logo-tenorio.webp`). | Nunca adicionar marcas de terceiros sem autorização escrita. |
| 32 | Auditoria de SDKs, analytics e rastreadores de terceiros | `Já existe` | Nenhum SDK de terceiros, script de analytics ou tracker externo está presente no código (verificado por `rg` e documentado no inventário abaixo). | Reexecutar auditoria sempre que novos scripts forem considerados. |
| 33 | Não treinar IA com dados de clientes sem autorização expressa | `Não se aplica` | O site público (`index.html`, `assets/js/main.js`) não envia dados a modelos de IA. No backend (`backend/src/ai/mod.rs`), `ai_enabled` é `false` por padrão e usa `LocalDeterministicProvider` offline; `OpenAiCompatibleProvider` (`backend/src/ai/openai_compat.rs`) permanece desativado por padrão. | Caso algum provedor externo de IA seja habilitado no futuro com dados reais, exigir configuração contratual/API de não-treinamento e consentimento expresso. |
| 34 | Aviso transparente do que foi gerado ou assistido por IA | `Já existe` | `index.html:525-579` implementa `#modal-ia` ("Automação, IA e consentimento") verificado por `scripts/check-consent.mjs:369-376`; `galeria.html:233-268` sinaliza explicitamente o assistente opcional desativado por padrão. | Manter transparência alinhada à operação real. |
| 35 | Revisão jurídica por advogado habilitado antes do lançamento | `Aguardando aprovação` | Regra obrigatória pré-lançamento para validar `privacidade.html`, `termos.html`, retenção, DPAs, Marco Civil e licenças. | Submeter pacote completo ao(à) advogado(a) habilitado(a) antes de publicar alterações legais ou ir ao ar. |

---

## Inventário Factual de Terceiros, SDKs, Analytics e Licenças

Levantamento objetivo de todos os recursos externos, fontes, mídias, dependências de código e provedores encontrados no repositório `pedro-almeida/tenorio.fot.br`:

1. **Analytics, Pixels e Rastreadores de Terceiros**
   - **Encontrados:** **Nenhum** (`0` scripts de analytics, `0` pixels, `0` cookies de rastreamento, `0` tags de terceiros em `index.html`, `galeria.html`, `painel.html`, `404.html`, `privacidade.html`, `termos.html` e `assets/js/*.js`).
2. **Serviços / Links Externos no Front-end (`assets/js/main.js` — `SITE_CONFIG`)**
   - `GitHub Pages` (`CNAME`: `tenorio.fot.br`) — hospedagem estática.
   - `WhatsApp` (`https://wa.me/558881260225`, `https://wa.me/c/558881260225`) — link externo acionado apenas por clique/envio do visitante (sem SDK embutido).
   - `Instagram` (`https://www.instagram.com/tenorio.fot.br/`) — link externo simples.
   - `Behance` (`https://www.behance.net/tenoriofot`) — link externo simples.
3. **Fontes Tipográficas (`assets/fonts/`)**
   - `ChakraPetch-Regular.ttf` e `ChakraPetch-Bold.ttf` — servidas localmente via `@font-face` (`assets/css/style.css:9-23`); zero requisições ao Google Fonts CDN. Licença esperada: SIL Open Font License 1.1 (`OFL.txt` ainda não incluído no diretório).
4. **Imagens e Ativos Visuais (`assets/img/`)**
   - `hero-a01.webp`, `logo-tenorio.webp`, `favicon.png` e 11 fotos em `assets/img/portfolio/` (`a01.webp`, `a03.webp`–`a12.webp`).
   - Todas verificadas sem metadados EXIF/XMP/ICC e com dimensões `<= 1080px` por `scripts/check-consent.mjs`.
5. **Dependências de Front-end**
   - **Nenhuma** dependência npm ou CDN externo (`package.json` inexistente; HTML5, CSS3 e JavaScript ES6+ puros).
6. **Dependências de Back-end (`backend/Cargo.toml` e `backend/Cargo.lock`)**
   - Crates Rust diretas: `axum` (`0.8`), `tokio` (`1`), `serde` (`1`), `serde_json` (`1`), `sqlx` (`0.8`), `uuid` (`1`), `chrono` (`0.4`), `async-trait` (`0.1`), `thiserror` (`2`), `reqwest` (`0.12`), `argon2` (`0.5`), `sha2` (`0.10`), `rand` (`0.8`), `hex` (`0.4`), `subtle` (`2`), e em `[dev-dependencies]` `tower` (`0.5`), `http-body-util` (`0.1`).
   - Banco de dados de teste em CI: `postgres:16-alpine` (`.github/workflows/ci.yml`).
7. **Provedores de IA (`backend/src/ai/`)**
   - Padrão do servidor: `ai_enabled: false` e `LocalDeterministicProvider` offline (`backend/src/ai/local_noop.rs`).
   - Adaptador opcional: `OpenAiCompatibleProvider` (`backend/src/ai/openai_compat.rs`) — agnóstico a provedor, desativado por padrão, sem chaves no repositório.
8. **Ferramentas Locais de Desenvolvimento (`scripts/graphify-local.sh`)**
   - `graphifyy==0.9.132` (`Apache-2.0`, conforme auditado em `docs/research-design-decisions.md`), executado apenas localmente de forma isolada em `/tmp`.

---

## Gate Operacional VPS — Painel Admin (Tailscale) e Postpone

- **Backup obrigatório antes de qualquer restart/deploy:** dump completo de `tenorio_projeto`, cópia de `/etc/tenorio-projeto.env` (modo `600`) e binário/HEAD de `/opt/tenorio-projeto` (ver runbook em `docs/painel-local.md`).
- **Separação estrita:** `espectroipe.com.br/projeto` permanece somente com rotas públicas `GET`. `painel.html` e `/api/v1/*` (`tenorio-projeto` em `127.0.0.1:8091`) devem ser expostos exclusivamente em `<TAILSCALE_IP>` / `<TAILSCALE_HOST>` via Nginx + Tailscale.
- **Gate explícito Postpone:** manter `POSTPONE_ENABLED=false` e `POSTPONE_AUTO_PUBLISH=false` em `/etc/tenorio-projeto.env` até confirmação expressa de Pedro de que o plano Postpone suporta API GraphQL.
- **Sem ação autônoma:** comandos executados manualmente por `obi-two` (`sudo` com senha digitada por Pedro). Sem alterações de DNS, sem merge automático, sem ativação de travas de agendamento público.

