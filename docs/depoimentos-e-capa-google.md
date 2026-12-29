<!--
[PT-BR]: Rascunho de checklist para depoimentos reais autorizados e roteiro técnico da foto de capa do Perfil do Google, sem publicação nem dados inventados.
[EN-GB]: Draft checklist for real authorized testimonials and technical script for the Google Business Profile cover photo, with no publishing and no invented data.
[AI-CTX]:
@llm-context: Draft preparation document at docs/depoimentos-e-capa-google.md for GitHub issue #108.
@llm-invariant: Draft only (no publish, no legal edits, no deploy, no gates enabled); zero invented testimonials, clients, ratings, numbers, or contact details; photos restricted to consent-registry.json (A01, A03–A12; A02 excluded; allowMinors: false).
@llm-consent: Enforces explicit written authorization, blocklist check, minor exclusion, EXIF stripping, and pending Pedro acceptance before any external use.
-->

# Depoimentos Reais Autorizados e Capa do Perfil do Google

- **Status:** `RASCUNHO — NÃO PUBLICAR`
- **Issue:** `#108` (`[tenorio.fot.br] Preparar depoimentos e Google sem publicar`)
- **Aceite do Pedro:** `PENDENTE`
- **Revisão obrigatória:** `Request Review` antes de qualquer merge ou uso externo

> Este documento é exclusivamente preparatório e offline. Nenhum depoimento, foto, nota, número ou informação de contato foi inventado, enviado ou publicado.

---

## 1. Checklist de Depoimentos Reais Autorizados

Preencher somente com depoimento **real** enviado pela própria pessoa cliente após autorização expressa por escrito. Deixar em branco até receber confirmação real.

### 1.1 Modelo de registro (campos vazios)

| Campo | Preenchimento | Regra |
| :--- | :--- | :--- |
| `nome` | _[vazio — preencher com nome real autorizado ou iniciais]_ | Somente conforme autorizado pela pessoa cliente. |
| `texto` | _[vazio — colar texto literal enviado pela pessoa cliente]_ | Não editar sentido, não inventar frases, notas ou métricas. |
| `data` | _[vazio — formato `YYYY-MM-DD`]_ | Data real do envio do depoimento. |
| `autorizacao` | _[vazio — referência de consentimento escrito / contrato assinado, canal e data]_ | Obrigatória antes de qualquer publicação. |

### 1.2 Verificação pré-publicação

- [ ] A pessoa cliente **não** consta em `policy.blockedClients` de [`assets/data/consent-registry.json`](../assets/data/consent-registry.json).
- [ ] Não envolve menores de idade (`allowMinors: false`).
- [ ] Existe autorização expressa por escrito (`autorizacao`) com canal, data e referência verificável (ou contrato assinado com cláusula de marketing).
- [ ] O campo `texto` não contém dados pessoais ou de contato (telefone, e-mail, CPF, endereço, usuário de rede social não autorizado).
- [ ] Não há notas, estrelas, avaliações agregadas, contagens ou métricas inventadas.
- [ ] Pedro revisou e registrou aceite explícito antes de publicar no site ou no Perfil do Google.

---

## 2. Roteiro e Especificações da Capa do Perfil do Google

### 2.1 Elegibilidade da foto

- Usar **exclusivamente** fotografia real autorizada em [`assets/data/consent-registry.json`](../assets/data/consent-registry.json): códigos **`A01` e `A03–A12`**.
- **`A02` excluída.** Não utilizar fotos fora do registro de consentimento.
- Confirmar `allowMinors: false` e ausência de clientes listados em `policy.blockedClients`.
- Confirmar que a foto não contém dados pessoais expostos no fundo ou em metadados.

### 2.2 Especificações técnicas da capa

| Especificação | Requisito |
| :--- | :--- |
| Orientação / proporção | Paisagem **`16:9`** |
| Resolução mínima | **`1024 × 576 px`** |
| Resolução recomendada | **`2120 × 1192 px`** |
| Formato de arquivo | **JPG** ou **PNG** |
| Tamanho do arquivo | Entre **`10 KB`** e **`5 MB`** |
| Metadados (EXIF) | **Removidos** antes de qualquer upload |
| Sobreposição visual | Sem texto sobreposto, sem marca d'água, sem moldura ou logo artificial |
| Enquadramento | Sujeito principal na área segura central, sem cortes indevidos em recortes automáticos do Google |

### 2.3 Roteiro manual de preparação (offline)

1. Escolher uma foto real autorizada (`A01` ou `A03–A12`) cujo enquadramento comporte recorte paisagem `16:9` sem cortar o rosto ou elemento principal.
2. Gerar cópia local de trabalho em `16:9` (`1024 × 576 px` mínimo ou `2120 × 1192 px` recomendado), formato JPG ou PNG, com tamanho entre `10 KB` e `5 MB`.
3. Remover todos os metadados EXIF/GPS da cópia gerada e conferir visualmente que não há texto sobreposto nem marca d'água.
4. Validar o resultado com Pedro antes de qualquer ação externa; **não** fazer upload nem publicar automaticamente.
5. Registrar o arquivo escolhido, a origem no registro de consentimento e a aprovação explícita de Pedro antes de subir manualmente no Perfil do Google.

---

## 3. Fora de Escopo e Proibições

- **Não** publicar depoimentos, capas ou qualquer alteração no site ou no Perfil do Google.
- **Não** editar textos legais (`privacidade.html`, `termos.html` ou contratos).
- **Não** fazer deploy, habilitar gates de ambiente ou alterar `main`, `CNAME` ou DNS.
- **Não** inventar depoimentos, nomes de clientes, avaliações, notas, números ou canais de contato.
- **Não** usar segredos nem entrar em contato com clientes.
