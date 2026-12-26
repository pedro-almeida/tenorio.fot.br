<!--
[PT-BR]: Documentação do projeto Tenório Fotografias (Modelo B), instruções de prévia local, validação de consentimento, catálogo público e configuração segura de MCP e VPS.
[EN-GB]: Project documentation for Tenório Fotografias (Modelo B), local preview instructions, consent validation, public catalog, and secure MCP/VPS configuration.
[AI-CTX]:
@llm-context: Repository README.md for tenorio.fot.br Modelo B static site.
@llm-invariant: Zero build dependencies required for GitHub Pages; zero secrets committed; preview and consent checks run locally before any merge.
@llm-governance: Documents folder structure, consent gate, AI disclosure modal, Immanuel Kant reviewer, and env-var-only MCP setup.
-->

# Tenório Fotografias (`tenorio.fot.br`)

*"O que o olho esquece, a luz guarda."*

100% static front-end (semantic HTML5, pure CSS3, vanilla JS — zero build step) built for **GitHub Pages**, following the warm editorial palette with golden-ratio desktop splits, light and dark themes, local **Chakra Petch** typography, a consent-gated portfolio gallery, optional read-only pull from the backend public catalog (`GET /api/publico/catalogo`), a `pt-BR` AI transparency modal, click-gated VLibras, and Kantian deontological governance under `.agents/`.

## Structure

```text
tenorio.fot.br/
├── index.html
├── 404.html
├── robots.txt
├── sitemap.xml
├── AGENTS.md
├── README.md
├── .gitignore
├── scripts/
│   └── check-consent.mjs
├── .agents/
│   ├── mcp_config.json
│   ├── agents/
│   │   └── immanuel-kant.md
│   ├── rules/
│   │   ├── photo.md
│   │   ├── site.md
│   │   └── security.md
│   └── skills/
│       ├── review-diff/SKILL.md
│       └── publish-site/SKILL.md
└── assets/
    ├── css/
    │   └── style.css
    ├── data/
    │   └── consent-registry.json
    ├── fonts/
    │   ├── ChakraPetch-Regular.ttf
    │   └── ChakraPetch-Bold.ttf
    ├── img/
    │   ├── favicon.png
    │   ├── hero-a01.webp
    │   ├── logo-tenorio.webp
    │   └── portfolio/
    │       └── a01.webp, a03.webp–a12.webp
    └── js/
        ├── consent-registry.js
        └── main.js
```

## Local Preview

No dependencies or build step required. From the repository root:

```bash
git checkout antigravity/site-modelo-b
python3 -m http.server 8080 --bind 127.0.0.1
```

Then open `http://127.0.0.1:8080` in your browser and test both desktop (`1280×900`) and mobile (`360×800`).

## Local Operational Dashboard (`painel.html`)

`painel.html` is a standalone static dashboard (no external CDN/frameworks, synthetic data only, zero AI calls) for the local Rust + PostgreSQL backend (`backend/`):
- **Svitanok Jobs** (`/api/v1/jobs` and `POST /api/v1/jobs/{job_id}/transition`) — grouped and filterable by state, with clear inline `HTTP 409` invalid transition error display.
- **Mistse Booking** (`/api/v1/booking/reservations` and `/api/v1/booking/resources`) — reservations for the selected day (with optional cancelled toggle).
- **Svitlo Study** (`/api/v1/study/queue`) — spaced-review queue for the selected day.
- **Hedla Finance** (`/api/v1/finance/reports/monthly`) — monthly summary in integer BRL cents.

To run it locally alongside the backend on `http://127.0.0.1:8080`, serve the static files on a different localhost port (to avoid colliding with port `8080` and satisfy localhost-only CORS):

```bash
python3 -m http.server 8000 --bind 127.0.0.1
```

Then open `http://127.0.0.1:8000/painel.html` and click **Carregar painel** (the API base URL defaults to `http://127.0.0.1:8080` and is configurable in the form).

## Automated Consent, Mozok Header & Security Check

Run the verification and synthetic front-end test scripts with Node.js:

```bash
node scripts/check-consent.mjs
node scripts/test-client-gallery.mjs
node scripts/test-dashboard.mjs
node scripts/test-site-catalog.mjs
node scripts/test-graphify-local.mjs
```

