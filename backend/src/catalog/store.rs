/*
[PT-BR]: Trait CatalogStore, validação compartilhada, semente aprovada e implementação em memória com auditoria atômica.
[EN-GB]: CatalogStore trait, shared validation, approved public seed constructor, and in-memory implementation with atomic audit logging.
[AI-CTX]:
@llm-context: Catalog store abstraction and in-memory adapter at backend/src/catalog/store.rs.
@llm-invariant: Approved seed contains strictly public catalog data in integer cents; no-op writes return the catalog unchanged without emitting misleading audit rows.
@llm-security: Validates positive integer cents, non-negative treated photos, non-empty strings, and HTTPS site URLs before mutating state.
*/

use std::sync::RwLock;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use uuid::Uuid;

use crate::catalog::models::{
    is_valid_https_url, CatalogActor, CatalogAuditEntry, CatalogItemKind, CatalogItemRecord,
    PublicCatalogResponse, PublicExtraPhotoItem, PublicPackageItem, UpdateCatalogItemRequest,
    UpdateCatalogProfileRequest, ITEM_COMPLETO, ITEM_ESSENCIAL, ITEM_EXTRA_PHOTO, ITEM_PREMIUM,
};
use crate::error::ApiError;

pub const SEED_BRAND: &str = "Tenório Fotografias";
pub const SEED_COMMERCIAL_PHONE: &str = "(88) 98126-0225";
pub const SEED_SITE: &str = "https://tenorio.fot.br/";
pub const SEED_INSTAGRAM: &str = "@tenorio.fot.br";
pub const SEED_HOURS: &str = "Segunda a sábado, 08:00-20:00, com agendamento. Domingo fechado.";
pub const SEED_DESCRIPTION: &str = "Tenório Fotografias, de Pedro Tenório, fotógrafo no Cariri. Retratos profissionais, formatura, gestante, família, fotografia corporativa e eventos, com direção simples de postura, expressão e luz para quem não sabe posar. Atendimento em Juazeiro do Norte, Crato e Barbalha, com agendamento de segunda a sábado. Preço aberto antes de fechar e nenhuma foto vai para o portfólio sem autorização. O que o olho esquece, a luz guarda.";

pub const SEED_SERVICE_AREAS: &[&str] = &["Juazeiro do Norte", "Crato", "Barbalha"];
pub const SEED_SERVICES: &[&str] = &[
    "Retrato profissional",
    "Fotografia de formatura",
    "Ensaio gestante e família",
    "Fotografia corporativa",
    "Fotografia de eventos",
];

#[derive(Debug, Clone)]
pub struct CatalogSnapshot {
    pub brand: String,
    pub commercial_phone: String,
    pub site: String,
    pub instagram: String,
    pub hours: String,
    pub description: String,
    pub service_areas: Vec<String>,
    pub services: Vec<String>,
    pub items: Vec<CatalogItemRecord>,
    pub version: i64,
    pub updated_at: DateTime<Utc>,
}

impl CatalogSnapshot {
    pub fn approved_seed(now: DateTime<Utc>) -> Self {
        Self {
            brand: SEED_BRAND.to_string(),
            commercial_phone: SEED_COMMERCIAL_PHONE.to_string(),
            site: SEED_SITE.to_string(),
            instagram: SEED_INSTAGRAM.to_string(),
            hours: SEED_HOURS.to_string(),
            description: SEED_DESCRIPTION.to_string(),
            service_areas: SEED_SERVICE_AREAS
                .iter()
                .map(|s| (*s).to_string())
                .collect(),
            services: SEED_SERVICES.iter().map(|s| (*s).to_string()).collect(),
            items: vec![
                CatalogItemRecord {
                    item_id: ITEM_ESSENCIAL.to_string(),
                    kind: CatalogItemKind::Package,
                    name: "Essencial".to_string(),
                    treated_photos: 20,
                    pix_price_cents: 29_990,
                    card_price_cents: Some(32_990),
                    sort_order: 1,
                    updated_at: now,
                },
                CatalogItemRecord {
                    item_id: ITEM_COMPLETO.to_string(),
                    kind: CatalogItemKind::Package,
                    name: "Completo".to_string(),
                    treated_photos: 35,
                    pix_price_cents: 39_990,
                    card_price_cents: Some(43_990),
                    sort_order: 2,
                    updated_at: now,
                },
                CatalogItemRecord {
                    item_id: ITEM_PREMIUM.to_string(),
                    kind: CatalogItemKind::Package,
                    name: "Premium".to_string(),
                    treated_photos: 50,
                    pix_price_cents: 49_990,
                    card_price_cents: Some(54_990),
                    sort_order: 3,
                    updated_at: now,
                },
                CatalogItemRecord {
                    item_id: ITEM_EXTRA_PHOTO.to_string(),
                    kind: CatalogItemKind::ExtraPhoto,
                    name: "Foto extra tratada".to_string(),
                    treated_photos: 1,
                    pix_price_cents: 1_000,
                    card_price_cents: None,
                    sort_order: 4,
                    updated_at: now,
                },
            ],
            version: 1,
            updated_at: now,
        }
    }

