<!--
[PT-BR]: Regras obrigatórias de consentimento contratual, seleção de fotografias e legendas humanas do portfólio de Tenório Fotografia.
[EN-GB]: Mandatory rules governing contractual marketing consent, portfolio photograph selection, and literal human captions for Tenório Fotografia.
[AI-CTX]:
@llm-context: Workspace rule automatically discovered from .agents/rules/photo.md.
@llm-invariant: Photographs without signed marketing consent, photos containing minors, Dayane Holanda, or unauthorized Carla Luiza/Magda/Agna must never appear in code, assets, or rendered HTML.
@llm-consent: Single source of truth in assets/data/consent-registry.json and assets/js/consent-registry.js, verified by scripts/check-consent.mjs.
-->

# Photo & Contractual Consent Rules

## 1. Contractual & Explicit Marketing Consent Only

1. Publish photographs **exclusively** when `marketingConsent === true`, `containsMinor === false`, and either a signed contract exists (`contractSigned === true`) or Pedro explicitly documented authorization (`pedroAuthorized === true` with documented `authorizationSource`).
2. Currently authorized public portfolio set (exact 11 Instagram items):
   - `A01` (`Talita Duarte`) and `A03`–`A12` (`Tatila Duarte`, `Lyhdyane`, `Ednna Oliveira`, `Mabe Rocha`, `Ensaio externo` A08, `Anna Luiza` — Pedro explicit authorization, `Retrato corporativo` A10, `Wanessa Bandeira`, `Edna Alexsandra` — signed contract + Pedro authorization).
   - `A02` is **explicitly excluded**.
3. Strictly excluded subjects (must never enter `assets/img/` or the gallery):
   - **Minors / children** (`containsMinor !== false` is permanently blocked).
   - **Dayane Holanda** (permanently blocked).
   - **Rafaela**, **Arthur Marques**, **Marcus Vasconcelos**, **Pre-Wedding** (blocked pending verified individual clearances).
   - **Carla Luiza**, **Magda** (including `og-tenorio.jpg` / `magda-*`), and **Agna** (blocked unless specific written site authorization is documented and verified first).
   - **Suynara**, **Talitha** (distinct from `Talita Duarte`), **Denise**, **Jaleco**, **Evo**, and **Batismo**.

## 2. Automatic Consent Gate

1. Never hardcode gallery `<img>` cards directly in `index.html`. The `#portfolio-grid` container must be populated automatically by [`filterAuthorizedPortfolio`](../../assets/js/consent-registry.js) reading the consent registry.
2. Any photo placed under `assets/img/portfolio/` **must** have a matching, authorized entry in both `assets/data/consent-registry.json` and `assets/js/consent-registry.js`.
3. Run `node scripts/check-consent.mjs` before any commit; it must exit `0` confirming disk/registry parity and negative-case blocking.

## 3. Framing, Optimization & Literal Captions

1. **Full Hero Photograph**: Display the primary hero photograph in full (`width: 100%; height: auto;`) without `object-fit: cover` cropping.
2. **Optimization & Privacy**: Strip all EXIF/GPS metadata, export portfolio images as `.webp` (max dimension `1080px`), and provide explicit `width` and `height` attributes.
3. **Human Literal Captions & Location Verification**: All gallery titles must follow the simple format `serviço · local` in `pt-BR` (e.g., `Retrato externo · Horto, Juazeiro do Norte`, `Gestante e família · Horto, Juazeiro do Norte`, `Formatura · Cariri Cearense`). Never invent poetic AI titles (e.g., *"Silêncio de Luz"*) and never guess a city. Resolve locations in strict order: (a) EXIF GPS from the original camera file, (b) verified location from Pedro's Instagram/published portfolio or direct confirmation, (c) fallback `'Cariri Cearense'` when unknown.
4. **Accessibility**: Every photograph requires a descriptive `pt-BR` `alt` attribute and zero text overlaid onto the image surface.
