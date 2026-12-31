<!--
[PT-BR]: Checklist móvel real executável exclusivamente por Pedro para validar sessão, telas, cofre de integrações e preenchimento Calendar/Postpone do painel administrativo (Refs #137).
[EN-GB]: Real-device mobile checklist executed exclusively by Pedro to validate admin session, mobile screens, integrations vault coherence, and Calendar/Postpone entry (Refs #137).
[AI-CTX]:
@llm-context: Operational checklist at docs/admin-mobile-vault-calendar-postpone-checklist.md supporting issue #137.
@llm-invariant: Zero real secrets, zero vault values, zero client PII, zero Tailscale IPs/hostnames, zero fake mobile validation; all send/write gates stay OFF.
@llm-workflow: Pairs with scripts/test-admin-mobile-checklist.mjs and documents static audit findings, confirmed child issues (#145, #146), and Pedro-only manual verification steps.
-->

# Checklist — Admin no celular, cofre, Calendar e Postpone (`#137`)

> **Status:** `PENDENTE PEDRO` (validação móvel real, sessão real, cofre real e preenchimento de Calendar/Postpone **não** foram executados por IA nem em runners de nuvem).
> **Issue principal:** [#137](https://github.com/pedro-almeida/tenorio.fot.br/issues/137) — `chore(admin): validar admin no celular, cofre, Calendar e Postpone`.
> **Portões:** Todos os portões de envio, cobrança, agendamento e publicação permanecem **DESLIGADOS (`OFF`)**.

---

## Auditoria estática prévia (o que já foi verificado no repositório)

### Comprovado por código/teste
- **12 campos fixos no cofre em 6 integrações:** `infra/tailnet/admin/dashboard.js` (`VAULT_FIXED_FIELDS` e `VAULT_INTEGRATIONS`) e `backend/src/vault/models.rs` (`VAULT_INTEGRATIONS`):
  - `AGORA — WhatsApp` (4 campos): `whatsapp_meta` → `verify_token`, `app_secret`, `access_token`, `phone_number_id`.
  - `DEPOIS — Demais integrações` (8 campos): `infinitepay` (`handle`, `api_key`), `autentique` (`api_token`), `google_calendar` (`client_id`, `client_secret`, `refresh_token`), `postpone` (`api_token`), `ai` (`api_key`).
- **Correção aplicada neste PR (`infra/tailnet/admin/dashboard.css`):** comentário desatualizado (`7 fields` → `8 fields`) e proteção de largura mínima `minmax(min(100%, 280px), 1fr)` em `.panel-card-grid` e `.vault-grid-depois` para evitar overflow horizontal em viewports de `320px`.
- **Defeito comprovado — issue filha [#145](https://github.com/pedro-almeida/tenorio.fot.br/issues/145):** `google_calendar:client_id` exibe o rótulo `"Calendar ID"` enquanto `whereToGet` pede `"OAuth 2.0 Client ID"`; e `GoogleCalendarAdapter` (`backend/src/public_booking/providers/calendar.rs`, desligado por padrão) espera `calendar_id` e `service_account_json`, ainda sem leitura do cofre.
- **Defeito comprovado — issue filha [#146](https://github.com/pedro-almeida/tenorio.fot.br/issues/146):** `VAULT_SECURITY_POLICY.stepUpReauthRequired` está `true` (`infra/tailnet/admin/dashboard.js:4276` e `scripts/test-vault.mjs:43`), enquanto backend e UI V4 removeram o step-up das rotas do cofre (`backend/src/vault/routes.rs:7,181`, `docs/admin-integrations-vault.md:37`).
- **Observação menor (não bloqueante):** `scripts/test-vault.mjs:108` valida `field_name` de forma mais restritiva no helper JS (rejeita maiúsculas e `-`) que `backend/src/vault/security.rs:245`. Nenhum dos 12 campos atuais usa maiúsculas ou hífen.

### Hipóteses pendentes de validação real no celular (NÃO viraram issue)
- Comportamento real da barra de navegação inferior fixa (`<= 900px`, `overflow-x: auto`) e alcance de todos os 7 links (`WhatsApp`, `Catálogo`, `Galerias`, `Trabalhos`, `Reservas`, `Rascunhos`, `Cofre`).
- Abertura/fechamento do modal/bottom-sheet `#vault-modal` com o teclado virtual ativo em campos `type="password"`.
- Permanência e expiração real do cookie `tenorio_session` (`HttpOnly`, `SameSite=Lax`, `Secure` conforme ambiente) ao alternar apps ou bloquear a tela.
- Possível corte ou sobreposição de textos/botões em `320px`–`375px` e legibilidade real sob tema/brilho do aparelho.

---

## 1. Pré-condições e regras de segurança/redação

Antes de iniciar, confirme:
- [ ] Você está no **seu celular real**, conectado à **tailnet** (Tailscale ativo) e com DNS privado/DoH do navegador ajustado conforme `docs/admin-tailnet.md`.
- [ ] Fora da tailnet (ex.: dados móveis sem Tailscale), `https://tenorio.fot.br/admin/` deve retornar **404** (não exposto na internet pública).
- [ ] **Nenhum print, vídeo, log ou anotação** poderá conter:
  - senha de login, token de sessão, cookie (`tenorio_session`), `X-CSRF-Token` ou códigos 2FA;
  - qualquer valor digitado no cofre, chaves `KEK`, tokens OAuth ou `last4` sensível se você preferir omitir;
  - dados pessoais de clientes (nome completo, telefone, e-mail, CPF, endereço ou conversas reais).
- [ ] **Redação obrigatória antes de anexar evidência:** cubra/borre URLs internas, usuários, números e qualquer valor parcial. Registre apenas estados (`CONFIGURADO`, `FALTANDO`, `ERRO`), códigos HTTP e contagens (`X/12`).
- [ ] **Não** habilite `BOOKING_PUBLIC_ENABLED`, `GOOGLE_CALENDAR_ENABLED`, `AUTENTIQUE_ENABLED`, `INFINITEPAY_ENABLED` ou `EXPIRATION_SWEEP_ENABLED`.

---

## 2. Sessão do admin no celular

Execute na ordem e marque **PASSA** ou **FALHA**:

| Passo | Ação no celular | Resultado esperado | Status |
|---|---|---|---|
| S1 | Abrir `https://tenorio.fot.br/admin/` com Tailscale **ativo** | Tela de login (`#secao-login`, `"Entrar no painel"`) carrega sem erro de certificado e sem exibir o `#dashboard-workspace` | [ ] PASSA / [ ] FALHA |
| S2 | Tentar enviar login vazio ou com senha inválida (opcional, sem bloquear conta) | Mensagem genérica de erro em `#login-error` (`role="alert"`), sem vazar se o usuário existe | [ ] PASSA / [ ] FALHA |
| S3 | Fazer login com a sua conta `owner` (sem registrar senha em lugar nenhum) | Campo `#login-password` é limpo; `#dashboard-workspace` aparece; barra de sessão (`#session-bar`) exibe usuário e botão `Sair` | [ ] PASSA / [ ] FALHA |
| S4 | Recarregar a página (pull-to-refresh / F5) | Sessão permanece ativa (`GET /api/v1/auth/me` → `200`), sem pedir login novamente | [ ] PASSA / [ ] FALHA |
| S5 | Alternar para outro app por ~2 minutos / bloquear e desbloquear a tela, depois voltar e navegar para `#secao-vault` | Sessão permanece ativa **ou**, se expirada (`HTTP 401`), exibe aviso claro de sessão expirada e retorna ao login sem exibir dados antigos | [ ] PASSA / [ ] FALHA |
| S6 | Tocar em `Sair` (`#btn-logout`) | UI volta imediatamente para `#secao-login`, limpa rótulo de usuário e esconde `#dashboard-workspace` | [ ] PASSA / [ ] FALHA |
| S7 | Tocar em **Voltar** no navegador e recarregar `/admin/` após logout | Não reexibe dados autenticados; exige novo login | [ ] PASSA / [ ] FALHA |

---

## 3. Telas do admin no celular

Teste em **retrato** (principal) e dê uma olhada rápida em **paisagem**:

| Passo | O que conferir | Resultado esperado | Status |
|---|---|---|---|
| T1 | Navegação inferior fixa (`<= 900px`) | Todos os 7 links (`WhatsApp`, `Catálogo`, `Galerias`, `Trabalhos`, `Reservas`, `Rascunhos`, `Cofre`) são tocáveis, legíveis e roláveis horizontalmente sem cobrir conteúdo final | [ ] PASSA / [ ] FALHA |
| T2 | Rolagem horizontal da página | Zero rolagem horizontal indesejada na página principal (fora da própria nav inferior se necessário) em retrato e paisagem | [ ] PASSA / [ ] FALHA |
| T3 | Área de toque dos botões e campos | Botões principais, `Sair`, `Testar presença`, `Onde obter`, `Salvar` e fechar modal (`×`) respondem ao primeiro toque sem clique acidental no vizinho | [ ] PASSA / [ ] FALHA |
| T4 | Tela de login (`#secao-login`) | Campos `Usuário` e `Senha` e botão `Entrar` cabem inteiros na tela com o teclado virtual aberto | [ ] PASSA / [ ] FALHA |
| T5 | Seções operacionais (`Resumo`, `WhatsApp`, `Catálogo`, `Galerias`, `Trabalhos`, `Reservas`, `Rascunhos`, `Fluxo do cliente`) | Cartões, formulários e títulos sem texto cortado, sobreposto ou ilegível | [ ] PASSA / [ ] FALHA |
| T6 | Modal/bottom-sheet do cofre (`#vault-modal`) | Abre como folha inferior em telas `<= 680px`, botão `×` tem boa área de toque, conteúdo rola dentro do modal, botões de ação ficam acessíveis acima da barra do sistema (`safe-area-inset-bottom`) e tecla/gesto de voltar fecha corretamente | [ ] PASSA / [ ] FALHA |
| T7 | Acessibilidade básica | Contraste legível no celular real, rótulos claros nos campos, `role="status"` / `role="alert"` perceptíveis e nenhuma animação desconfortável com redução de movimento ligada | [ ] PASSA / [ ] FALHA |

---

## 4. Coerência do cofre (sem revelar valores)

Na seção **Cofre de integrações** (`#secao-vault`), confira **apenas nomes, contagens, estados e mascaramento**:

| Passo | Verificação | Resultado esperado | Status |
|---|---|---|---|
| C1 | Contagem total no cabeçalho `#vault-status-meta` | Exibe `12 campos fixos somente escrita (X/12 configurados)` (ou erro explícito de consulta — nunca finge `CONFIGURADO`) | [ ] PASSA / [ ] FALHA |
| C2 | Grupo `AGORA — WhatsApp` (`#vault-group-agora`) | Exatamente **4** cards: `verify_token`, `app_secret`, `access_token`, `phone_number_id` | [ ] PASSA / [ ] FALHA |
| C3 | Grupo `DEPOIS — Demais integrações` (`#vault-group-depois`) | Exatamente **8** cards: `infinitepay` (`handle`, `api_key`), `autentique` (`api_token`), `google_calendar` (`client_id`, `client_secret`, `refresh_token`), `postpone` (`api_token`), `ai` (`api_key`) | [ ] PASSA / [ ] FALHA |
| C4 | Mascaramento e modo somente escrita | Campos usam `type="password"` (`autocomplete="new-password"`), são limpos após salvar e a UI mostra apenas `CONFIGURADO`, `FALTANDO` (ou erro) e no máximo `last4` quando permitido — **nunca** o segredo completo | [ ] PASSA / [ ] FALHA |
| C5 | Presença e estado de `google_calendar` | Os 3 campos aparecem no grupo `DEPOIS`; **observação:** ver issue filha [#145](https://github.com/pedro-almeida/tenorio.fot.br/issues/145) sobre o rótulo `"Calendar ID"` × `"OAuth 2.0 Client ID"` | [ ] PASSA / [ ] FALHA |
| C6 | Presença e estado de `postpone` | O campo `postpone` / `api_token` (`Postpone Token`) aparece no grupo `DEPOIS` com estado coerente | [ ] PASSA / [ ] FALHA |
| C7 | Botão `Testar presença (não valida no provedor)` | Executa apenas verificação local/read-only sem cobrança, sem envio externo e mantendo todos os portões `OFF` | [ ] PASSA / [ ] FALHA |
| C8 | Sem campo livre / sem step-up na UI | Não existe input livre de nome de campo nem input de token step-up na tela do cofre (alinhamento do metadado JS registrado na [#146](https://github.com/pedro-almeida/tenorio.fot.br/issues/146)) | [ ] PASSA / [ ] FALHA |

---

## 5. Preenchimento Calendar e Postpone (SOMENTE por Pedro)

> **Proibição explícita:** nunca cole, envie ou salve valores reais em chat, issues, PRs, commits, logs ou capturas de tela. Preencha **diretamente** na tela privada do cofre no seu celular dentro da tailnet.

Antes de preencher `google_calendar`, confira a issue filha [#145](https://github.com/pedro-almeida/tenorio.fot.br/issues/145) para decidir se você deseja aguardar o alinhamento OAuth 2.0 × Service Account antes de gravar valores.

| Integração | Campo (`field_name`) | Placeholder (NÃO preencher neste arquivo) | Estado após conferência |
|---|---|---|---|
| `google_calendar` | `client_id` | `<PREENCHER_SO_NO_COFRE_POR_PEDRO>` | [ ] `CONFIGURADO` / [ ] `FALTANDO` / [ ] `ADIADO` |
| `google_calendar` | `client_secret` | `<PREENCHER_SO_NO_COFRE_POR_PEDRO>` | [ ] `CONFIGURADO` / [ ] `FALTANDO` / [ ] `ADIADO` |
| `google_calendar` | `refresh_token` | `<PREENCHER_SO_NO_COFRE_POR_PEDRO>` | [ ] `CONFIGURADO` / [ ] `FALTANDO` / [ ] `ADIADO` |
| `postpone` | `api_token` | `<PREENCHER_SO_NO_COFRE_POR_PEDRO>` | [ ] `CONFIGURADO` / [ ] `FALTANDO` / [ ] `ADIADO` |

Após salvar (ou optar por adiar), confirme apenas:
- [ ] Nenhum valor real foi digitado fora do cofre.
- [ ] Os campos foram limpos automaticamente no navegador após salvar.
- [ ] Portões de escrita/envio continuam **DESLIGADOS (`OFF`)**.

---

## 6. Critérios passa/falha e tabela de evidência redigida

### Critérios objetivos para os 3 aceites da `#137`
- **Sessão e telas conferidas:**
  - **PASSA** se todos os passos `S1`–`S7` e `T1`–`T7` forem executados no celular real e passarem (ou todo defeito encontrado estiver registrado como issue filha vinculada à `#137`).
  - **FALHA** se houver bloqueio de login/logout, vazamento de dados após logout, travamento/overflow que impeça uso ou modal inacessível sem issue filha registrada.
- **Cofre coerente:**
  - **PASSA** se `C1`–`C8` confirmarem 12 campos (4 `AGORA` + 8 `DEPOIS`), mascaramento correto, zero segredo exposto e divergências conhecidas vinculadas em issues filhas (`#145`, `#146`).
  - **FALHA** se algum segredo aparecer em texto claro, contagem divergir sem justificativa ou API retornar erro silencioso/falso `CONFIGURADO`.
- **Defeitos viram issues filhas:**
  - **PASSA** se cada defeito real comprovado (da auditoria ou do teste no celular) tiver sua própria issue filha vinculada com `Refs #137`, sem segredos.
  - **FALHA** se algum defeito real ficar solto apenas em comentário ou anotação local.

### Tabela de evidência (preencher sem segredos)

| Data/hora | Aparelho | Navegador | Tela / passo | Resultado (`PASSA`/`FALHA`/`N/A`) | Evidência redigida | Observação |
|---|---|---|---|---|---|---|
| `<YYYY-MM-DD HH:MM>` | `<modelo/SO>` | `<ex.: Chrome Android>` | `S1–S7` | `<preencher>` | `<ex.: HTTP/estado sem cookie>` | `<sem segredos>` |
| `<YYYY-MM-DD HH:MM>` | `<modelo/SO>` | `<ex.: Chrome Android>` | `T1–T7` | `<preencher>` | `<print redigido ou descrição>` | `<retrato/paisagem>` |
| `<YYYY-MM-DD HH:MM>` | `<modelo/SO>` | `<ex.: Chrome Android>` | `C1–C8` | `<preencher>` | `<contagem X/12 sem valores>` | `<sem last4 sensível>` |
| `<YYYY-MM-DD HH:MM>` | `<modelo/SO>` | `<ex.: Chrome Android>` | `Calendar/Postpone` | `<preencher>` | `<só CONFIGURADO/FALTANDO/ADIADO>` | `<somente Pedro>` |

---

## 7. Como abrir issue filha para cada defeito encontrado

**Regra:** somente defeito real e reproduzível vira issue filha. Hipótese não reproduzida fica apenas como anotação neste checklist.

### Issues filhas já abertas pela auditoria estática
- [#145](https://github.com/pedro-almeida/tenorio.fot.br/issues/145) — `fix(vault): alinhar rótulo e contrato google_calendar entre UI e backend`
- [#146](https://github.com/pedro-almeida/tenorio.fot.br/issues/146) — `fix(vault): alinhar VAULT_SECURITY_POLICY.stepUpReauthRequired ao contrato sem step-up`

### Template de issue filha (copiar e preencher sem segredos)

**Título:** `fix(admin): <resumo curto da falha no celular ou cofre>`

```markdown
Refs #137

## Severidade
- [ ] Crítica (vazamento/segurança/bloqueio total)
- [ ] Alta (impede fluxo principal no celular)
- [ ] Média (quebra visual ou confusão operacional com contorno)
- [ ] Baixa (polimento ou texto)

## Ambiente
- **Aparelho / SO:** <modelo / versão>
- **Navegador:** <nome / versão>
- **Orientação:** <retrato / paisagem>
- **Tela / seção / passo:** <ex.: #secao-vault / passo T6>

## Passos para reproduzir
1. ...
2. ...
3. ...

## Esperado × Atual
- **Esperado:** ...
- **Atual:** ...

## Evidência redigida
- <descrição curta ou print com segredos, cookies, valores do cofre e dados de clientes totalmente ocultados>
```

---

## 8. Decisão final do Pedro e o que falta para fechar a `#137`

- [ ] **Aprovado para fechar `#137`:** `S1`–`S7`, `T1`–`T7`, `C1`–`C8` concluídos no celular real; tabela de evidência preenchida (sem segredos); Calendar/Postpone tratados por Pedro (`CONFIGURADO` ou `ADIADO` registrado); todos os defeitos comprovados viraram issues filhas vinculadas à `#137`.
- [ ] **Pendente / bloqueado:** listar motivo objetivo e issues filhas abertas.

**O que permanece exclusivamente com Pedro:**
1. Executar `S1`–`S7`, `T1`–`T7` e `C1`–`C8` no celular real dentro da tailnet.
2. Preencher (ou adiar explicitamente) `google_calendar` e `postpone` direto no cofre privado.
3. Decidir os próximos passos das issues filhas [#145](https://github.com/pedro-almeida/tenorio.fot.br/issues/145) e [#146](https://github.com/pedro-almeida/tenorio.fot.br/issues/146) (e espelhá-las no Linear, se desejar paridade manual).
4. Só depois fechar a issue `#137`.