    pub fn to_public_response(&self) -> Result<PublicCatalogResponse, ApiError> {
        let mut sorted_items = self.items.clone();
        sorted_items.sort_by(|a, b| {
            a.sort_order
                .cmp(&b.sort_order)
                .then_with(|| a.item_id.cmp(&b.item_id))
        });

        let mut packages = Vec::new();
        let mut extra_photo = None;

        for item in sorted_items {
            match item.kind {
                CatalogItemKind::Package => {
                    let card_price_cents = item.card_price_cents.ok_or_else(|| {
                        ApiError::Internal(format!(
                            "package '{}' missing card_price_cents",
                            item.item_id
                        ))
                    })?;
                    packages.push(PublicPackageItem {
                        item_id: item.item_id,
                        name: item.name,
                        treated_photos: item.treated_photos,
                        pix_price_cents: item.pix_price_cents,
                        card_price_cents,
                        sort_order: item.sort_order,
                    });
                }
                CatalogItemKind::ExtraPhoto => {
                    extra_photo = Some(PublicExtraPhotoItem {
                        item_id: item.item_id,
                        name: item.name,
                        price_cents: item.pix_price_cents,
                        sort_order: item.sort_order,
                    });
                }
            }
        }

        let extra_photo = extra_photo.ok_or_else(|| {
            ApiError::Internal("catalog missing required extra_photo item".to_string())
        })?;

        Ok(PublicCatalogResponse {
            brand: self.brand.clone(),
            commercial_phone: self.commercial_phone.clone(),
            site: self.site.clone(),
            instagram: self.instagram.clone(),
            service_areas: self.service_areas.clone(),
            hours: self.hours.clone(),
            description: self.description.clone(),
            services: self.services.clone(),
            packages,
            extra_photo,
            version: self.version,
            updated_at: self.updated_at,
        })
    }
}

#[derive(Debug, Clone)]
pub struct AuditChange {
    pub target: String,
    pub old_value: String,
    pub new_value: String,
}

#[derive(Debug, Clone)]
pub struct ValidatedItemUpdate {
    pub name: String,
    pub treated_photos: i32,
    pub pix_price_cents: i64,
    pub card_price_cents: Option<i64>,
    pub changes: Vec<AuditChange>,
}

