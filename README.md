<!--
[PT-BR]: Documentação do projeto Tenório Fotografia (Modelo B), instruções de prévia local, validação de consentimento e configuração segura de MCP e VPS.
[EN-GB]: Project documentation for Tenório Fotografia (Modelo B), local preview instructions, consent validation, and secure MCP/VPS configuration.
[AI-CTX]:
@llm-context: Repository README.md for tenorio.fot.br Modelo B static site.
@llm-invariant: Zero build dependencies required for GitHub Pages; zero secrets committed; preview and consent checks run locally before any merge.
@llm-governance: Documents folder structure, consent gate, AI disclosure modal, Immanuel Kant reviewer, and env-var-only MCP setup.
-->

# Tenório Fotografia (`tenorio.fot.br`) — Modelo B

100% static front-end (semantic HTML5, pure CSS3, vanilla JS — zero build step) built for **GitHub Pages**, following the **Modelo B** light minimalist direction with pure black-and-white IDV, local **Chakra Petch** typography, a consent-gated portfolio gallery, a `pt-BR` AI transparency modal, and Kantian deontological governance under `.agents/`.

## Structure

```text
tenorio.fot.br/
├── index.html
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
    │   ├── logo-tenorio.webp
    │   └── portfolio/
    │       └── *.webp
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

## Automated Consent, Mozok Header & Security Check

Run the verification script with Node.js:

```bash
node scripts/check-consent.mjs
```

It checks:
- 100% parity between `assets/data/consent-registry.json`, `assets/js/consent-registry.js`, and files in `assets/img/portfolio/`.
- Explicit blocking of unconsented photos, unsigned contracts, minors, `Dayane Holanda`, and unauthorized `Carla Luiza` / `Magda` / `Agna`.
- Simple literal `serviço · cidade` titles and descriptive `pt-BR` `alt` attributes.
- Trilingual Mozok headers (`[PT-BR]:`, `[EN-GB]:`, `[AI-CTX]:`) across all text system files.
- Secret hygiene in `.agents/mcp_config.json` (`${ESPECTROIPE_MCP_TOKEN}` placeholder only) and sole-agent rule under `.agents/agents/`.

## MCP Configuration (Environment Variable Only)

`.agents/mcp_config.json` points to `https://mcp.espectroipe.com.br/mcp` and reads authentication strictly from `ESPECTROIPE_MCP_TOKEN`:

```bash
export ESPECTROIPE_MCP_TOKEN="your-token-here"
```

Never commit tokens, keys, or `.env` files to git.

## Future VPS Quote Endpoint & WhatsApp Fallback

All public channels and endpoint settings live in `SITE_CONFIG` at the top of `assets/js/main.js`:
- While `SITE_CONFIG.quoteEndpoint` is empty (`""`), the form validates required fields (`nome`, `tipo`, `cidade`) and opens WhatsApp with a pre-filled `pt-BR` message (plus quick clipboard copy).
- Once the VPS endpoint is live (e.g., `https://api.tenorio.fot.br/orcamento`), set `SITE_CONFIG.quoteEndpoint`. Any network failure or 6s timeout automatically falls back to WhatsApp so the client always gets a response.

## Review Before Merge or Deploy

All diffs, plans, and external sends must pass [`.agents/agents/immanuel-kant.md`](.agents/agents/immanuel-kant.md) and Pedro's explicit approval before merging to `main`, altering `CNAME`/DNS, or deploying.
