<!--
[PT-BR]: Regras de segurança, proteção de segredos, configuração de MCP sem chaves em repositório e integridade da branch principal.
[EN-GB]: Security rules governing secret isolation, environment-only MCP authentication, safe DOM/network handling, and main branch protection.
[AI-CTX]:
@llm-context: Workspace rule automatically discovered from .agents/rules/security.md.
@llm-invariant: Zero API keys, tokens, passwords, or private credentials may ever be committed to git; external MCP endpoints must read secrets exclusively from environment variables.
@llm-security: Enforces secret hygiene, EXIF privacy stripping, safe DOM APIs, rel="noopener noreferrer", and branch/DNS immutability without approval.
-->

# Security & Secret Hygiene Rules

## 1. Zero Secrets in Version Control

1. Never commit API keys, bearer tokens, passwords, `.env` files, or private certificates anywhere in the repository or commit history.
2. External service configurations such as `.agents/mcp_config.json` (`https://mcp.espectroipe.com.br/mcp`) must reference credentials solely through environment variable placeholders (e.g., `${ESPECTROIPE_MCP_TOKEN}`).
3. Ensure `.gitignore` continues ignoring `.env`, `.env.*`, logs, and temporary files.

## 2. Client-Side & Media Security

1. **Safe DOM Rendering**: Populate dynamic elements (such as `#portfolio-grid` and `#form-aviso` fallback links) exclusively via `document.createElement`, `document.createTextNode`, and `.textContent`. Never pass dynamic or external strings into `innerHTML`.
2. **External Links**: Every `target="_blank"` anchor must include `rel="noopener noreferrer"`.
3. **Zero Server/Network Submission & No E-mail Exposure**: `#form-orcamento` operates strictly client-side via `wa.me` deep-links and clipboard copy, with zero `fetch()` requests and zero published e-mail addresses.
4. **Media Privacy**: Strip EXIF, GPS, XMP, ICC, camera serial numbers, and author metadata from all exported `.webp` assets before staging or committing.

## 3. Branch, Domain & Deployment Protection

1. Never modify `main`, `CNAME`, DNS records, or GitHub Pages deployment settings unless Pedro explicitly instructs and Immanuel Kant's review returns `APPROVE`.
2. Verify all security invariants automatically via `node scripts/check-consent.mjs` prior to committing.
