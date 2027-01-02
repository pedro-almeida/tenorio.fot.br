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

### 2.4 Capa Candidata Preparada (Issue #138)

- **Status da capa candidata:** `aguardando aprovação exata do Pedro — NÃO PUBLICAR`
- **Issue relacionada:** `Issue #138` (`chore(vitrine): validar e concluir capa do Google`)
- **Aceite do Pedro:** `PENDENTE`

#### Avaliação técnica de enquadramento `16:9` (somente `A01`, `A03–A12`; `A02` excluída)

| Código | Arquivo de origem | Dimensões originais | Proporção | Perda vertical ao recortar `16:9` | Viabilidade |
| :--- | :--- | :--- | :--- | :--- | :--- |
| **`A11`** | `assets/img/portfolio/a11.webp` | **`988 × 658 px`** | **`1,50:1` (paisagem 3:2)** | **`15,5%` (`102 px`)** | **Recomendada (única foto paisagem)** |
| `A05`, `A07` | `a05.webp`, `a07.webp` | `1080 × 1080 px` | `1,00:1` (quadrada) | `43,7%` (`472 px`) | Descartada: corte excessivo de cabeça/corpo |
| `A01`, `A03`, `A04`, `A08`, `A09`, `A10`, `A12` | `a01.webp`–`a12.webp` | `864 × 1080 px` | `0,80:1` (retrato 4:5) | `55,0%` (`594 px`) | Descartada: retrato vertical e largura abaixo do mínimo (`1024 px`) |
| `A06` | `a06.webp` | `810 × 1080 px` | `0,75:1` (retrato 3:4) | `57,8%` (`624 px`) | Descartada: retrato vertical e largura abaixo do mínimo (`1024 px`) |

> **Justificativa:** Entre as 11 fotos autorizadas do conjunto `A01`/`A03–A12`, **`A11`** é a única fotografia em orientação paisagem (`3:2`). O recorte `16:9` preserva `100%` da largura e descarta apenas `15,5%` da altura (`top=56 px`, `bottom=612 px`), mantendo o casal, os rostos, as mãos e a barriga gestante íntegros sob luz natural dourada. Fotos fora de `A01`/`A03–A12` não foram consideradas.

#### Proveniência e especificações da capa gerada

| Campo | Valor verificado |
| :--- | :--- |
| Código autorizado | **`A11`** (`authorizationType: autorizacao_pedro`, `marketingConsent: true`, `containsMinor: false`, fora de `blockedClients`) |
| Arquivo de origem | `assets/img/portfolio/a11.webp` (`988 × 658 px`, WebP sem EXIF) |
| Recorte nativo `16:9` | `988 × 556 px` (`x: 0..988`, `y: 56..612`) |
| Capa candidata (offline) | `docs/assets/google-cover/capa-google-a11-16x9.jpg` |
| Prova visual de área segura (PR) | `docs/assets/google-cover/preview-safe-area-a11.png` (somente revisão; **não** enviar ao Google) |
| Dimensões da capa | **`2120 × 1192 px`** (proporção `1,7785:1`, reamostrada por Lanczos a partir de `988 × 556 px`) |
| Formato e tamanho | **JPEG progressivo** (`subsampling 4:4:4`, qualidade `90`), **`375,8 KB`** (`384769` bytes — dentro de `10 KB` a `5 MB`) |
| Metadados EXIF/GPS/XMP/ICC | **Ausentes** (`APP1`, `APP2`, `APP13` e `COM` removidos; verificado por `scripts/check-google-cover.mjs`) |
| Sobreposição visual | Nenhuma (sem texto, marca d'água, moldura ou logo artificial) |
| Área segura | Mulher e barriga gestante dentro da faixa central `70% × 70%`; ambos os rostos íntegros no quadro `16:9` completo (o rosto masculino fica próximo à borda direita de `85%`, sem corte no enquadramento `16:9`). |
| Observação de nitidez | Como o arquivo disponível no repositório tem `988 × 658 px`, a saída `2120 × 1192 px` envolve ampliação `2,15×`. Se Pedro aprovar `A11` e possuir o original em alta resolução offline, o mesmo recorte pode ser regenerado sem ampliação antes do upload manual. |
| Validação automatizada | `node scripts/check-google-cover.mjs` |
| Status | **`aguardando aprovação exata do Pedro — NÃO PUBLICAR`** |

### 2.5 Pacote de Metadados para Revisão e Compartilhamento (Issue #176)

- **Issue:** `Issue #176` (`chore(vitrine): preparar capa e metadados da #138 em branch sem upload`) — não fecha a `#138`.
- **Upload externo:** **Nenhum** (nenhum arquivo enviado ao Google ou serviço externo).
- **Status:** `pronto para revisão de Pedro — NÃO PUBLICAR`.

| Campo | Origem / Valor verificado |
| :--- | :--- |
| Título da capa (`serviço · local`) | `Gestante e família · Cariri Cearense` (`assets/data/consent-registry.json`, `A11`) |
| Texto alternativo (`alt` `pt-BR`) | `Casal sorrindo em ensaio gestante ao ar livre na grama sob luz dourada de fim de tarde` (`assets/data/consent-registry.json`, `A11`) |
| Arquivo de capa candidata | `docs/assets/google-cover/capa-google-a11-16x9.jpg` (`2120 × 1192 px`, JPEG progressivo, `375,8 KB`, sem EXIF/GPS/XMP/ICC) |
| Prova visual de área segura | `docs/assets/google-cover/preview-safe-area-a11.png` (somente revisão em PR; **não** enviar ao Google) |
| Metadados atuais do site (`index.html`) | `og:image` / `twitter:image`: `https://tenorio.fot.br/assets/img/portfolio/a01.webp` (`864 × 1080 px`, `image/webp`) — mantidos sem alteração nesta issue |
| Validações locais | `node scripts/check-google-cover.mjs` e `node scripts/check-consent.mjs` |

---

## 3. Fora de Escopo e Proibições

- **Não** publicar depoimentos, capas ou qualquer alteração no site ou no Perfil do Google.
- **Não** editar textos legais (`privacidade.html`, `termos.html` ou contratos).
- **Não** fazer deploy, habilitar gates de ambiente ou alterar `main`, `CNAME` ou DNS.
- **Não** inventar depoimentos, nomes de clientes, avaliações, notas, números ou canais de contato.
- **Não** usar segredos nem entrar em contato com clientes.
