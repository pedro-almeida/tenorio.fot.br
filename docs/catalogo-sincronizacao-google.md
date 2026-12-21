<!--
[PT-BR]: Documento de design (sem código de escrita) para sincronização futura do catálogo do backend com o Perfil da Empresa no Google de Tenório Fotografias, com bloqueio rígido de localização única e dry-run obrigatório.
[EN-GB]: Design-only specification (no write code) for future synchronization from the backend catalog to the Tenório Fotografias Google Business Profile, with strict single-location allowlist and mandatory dry-run diff.
[AI-CTX]:
@llm-context: Design specification at docs/catalogo-sincronizacao-google.md.
@llm-invariant: Design only — zero Google write code, zero API access request, zero credential creation, and hard refusal of any location other than the single configured Tenório Fotografias allowlisted location (including the Estácio Juazeiro do Norte profile).
@llm-security: Requires OAuth owner authorization, secrets stored strictly outside git, dry-run diff approval before first real write, rollback via catalog version restore, and audit logging of every sync attempt.
-->

# Google Business Profile Sync — Design Only (`Tenório Fotografias`)

> **Status:** Design only. No Google write code, no Google Business Profile API access request, and no OAuth credentials are created or executed in this phase.

---

## 1. Architecture & Single Source of Truth

- **Source of truth:** The Rust + PostgreSQL backend catalog module (`GET /api/publico/catalogo` and internal `CatalogStore`).
- **Sync direction:** Strictly one-way (`Backend Catalog -> Google Business Profile`) for approved public profile fields only:
  - Services (`services`)
  - Hours (`hours`)
  - Public description (`description`)
  - Commercial phone (`commercial_phone`)
  - Website (`site`)
- **Explicitly excluded from sync:** No posts, no promotional offers, no photo uploads, no reviews, no client data, no private addresses, and no document numbers.

---

## 2. Single-Location Hard Guard (Zero Cross-Profile Risk)

The owner's Google account may manage more than one business profile (including the **Estácio Juazeiro do Norte** profile). The sync worker must enforce a fail-closed single-location guard before any network call:

1. **Configuration-only identifier:** The exact Google Business Profile location resource name (e.g. `accounts/<ACCOUNT_ID>/locations/<LOCATION_ID>`) is supplied strictly via runtime configuration outside git (e.g. `GOOGLE_GBP_TENORIO_LOCATION_ID`) paired with a single-entry allowlist (`GOOGLE_GBP_ALLOWED_LOCATION_ID`). Neither value is ever guessed or hardcoded in source control.
2. **Startup refusal:** The worker refuses to start or execute when either variable is missing, empty, malformed, contains whitespace, or when `GOOGLE_GBP_TENORIO_LOCATION_ID !== GOOGLE_GBP_ALLOWED_LOCATION_ID`.
3. **No list-and-pick behavior:** The worker must **never** call `locations.list` to auto-select or iterate across locations in the Google account. It targets only the exact configured Tenório Fotografias location identifier.
4. **Hard refusal of any other location:** Any target other than the single allowlisted Tenório Fotografias location — explicitly including the **Estácio Juazeiro do Norte** profile — is rejected before any read-for-write or write API call is constructed.
5. **Identity sanity check on read:** During dry-run read of the configured location, the worker verifies that the returned location title/website matches Tenório Fotografias (`tenorio.fot.br`) before generating a diff; any mismatch aborts immediately with a non-zero exit and audit log entry.

---

## 3. Mandatory Dry-Run Diff & Approval Gate

1. **Dry-run mode is the default (`--dry-run`):**
   - Reads the current backend catalog snapshot (capturing `version` and `updated_at`).
   - Reads the current Google Business Profile fields (`services`, `hours`, `description`, `phone`, `site`) for the allowlisted location only.
   - Computes a field-by-field diff (`field`, `google_current`, `catalog_desired`) and prints/stores it without issuing any `PATCH` or `PUT`.
2. **Explicit approval before first real write:**
   - The first real write (and any write after a schema or field-mapping change) requires Pedro's explicit sign-off on the dry-run diff plus Immanuel Kant review (`APPROVE`).
   - Applying writes requires an explicit opt-in flag (`--apply --confirm-catalog-version=<N>`) that aborts if the backend catalog `version` changed since the reviewed dry-run.

---

## 4. Prerequisites, OAuth, Credentials & Operations

- **API access prerequisite:** Google Business Profile API access must be formally approved by Google for the project before any live read or write is attempted. Access is **not** requested in this phase.
- **OAuth owner authorization:** Uses OAuth 2.0 authorized directly by the business owner (`owner` role) with the minimum required Business Profile scope. Never uses shared or third-party credentials.
- **Credential storage outside git:** OAuth client secrets and refresh tokens live exclusively in the local/VPS secret vault or environment variables outside the repository. Zero credentials, tokens, or `.env` files may ever enter git.
- **Quota & backoff:** Respects Google Business Profile API rate limits with single-location calls (no bulk polling), exponential backoff on `429`/`5xx`, and a hard cap on retries per run.
- **Google review delay:** Updates to description, hours, phone, site, or services may enter Google's moderation/review queue and take minutes to days to appear publicly. The worker treats `200 OK` as "submitted for Google processing" and records the returned state rather than assuming immediate public visibility.
- **Rollback strategy:** Because every catalog edit in PostgreSQL increments `catalog_profile.version` and writes `old_value` / `new_value` to `catalog_audit_log`, rollback restores the previous approved catalog values in the backend (creating a new monotonic version and audit entry) and re-runs the dry-run -> approved sync cycle against Google.
- **Audit logging for every sync attempt:** Every run (dry-run, refused guard check, failed API call, or applied write) records an immutable audit record containing: timestamp, operator/actor ID, backend `catalog_version`, target location ID hash/redacted identifier, mode (`dry_run` | `apply`), field diff summary, HTTP status/outcome, and error reason if failed.

---

## 5. Non-Goals in This Phase

- No Google API client dependency added to `backend/Cargo.toml`.
- No Google API access request submitted.
- No OAuth credentials or tokens created.
- No read-for-write or write calls executed against any Google profile (and Estácio Juazeiro do Norte remains completely untouched).
