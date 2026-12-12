<!--
[PT-BR]: Regras de arquitetura, identidade visual Modelo B, acessibilidade, transparência de IA e governança do site tenorio.fot.br.
[EN-GB]: Architecture, Modelo B visual identity, accessibility, AI disclosure, and site governance rules for tenorio.fot.br.
[AI-CTX]:
@llm-context: Workspace rule automatically discovered from .agents/rules/site.md.
@llm-invariant: Pure black/white Modelo B IDV, Chakra Petch typography, single-line mobile header, visible Pix/card pricing, static GitHub Pages architecture, and English/pt-BR language separation.
@llm-design: Enforces Fibonacci spacing, zero horizontal scroll, WCAG 2.1 AA, and pt-BR AI transparency modal with direct human handoff.
-->

# Site Architecture, IDV & Governance Rules (`tenorio.fot.br`)

## 1. Visual Identity & Layout (Modelo B)

1. **Direction**: Light minimalist editorial design (Modelo B) — crisp, professional, human, avoiding AI clichés or decorative bloat.
2. **Pure Black & White IDV**:
   - Background: `#ffffff`, Surface: `#f5f5f5`, Strong Surface: `#ebebeb`, Ink: `#111111`, Muted Ink: `#4a4a4a`, Borders: `#d9d9d9` / `#111111`.
   - Zero colored gradients, zero drop-shadow clutter, zero rounded pill bloat (`border-radius: 0` on controls/cards).
3. **Typography**: Use official IDV **Chakra Petch** (`400` and `700`) loaded locally from `assets/fonts/`.
4. **Transparent Logo**: Use `assets/img/logo-tenorio.webp` with real alpha transparency (no square box background).
5. **Single-Line Mobile Header**: Keep navigation (`Serviços`, `Portfólio`, `Pacotes`, `Orçamento`, hiding secondary `Sobre` below `680px`) on strictly **one horizontal line** at `360px` width without wrapping or horizontal scroll.
6. **Fibonacci Spacing Scale**: All spacing, padding, margins, and gaps must follow `3px`, `5px`, `8px`, `13px`, `21px`, `34px`, `55px`, `89px`.
7. **Mobile Guard**:
   - `html, body { overflow-x: clip; }` (zero horizontal overflow at any viewport).
   - Form fields (`input`, `select`, `textarea`) must carry `width: 100%; max-width: 100%; min-width: 0; box-sizing: border-box;`.

## 2. Required Sections & Visible Pricing (`pt-BR`)

1. **Required Sections**: Hero (uncropped `assets/img/hero-a01.webp` + visible entry price), Serviços (`Retrato profissional`, `Formatura`, `Gestante e família`), Portfólio (consent-gated + category filters + accessible `<dialog>` lightbox), Como funciona (`Direção sem pose forçada`), Pacotes, Sobre Pedro, Formulário de orçamento, Rodapé (`Instagram @tenorio.fot.br`, `WhatsApp catálogo`, `Behance`, `IA e consentimento`).
2. **Visible Pricing (Pix & Card)**:
   - **Essencial**: `R$ 301,41` no Pix / `R$ 334,90` no cartão (`20 fotos`).
   - **Completo**: `R$ 400,41` no Pix / `R$ 444,90` no cartão (`30 fotos + 5 de bônus`).
   - **Premium**: `R$ 503,91` no Pix / `R$ 559,90` no cartão (`40 fotos + 10 de bônus`).

## 3. Static Architecture, WhatsApp-Only Form & Accessibility

1. **Zero-Build Static Output**: Pure HTML5, CSS3, and vanilla ES6+ JS compatible with GitHub Pages (`/`), plus `404.html`, `robots.txt`, `sitemap.xml`, `<link rel="canonical" href="https://tenorio.fot.br/">`, and complete `og:image` tags pointing to `https://tenorio.fot.br/assets/img/portfolio/a01.webp`.
2. **Centralized Config**: Keep all public channels exclusively inside `SITE_CONFIG` in `assets/js/main.js`. Never hardcode contacts across HTML or scripts, and never publish private e-mail addresses or server endpoints.
3. **WhatsApp-Only Quote Form**: `#form-orcamento` operates strictly client-side via `buildWhatsAppUrl()`, renders a clickable `wa.me` link inside `#form-aviso` via `document.createElement` if `window.open()` returns `null`, and supports clipboard copy (`#btn-copiar`). Zero `fetch()` or backend API calls.
4. **No `window.location.href` Navigation**: Never mutate `window.location.href` for internal navigation.
5. **Accessibility (WCAG 2.1 AA)**: Visible `:focus-visible` (`3px solid #111111`), `.skip-link`, descriptive `alt`, explicit `<label>`s, `aria-invalid`, `aria-live="polite"`, and native `<dialog>` focus restoration.
6. **AI Transparency Modal (`pt-BR`)**: Provide an accessible modal (`#modal-ia`) clearly stating in `pt-BR`: (a) automation/AI role, (b) data consent and privacy, (c) direct human handoff to Pedro, and (d) photo publication strictly under signed-contract consent or verified explicit authorization.

## 4. Language, Mozok Headers & Workflow Governance

1. **Language Separation**: System files, rules, skills, agents, and assistant replies to Pedro must be in **English**. End-user site copy, modals, form messages, `alt` texts, and captions must be in **Brazilian Portuguese (`pt-BR`)**.
2. **Trilingual Mozok Header**: Every text system file must begin with (or place cleanly after frontmatter/`<!DOCTYPE html>`/shebang) `[PT-BR]:`, `[EN-GB]:`, and `[AI-CTX]:` containing `@llm-context:`, `@llm-invariant:`, and a domain tag.
3. **Issue Tracking Parity**: Any issue created on GitHub must also be created/linked in **Linear**.
4. **Kantian Gate & Branch Discipline**: Run `.agents/agents/immanuel-kant.md` review before any merge, deploy, or external send. Never alter `main`, `CNAME`, or DNS, and never merge or deploy without Pedro's explicit approval.
