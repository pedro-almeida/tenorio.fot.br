<!--
[PT-BR]: Guia principal de arquitetura, identidade visual Modelo B, consentimento fotográfico, revisão kantiana e governança do repositório tenorio.fot.br.
[EN-GB]: Root engineering, Modelo B visual identity, photo consent, Kantian deontology review, and repository governance guide for tenorio.fot.br.
[AI-CTX]:
@llm-context: Root AGENTS.md automatically loaded across tenorio.fot.br; indexes .agents/rules, .agents/skills, .agents/agents, and .agents/mcp_config.json.
@llm-invariant: System/agent files and user communication are in English; end-user site UI is in pt-BR; zero secrets in git; never alter main, CNAME, or DNS without explicit approval.
@llm-governance: Enforces trilingual Mozok headers, contract-only photo consent, Linear+GitHub parity, and Immanuel Kant review before merge, deploy, or external send.
-->

# AGENTS.md — Tenório Fotografia (`tenorio.fot.br`)

## 1. Project Overview

- **Project:** Official static front-end for **Tenório Fotografia** (`tenorio.fot.br`).
- **Hosting:** GitHub Pages (`main` branch, root directory `/`, custom domain via `CNAME`).
- **Stack:** Semantic HTML5 + pure CSS3 + vanilla JavaScript (ES6+, zero Node.js runtime dependency, zero build step).
- **Standards:** Mobile-first, WCAG 2.1 AA accessible, zero horizontal overflow, light minimalist editorial direction (**Modelo B**).
- **WhatsApp-Only Quote Flow & Default-OFF Public Booking:** 100% static client-side `#form-orcamento` via `SITE_CONFIG` in `assets/js/main.js` generating WhatsApp deep-links (`wa.me`), clickable pop-up-blocked fallback links, and clipboard copy — `#form-orcamento` sends zero backend/API requests and exposes no public e-mail. `assets/js/main.js` optionally performs a read-only `GET {catalogApiUrl}/api/publico/catalogo` with no visitor data. The separate public booking slice (`assets/js/public-booking.js` + `backend/src/public_booking/`, spec at `docs/specs/public-booking-flow.spec.md`) is **default-OFF** (`SITE_CONFIG.bookingApiUrl: ''`, `BOOKING_PUBLIC_ENABLED=false`, `AUTENTIQUE_ENABLED=false`, `INFINITEPAY_ENABLED=false`, `EXPIRATION_SWEEP_ENABLED=false`), enforces server-side 50% card-base deposit pricing, explicit unchecked `SIM`/`NÃO` image-use consent, `< 18` legal guardian signers, active `/payment_check` verification, and redacted PII-free logs.

---

## 2. Language & Communication Rule

- **English:** All repository governance files (`AGENTS.md`, `README.md`, `.agents/rules/*`, `.agents/skills/*`, `.agents/agents/*`), code/system documentation, and direct assistant replies to Pedro must be written in **English**.
- **Brazilian Portuguese (`pt-BR`):** All end-user website content (`index.html`, `404.html`, modal copy, form labels/messages, `alt` attributes, and `serviço · local` captions) must be written in clear, literal **Brazilian Portuguese (`pt-BR`)**.

---

## 3. Workspace Governance Index (`.agents/`)

- **Dedicated Reviewer Agent (sole agent in `.agents/agents/`):**
  - [`.agents/agents/immanuel-kant.md`](.agents/agents/immanuel-kant.md) — Kantian deontology reviewer for all Pedro systems. Must review diffs, plans, and external sends before merge, deploy, or dispatch, blocking violations with literal reasons.