pub fn validate_item_update(
    current: &CatalogItemRecord,
    req: &UpdateCatalogItemRequest,
) -> Result<ValidatedItemUpdate, ApiError> {
    if req.name.is_none()
        && req.treated_photos.is_none()
        && req.pix_price_cents.is_none()
        && req.card_price_cents.is_none()
        && req.price_cents.is_none()
    {
        return Err(ApiError::BadRequest(
            "at least one editable item field must be provided".to_string(),
        ));
    }

    let next_name = match &req.name {
        Some(raw) => normalize_non_empty(raw, "name", 120)?,
        None => current.name.clone(),
    };

    let next_treated_photos = match req.treated_photos {
        Some(count) => {
            if count < 0 {
                return Err(ApiError::BadRequest(
                    "treated_photos must be non-negative".to_string(),
                ));
            }
            count
        }
        None => current.treated_photos,
    };

    let (next_pix, next_card) = match current.kind {
        CatalogItemKind::Package => {
            if req.price_cents.is_some() {
                return Err(ApiError::BadRequest(
                    "packages use pix_price_cents and card_price_cents, not price_cents"
                        .to_string(),
                ));
            }
            let pix = match req.pix_price_cents {
                Some(v) => validate_positive_cents(v, "pix_price_cents")?,
                None => current.pix_price_cents,
            };
            let card = match req.card_price_cents {
                Some(v) => Some(validate_positive_cents(v, "card_price_cents")?),
                None => current.card_price_cents,
            };
            (pix, card)
        }
        CatalogItemKind::ExtraPhoto => {
            if req.card_price_cents.is_some() {
                return Err(ApiError::BadRequest(
                    "extra_photo does not accept card_price_cents".to_string(),
                ));
            }
            let next_price = match (req.price_cents, req.pix_price_cents) {
                (Some(a), Some(b)) if a != b => {
                    return Err(ApiError::BadRequest(
                        "price_cents and pix_price_cents must match when both are provided"
                            .to_string(),
                    ));
                }
                (Some(v), _) | (_, Some(v)) => validate_positive_cents(v, "price_cents")?,
                (None, None) => current.pix_price_cents,
            };
            (next_price, None)
        }
    };

    let mut changes = Vec::new();
    if next_name != current.name {
        changes.push(AuditChange {
            target: format!("item:{}.name", current.item_id),
            old_value: current.name.clone(),
            new_value: next_name.clone(),
        });
    }
    if next_treated_photos != current.treated_photos {
        changes.push(AuditChange {
            target: format!("item:{}.treated_photos", current.item_id),
            old_value: current.treated_photos.to_string(),
            new_value: next_treated_photos.to_string(),
        });
    }
    if next_pix != current.pix_price_cents {
        let field_name = match current.kind {
            CatalogItemKind::Package => "pix_price_cents",
            CatalogItemKind::ExtraPhoto => "price_cents",
        };
        changes.push(AuditChange {
            target: format!("item:{}.{field_name}", current.item_id),
            old_value: current.pix_price_cents.to_string(),
            new_value: next_pix.to_string(),
        });
    }
    if next_card != current.card_price_cents {
        changes.push(AuditChange {
            target: format!("item:{}.card_price_cents", current.item_id),
            old_value: current
                .card_price_cents
                .map(|v| v.to_string())
                .unwrap_or_default(),
            new_value: next_card.map(|v| v.to_string()).unwrap_or_default(),
        });
    }

    Ok(ValidatedItemUpdate {
        name: next_name,
        treated_photos: next_treated_photos,
        pix_price_cents: next_pix,
        card_price_cents: next_card,
        changes,
    })
}

#[derive(Debug, Clone)]
pub struct ValidatedProfileUpdate {
    pub brand: String,
    pub commercial_phone: String,
    pub site: String,
    pub instagram: String,
    pub hours: String,
    pub description: String,
    pub service_areas: Vec<String>,
    pub services: Vec<String>,
    pub areas_changed: bool,
    pub services_changed: bool,
    pub changes: Vec<AuditChange>,
}