It checks:
- 100% parity between `assets/data/consent-registry.json`, `assets/js/consent-registry.js`, and the exact 11 authorized files (`a01.webp` and `a03.webp–a12.webp`, with `a02` excluded) in `assets/img/portfolio/`.
- Explicit blocking of unconsented photos, unsigned/unauthorized entries, minors, `Dayane Holanda`, `Rafaela`, `Arthur Marques`, `Marcus Vasconcelos`, `Pre-Wedding`, and unauthorized `Carla Luiza` / `Magda` / `Agna`.
- EXIF/XMP/ICC stripping and `<= 1080px` dimensions on all `.webp` images under `assets/img/`.
- Simple literal `serviço · local` titles and descriptive `pt-BR` `alt` attributes.
- Trilingual Mozok headers (`[PT-BR]:`, `[EN-GB]:`, `[AI-CTX]:`) across all text system files.
- Secret hygiene in `.agents/mcp_config.json` (`${ESPECTROIPE_MCP_TOKEN}` placeholder only), sole-agent rule under `.agents/agents/`, canonical/OG metadata, and zero quote-form backend/e-mail references.

## MCP Configuration (Environment Variable Only)

`.agents/mcp_config.json` points to `https://mcp.espectroipe.com.br/mcp` and reads authentication strictly from `ESPECTROIPE_MCP_TOKEN`:

```bash
export ESPECTROIPE_MCP_TOKEN="your-token-here"
```

Never commit tokens, keys, or `.env` files to git.

## Quote Flow & Optional Public Catalog Read

All public channels live in `SITE_CONFIG` at the top of `assets/js/main.js` (zero quote-form backend endpoints, zero published e-mail addresses, and zero hardcoded phone numbers):
- `#form-orcamento` validates required fields (`nome`, `tipo`, `cidade`), renders a formatted `pt-BR` summary on the page (`#form-resumo-texto`), and offers one-click clipboard copy (`#btn-copiar`). Direct commercial WhatsApp/phone contact remains `[PENDENTE: CONTATO APROVADO]` unless explicitly configured in `SITE_CONFIG`.
- If a public phone target is explicitly configured later and the browser blocks pop-ups (`window.open` returns `null`), `#form-aviso` renders a safe clickable fallback link via `document.createElement`.
- Package and extra-photo values are read optionally via read-only `GET {catalogApiUrl}/api/publico/catalogo` with no visitor data (integer cents, validated before updating the DOM via `textContent`, retaining static fallback silently on any failure). No internal pricing table is embedded in this README.

## Documentation

- [`docs/catalogo-sincronizacao-google.md`](docs/catalogo-sincronizacao-google.md) — Design-only specification for future Google Business Profile sync (no write code, no API request, strict single-location guard).
- [`docs/research-design-decisions.md`](docs/research-design-decisions.md) — Settled research & design decisions, unconfirmed items, and exact next steps (documentation only; no invented balances, prices, or quality claims).
- [`docs/painel-local.md`](docs/painel-local.md) — Local operational dashboard usage guide (`painel.html`).
- [`docs/graphify-local.md`](docs/graphify-local.md) — Isolated local Graphify CLI guide (`scripts/graphify-local.sh`), fallback literal search workflow, and artefact hygiene.
- [`docs/graphify-audit-benchmark.md`](docs/graphify-audit-benchmark.md) — Graphify provenance/security audit and small vs large-context benchmarks.
- [`docs/reversa-audit.md`](docs/reversa-audit.md) — Read-only Reversa audit (not installed, not executed).

## Credits

Visible credit follows Pedro's approved honest-credit rule:

- **Pedro Tenório** — Direction and approval.
- **Antigravity** — Already appears in commits.
- **Gemini** — Needs no separate credit because Gemini and Antigravity are the same Google house.
- **Obi-Two** (coordination/review) and **Groq** (second opinion) — Credited only where there was real participation in that slice.

Integrity rules: no fake accounts, no invented e-mails, no rewriting old history, and no `Co-Authored-By` trailers with invented identities. Any future commit credit follows this rule without fabricating identities.

## Cache and Fresh Updates

GitHub Pages does not let this repository set its own cache headers, and phones have no Ctrl+F5. Freshness is forced by versioned asset URLs instead:

1. Before every publish, run `node scripts/stamp-assets.mjs <new-version>` with a version never used before, for example `node scripts/stamp-assets.mjs 20261225-1`. It rewrites every local CSS, JavaScript and favicon reference in the root HTML files to `?v=<new-version>`, so browsers treat them as new addresses and fetch the new files.
2. `node scripts/check-consent.mjs` fails if any local CSS, JavaScript or favicon reference loses its `?v=` version.
3. The public catalog read in `assets/js/main.js` uses `cache: 'no-store'`, so package data is fetched fresh on every visit.
4. The HTML page itself can stay in a browser cache for a short time on GitHub Pages. After that window, the new HTML points to the new asset version and everything updates together.

## Review Before Merge or Deploy

All diffs, plans, and external sends must pass [`.agents/agents/immanuel-kant.md`](.agents/agents/immanuel-kant.md) and Pedro's explicit approval before merging to `main`, altering `CNAME`/DNS, or deploying.