- **Workspace Rules:**
  - [`.agents/rules/photo.md`](.agents/rules/photo.md) — Contract and explicit Pedro marketing consent (`A01` and `A03–A12`, `A02` excluded), exclusions (minors, Dayane Holanda, Rafaela, Arthur Marques, Marcus Vasconcelos, Pre-Wedding, unauthorized Carla Luiza/Magda/Agna), automatic gallery gate, uncropped `hero-a01.webp`, `serviço · local` titles.
  - [`.agents/rules/site.md`](.agents/rules/site.md) — Modelo B pure black/white IDV, local `Chakra Petch` font, transparent logo, single-line mobile header, visible Pix/card pricing, Fibonacci spacing, WCAG 2.1 AA, WhatsApp-only form, canonical/OG tags, `pt-BR` AI transparency modal, Linear + GitHub issue parity.
  - [`.agents/rules/security.md`](.agents/rules/security.md) — Zero secrets in git, env-var-only MCP auth, zero server calls/public e-mail, safe DOM APIs, EXIF stripping, `main`/`CNAME`/DNS protection.
- **Workspace Skills:**
  - [`.agents/skills/review-diff/SKILL.md`](.agents/skills/review-diff/SKILL.md) — Pre-merge/pre-deploy diff audit, consent/header/secret checks, Kantian review, and weight reporting.
  - [`.agents/skills/publish-site/SKILL.md`](.agents/skills/publish-site/SKILL.md) — End-to-end publication checklist gated on browser QA, `immanuel-kant` `APPROVE`, and Pedro's explicit sign-off.
- **MCP Configuration:**
  - [`.agents/mcp_config.json`](.agents/mcp_config.json) — Remote Streamable HTTP endpoint `https://mcp.espectroipe.com.br/mcp` authenticating exclusively via `${ESPECTROIPE_MCP_TOKEN}`.

---

## 4. Core Implementation Invariants

1. **IDV & Design (Modelo B):**
   - Pure black/white palette (`#ffffff`, `#f5f5f5`, `#111111`, `#4a4a4a`), `Chakra Petch` (`400`, `700`) loaded from `assets/fonts/`, transparent logo (`assets/img/logo-tenorio.webp`) with no square box, single-line mobile menu at `360px`, uncropped hero photo (`assets/img/hero-a01.webp`), and visible Pix/card prices.
2. **Fibonacci Spacing Scale:**
   - All spacings, paddings, margins, and gaps must use: `3px`, `5px`, `8px`, `13px`, `21px`, `34px`, `55px`, `89px`.
3. **Mobile Guard & Accessibility:**
   - `html, body { overflow-x: clip; }`; form inputs/selects/textareas keep `width: 100%; max-width: 100%; min-width: 0; box-sizing: border-box;`.
   - Visible `:focus-visible`, explicit `<label>`s, descriptive `pt-BR` `alt` texts, native `<dialog>` modals with Escape & focus return.
4. **Centralized Configuration & Safe Navigation:**
   - Store all public channels solely inside `SITE_CONFIG` in `assets/js/main.js` (no backend endpoints, no published e-mail).
   - Never use `window.location.href = ...` for internal navigation.
5. **Consent-Gated Automatic Portfolio:**
   - Maintain consent metadata in `assets/data/consent-registry.json` and `assets/js/consent-registry.js` for the 11 Pedro-authorized Instagram photos (`A01`, `A03–A12`; `A02` excluded). Validate every change with `node scripts/check-consent.mjs`.
6. **Trilingual Mozok Header in Every System File:**
   - Every text system file must include `[PT-BR]:`, `[EN-GB]:`, and `[AI-CTX]:` (`@llm-context:`, `@llm-invariant:`, and a domain tag such as `@llm-consent:`, `@llm-security:`, `@llm-ethics:`, `@llm-design:`, `@llm-governance:`, `@llm-mcp:`, `@llm-ui:`, or `@llm-workflow:`).
7. **Issue Tracking Parity & Branch Safety:**
   - Any issue created in GitHub must also be registered/linked in **Linear**.
   - Never alter `main`, `CNAME`, or DNS, and never merge or deploy without Pedro's explicit approval.
