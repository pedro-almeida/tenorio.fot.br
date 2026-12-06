# AGENTS.md — Tenório Fotografias (`tenorio.fot.br`)

## 1. Visão Geral do Projeto
- **Projeto:** Front-end estático oficial da **Tenório Fotografias** (`tenorio.fot.br`).
- **Hospedagem:** GitHub Pages (branch `main`, diretório raiz `/`, domínio customizado via `CNAME`).
- **Stack:** HTML5 semântico + CSS3 puro + JavaScript vanilla (ES6+, zero Node.js, zero build step obrigatório).
- **Padrões:** Mobile-First, acessível (WCAG 2.1 AA), minimalismo editorial, zero scroll horizontal.
- **Futuro Back-end:** Consumirá a API **Svitanok 2.0** (Rust + Axum + PostgreSQL) em `https://svitanok.espectroipe.com.br` via JWT e CORS.

---

## 2. Regras de Implementação & Estilo

1. **Minimalismo Editorial:**
   - Respiro visual generoso, tipografia expressiva (`Cormorant Garamond` para títulos e valores; `DM Sans` para textos, navegação e controles) e ausência de caixas pesadas ou animações distrativas.
   - **Modo Claro (padrão):** Fundo `#FAF8F5`, Superfície `#FFFFFF`, Texto `#181512`, Secundário `#78716A`, Linhas `#E8E2D9`, Acento `#9A744E`.
   - **Modo Escuro (`[data-theme="dark"]`):** Fundo `#0B0D12`, Superfície `#13161F`, Texto `#F2EDE4`, Secundário `#9A9287`, Linhas `rgba(242,237,228,0.12)`, Acento `#C49A6C`.
2. **Escala Espacial de Fibonacci:**
   - Todos os espaçamentos, paddings, margins e gaps devem respeitar a sequência: `3px`, `5px`, `8px`, `13px`, `21px`, `34px`, `55px`, `89px`.
3. **Mobile Guard:**
   - `html, body { overflow-x: hidden; }`
   - Campos de formulário (`input`, `select`, `textarea`) em containers flex/grid devem sempre possuir `width: 100%; max-width: 100%; min-width: 0; box-sizing: border-box;`.
4. **Centralização de Contatos e Configuração:**
   - Todo dado público de contato (WhatsApp, Instagram, e-mail, URL base do Svitanok) fica centralizado exclusivamente no objeto `SITE_CONFIG` em `assets/js/main.js`. Nunca espalhe contatos hardcoded pelo HTML ou por múltiplos scripts.
5. **Navegação SPA / Interna:**
   - Proibido usar `window.location.href = ...` para navegação interna.
6. **Padrão Triplo de Documentação em JS:**
   - Toda função principal em `assets/js/main.js` deve conter comentário estruturado com:
     - Linha 1 (PT): propósito em Português do Brasil.
     - Linha 2 (EN): concise technical summary in English.
     - Tags `@llm-context`, `@llm-invariant` e `@llm-rule`.

---

## 3. Como Substituir as 2 Imagens da Galeria (`assets/img/`)
As 2 fotografias em proporção `4:3` da seção `#ensaios` usam molduras editoriais em SVG por padrão:
- `assets/img/retratos.svg` (Retratos & Corporativo)
- `assets/img/pre-wedding.svg` (Pré-Wedding & Família)

Para substituí-las pelas fotografias reais:
1. Salve as imagens otimizadas (`.jpg` ou `.webp`, proporção `4:3`, ex.: `1200x900`) em `assets/img/`.
2. Atualize os atributos `src` das duas tags `<img>` em `index.html`.
3. Mantenha o atributo `alt` descritivo e sem texto sobreposto à fotografia.