pub fn validate_profile_update(
    current: &CatalogSnapshot,
    req: &UpdateCatalogProfileRequest,
) -> Result<ValidatedProfileUpdate, ApiError> {
    if req.brand.is_none()
        && req.commercial_phone.is_none()
        && req.site.is_none()
        && req.instagram.is_none()
        && req.hours.is_none()
        && req.description.is_none()
        && req.service_areas.is_none()
        && req.services.is_none()
    {
        return Err(ApiError::BadRequest(
            "at least one editable profile field must be provided".to_string(),
        ));
    }

    let brand = match &req.brand {
        Some(v) => normalize_non_empty(v, "brand", 120)?,
        None => current.brand.clone(),
    };
    let commercial_phone = match &req.commercial_phone {
        Some(v) => normalize_non_empty(v, "commercial_phone", 40)?,
        None => current.commercial_phone.clone(),
    };
    let site = match &req.site {
        Some(v) => {
            let trimmed = normalize_non_empty(v, "site", 240)?;
            if !is_valid_https_url(&trimmed) {
                return Err(ApiError::BadRequest(
                    "site must be a valid absolute HTTPS URL".to_string(),
                ));
            }
            trimmed
        }
        None => current.site.clone(),
    };
    let instagram = match &req.instagram {
        Some(v) => {
            let trimmed = normalize_non_empty(v, "instagram", 80)?;
            if !trimmed.starts_with('@') || trimmed.len() < 2 {
                return Err(ApiError::BadRequest(
                    "instagram must start with '@'".to_string(),
                ));
            }
            trimmed
        }
        None => current.instagram.clone(),
    };
    let hours = match &req.hours {
        Some(v) => normalize_non_empty(v, "hours", 240)?,
        None => current.hours.clone(),
    };
    let description = match &req.description {
        Some(v) => normalize_non_empty(v, "description", 1200)?,
        None => current.description.clone(),
    };
    let service_areas = match &req.service_areas {
        Some(list) => normalize_string_list(list, "service_areas", 20, 100)?,
        None => current.service_areas.clone(),
    };
    let services = match &req.services {
        Some(list) => normalize_string_list(list, "services", 20, 120)?,
        None => current.services.clone(),
    };

    let mut changes = Vec::new();
    if brand != current.brand {
        changes.push(AuditChange {
            target: "profile.brand".to_string(),
            old_value: current.brand.clone(),
            new_value: brand.clone(),
        });
    }
    if commercial_phone != current.commercial_phone {
        changes.push(AuditChange {
            target: "profile.commercial_phone".to_string(),
            old_value: current.commercial_phone.clone(),
            new_value: commercial_phone.clone(),
        });
    }
    if site != current.site {
        changes.push(AuditChange {
            target: "profile.site".to_string(),
            old_value: current.site.clone(),
            new_value: site.clone(),
        });
    }
    if instagram != current.instagram {
        changes.push(AuditChange {
            target: "profile.instagram".to_string(),
            old_value: current.instagram.clone(),
            new_value: instagram.clone(),
        });
    }
    if hours != current.hours {
        changes.push(AuditChange {
            target: "profile.hours".to_string(),
            old_value: current.hours.clone(),
            new_value: hours.clone(),
        });
    }
    if description != current.description {
        changes.push(AuditChange {
            target: "profile.description".to_string(),
            old_value: current.description.clone(),
            new_value: description.clone(),
        });
    }
    let areas_changed = service_areas != current.service_areas;
    if areas_changed {
        changes.push(AuditChange {
            target: "profile.service_areas".to_string(),
            old_value: current.service_areas.join(" | "),
            new_value: service_areas.join(" | "),
        });
    }
    let services_changed = services != current.services;
    if services_changed {
        changes.push(AuditChange {
            target: "profile.services".to_string(),
            old_value: current.services.join(" | "),
            new_value: services.join(" | "),
        });
    }

    Ok(ValidatedProfileUpdate {
        brand,
        commercial_phone,
        site,
        instagram,
        hours,
        description,
        service_areas,
        services,
        areas_changed,
        services_changed,
        changes,
    })
}

fn validate_positive_cents(value: i64, field: &str) -> Result<i64, ApiError> {
    if value <= 0 {
        return Err(ApiError::BadRequest(format!(
            "{field} must be a positive integer in cents"
        )));
    }
    Ok(value)
}

fn normalize_non_empty(raw: &str, field: &str, max_chars: usize) -> Result<String, ApiError> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    Ok(trimmed.to_string())
}

fn normalize_string_list(
    raw: &[String],
    field: &str,
    max_items: usize,
    max_chars: usize,
) -> Result<Vec<String>, ApiError> {
    if raw.is_empty() {
        return Err(ApiError::BadRequest(format!(
            "{field} must contain at least one entry"
        )));
    }
    if raw.len() > max_items {
        return Err(ApiError::BadRequest(format!(
            "{field} must contain at most {max_items} entries"
        )));
    }
    let mut out = Vec::with_capacity(raw.len());
    for entry in raw {
        let normalized = normalize_non_empty(entry, field, max_chars)?;
        if out
            .iter()
            .any(|existing: &String| existing.eq_ignore_ascii_case(&normalized))
        {
            return Err(ApiError::BadRequest(format!(
                "{field} must not contain duplicate entries"
            )));
        }
        out.push(normalized);
    }
    Ok(out)
}

#[async_trait]
pub trait CatalogStore: Send + Sync {
    async fn get_public_catalog(&self) -> Result<PublicCatalogResponse, ApiError>;

    async fn update_item(
        &self,
        item_id: &str,
        req: UpdateCatalogItemRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError>;

    async fn update_profile(
        &self,
        req: UpdateCatalogProfileRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError>;

    async fn list_audit(&self, limit: i64) -> Result<Vec<CatalogAuditEntry>, ApiError>;
}

struct InMemoryCatalogState {
    snapshot: CatalogSnapshot,
    audit: Vec<CatalogAuditEntry>,
}

pub struct InMemoryCatalogStore {
    state: RwLock<InMemoryCatalogState>,
}

impl Default for InMemoryCatalogStore {
    fn default() -> Self {
        Self::new()
    }
}

impl InMemoryCatalogStore {
    pub fn new() -> Self {
        Self {
            state: RwLock::new(InMemoryCatalogState {
                snapshot: CatalogSnapshot::approved_seed(Utc::now()),
                audit: Vec::new(),
            }),
        }
    }
}

#[async_trait]
impl CatalogStore for InMemoryCatalogStore {
    async fn get_public_catalog(&self) -> Result<PublicCatalogResponse, ApiError> {
        let guard = self
            .state
            .read()
            .map_err(|_| ApiError::Internal("catalog lock poisoned".to_string()))?;
        guard.snapshot.to_public_response()
    }

    async fn update_item(
        &self,
        item_id: &str,
        req: UpdateCatalogItemRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| ApiError::Internal("catalog lock poisoned".to_string()))?;

        let Some(index) = guard
            .snapshot
            .items
            .iter()
            .position(|item| item.item_id == item_id)
        else {
            return Err(ApiError::NotFound(format!(
                "catalog item '{item_id}' not found"
            )));
        };

        let validated = validate_item_update(&guard.snapshot.items[index], &req)?;
        if validated.changes.is_empty() {
            // No-op write: return current catalog unchanged without incrementing version or emitting audit rows.
            return guard.snapshot.to_public_response();
        }

        let now = Utc::now();
        let item = &mut guard.snapshot.items[index];
        item.name = validated.name;
        item.treated_photos = validated.treated_photos;
        item.pix_price_cents = validated.pix_price_cents;
        item.card_price_cents = validated.card_price_cents;
        item.updated_at = now;

        guard.snapshot.version += 1;
        guard.snapshot.updated_at = now;

        for change in validated.changes {
            guard.audit.push(CatalogAuditEntry {
                audit_id: Uuid::new_v4(),
                actor_user_id: actor.user_id,
                actor_username: actor.username.clone(),
                target: change.target,
                old_value: change.old_value,
                new_value: change.new_value,
                created_at: now,
            });
        }

        guard.snapshot.to_public_response()
    }

    async fn update_profile(
        &self,
        req: UpdateCatalogProfileRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError> {
        let mut guard = self
            .state
            .write()
            .map_err(|_| ApiError::Internal("catalog lock poisoned".to_string()))?;

        let validated = validate_profile_update(&guard.snapshot, &req)?;
        if validated.changes.is_empty() {
            return guard.snapshot.to_public_response();
        }

        let now = Utc::now();
        guard.snapshot.brand = validated.brand;
        guard.snapshot.commercial_phone = validated.commercial_phone;
        guard.snapshot.site = validated.site;
        guard.snapshot.instagram = validated.instagram;
        guard.snapshot.hours = validated.hours;
        guard.snapshot.description = validated.description;
        guard.snapshot.service_areas = validated.service_areas;
        guard.snapshot.services = validated.services;
        guard.snapshot.version += 1;
        guard.snapshot.updated_at = now;

        for change in validated.changes {
            guard.audit.push(CatalogAuditEntry {
                audit_id: Uuid::new_v4(),
                actor_user_id: actor.user_id,
                actor_username: actor.username.clone(),
                target: change.target,
                old_value: change.old_value,
                new_value: change.new_value,
                created_at: now,
            });
        }

        guard.snapshot.to_public_response()
    }

    async fn list_audit(&self, limit: i64) -> Result<Vec<CatalogAuditEntry>, ApiError> {
        let guard = self
            .state
            .read()
            .map_err(|_| ApiError::Internal("catalog lock poisoned".to_string()))?;
        let capped = limit.clamp(1, 200) as usize;
        let mut entries = guard.audit.clone();
        entries.reverse();
        entries.truncate(capped);
        Ok(entries)
    }
}
