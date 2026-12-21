/*
[PT-BR]: Implementação PostgreSQL (SQLx) do CatalogStore com transações atômicas, controle de versão e auditoria de alterações.
[EN-GB]: PostgreSQL (SQLx) implementation of CatalogStore with atomic transactions, monotonic versioning, and change audit logging.
[AI-CTX]:
@llm-context: PostgreSQL catalog store adapter at backend/src/catalog/postgres.rs.
@llm-invariant: Catalog writes and audit inserts always execute inside a single PostgreSQL transaction; seed helper never overwrites existing owner edits.
@llm-security: Uses parameterized runtime queries and BIGINT integer cents; zero compile-time DB requirement.
*/

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use sqlx::{PgPool, Postgres, Row, Transaction};
use uuid::Uuid;

use crate::catalog::models::{
    CatalogActor, CatalogAuditEntry, CatalogItemKind, CatalogItemRecord, PublicCatalogResponse,
    UpdateCatalogItemRequest, UpdateCatalogProfileRequest,
};
use crate::catalog::store::{
    validate_item_update, validate_profile_update, CatalogSnapshot, CatalogStore,
};
use crate::error::ApiError;

#[derive(Clone)]
pub struct PgCatalogStore {
    pool: PgPool,
}

impl PgCatalogStore {
    pub fn new(pool: PgPool) -> Self {
        Self { pool }
    }

    /// Idempotent seed guard for startup/tests.
    /// Rule: inserts approved public catalog data ONLY when missing; never duplicates
    /// rows and never overwrites an owner edit made later.
    pub async fn ensure_seeded(&self) -> Result<(), ApiError> {
        let seed = CatalogSnapshot::approved_seed(Utc::now());
        let mut tx = self.pool.begin().await?;

        sqlx::query(
            "INSERT INTO catalog_profile (
                profile_id, brand, commercial_phone, site, instagram, hours, description, version, updated_at
             ) VALUES (1, $1, $2, $3, $4, $5, $6, $7, $8)
             ON CONFLICT (profile_id) DO NOTHING",
        )
        .bind(&seed.brand)
        .bind(&seed.commercial_phone)
        .bind(&seed.site)
        .bind(&seed.instagram)
        .bind(&seed.hours)
        .bind(&seed.description)
        .bind(seed.version)
        .bind(seed.updated_at)
        .execute(&mut *tx)
        .await?;

        let area_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM catalog_service_areas")
            .fetch_one(&mut *tx)
            .await?;
        if area_count == 0 {
            for (idx, area) in seed.service_areas.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO catalog_service_areas (area_name, sort_order)
                     VALUES ($1, $2)
                     ON CONFLICT (area_name) DO NOTHING",
                )
                .bind(area)
                .bind((idx + 1) as i32)
                .execute(&mut *tx)
                .await?;
            }
        }

        let service_count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM catalog_services")
            .fetch_one(&mut *tx)
            .await?;
        if service_count == 0 {
            for (idx, service) in seed.services.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO catalog_services (service_name, sort_order)
                     VALUES ($1, $2)
                     ON CONFLICT (service_name) DO NOTHING",
                )
                .bind(service)
                .bind((idx + 1) as i32)
                .execute(&mut *tx)
                .await?;
            }
        }

        for item in &seed.items {
            sqlx::query(
                "INSERT INTO catalog_items (
                    item_id, kind, name, treated_photos, pix_price_cents, card_price_cents, sort_order, updated_at
                 ) VALUES ($1, $2, $3, $4, $5, $6, $7, $8)
                 ON CONFLICT (item_id) DO NOTHING",
            )
            .bind(&item.item_id)
            .bind(item.kind.as_str())
            .bind(&item.name)
            .bind(item.treated_photos)
            .bind(item.pix_price_cents)
            .bind(item.card_price_cents)
            .bind(item.sort_order)
            .bind(item.updated_at)
            .execute(&mut *tx)
            .await?;
        }

        tx.commit().await?;
        Ok(())
    }
}

fn map_item_row(row: &sqlx::postgres::PgRow) -> Result<CatalogItemRecord, ApiError> {
    let raw_kind: String = row.try_get("kind")?;
    let kind = CatalogItemKind::from_str_checked(&raw_kind).map_err(ApiError::Internal)?;
    Ok(CatalogItemRecord {
        item_id: row.try_get("item_id")?,
        kind,
        name: row.try_get("name")?,
        treated_photos: row.try_get("treated_photos")?,
        pix_price_cents: row.try_get("pix_price_cents")?,
        card_price_cents: row.try_get("card_price_cents")?,
        sort_order: row.try_get("sort_order")?,
        updated_at: row.try_get("updated_at")?,
    })
}

async fn load_snapshot_tx(
    tx: &mut Transaction<'_, Postgres>,
    for_update: bool,
) -> Result<CatalogSnapshot, ApiError> {
    let profile_sql = if for_update {
        "SELECT brand, commercial_phone, site, instagram, hours, description, version, updated_at
         FROM catalog_profile
         WHERE profile_id = 1
         FOR UPDATE"
    } else {
        "SELECT brand, commercial_phone, site, instagram, hours, description, version, updated_at
         FROM catalog_profile
         WHERE profile_id = 1"
    };

    let profile_row = sqlx::query(profile_sql)
        .fetch_optional(&mut **tx)
        .await?
        .ok_or_else(|| ApiError::Internal("catalog_profile is not seeded".to_string()))?;

    let area_rows = sqlx::query(
        "SELECT area_name FROM catalog_service_areas ORDER BY sort_order ASC, area_name ASC",
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut service_areas = Vec::with_capacity(area_rows.len());
    for row in area_rows {
        service_areas.push(row.try_get("area_name")?);
    }

    let service_rows = sqlx::query(
        "SELECT service_name FROM catalog_services ORDER BY sort_order ASC, service_name ASC",
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut services = Vec::with_capacity(service_rows.len());
    for row in service_rows {
        services.push(row.try_get("service_name")?);
    }

    let item_rows = sqlx::query(
        "SELECT item_id, kind, name, treated_photos, pix_price_cents, card_price_cents, sort_order, updated_at
         FROM catalog_items
         ORDER BY sort_order ASC, item_id ASC",
    )
    .fetch_all(&mut **tx)
    .await?;
    let mut items = Vec::with_capacity(item_rows.len());
    for row in &item_rows {
        items.push(map_item_row(row)?);
    }

    Ok(CatalogSnapshot {
        brand: profile_row.try_get("brand")?,
        commercial_phone: profile_row.try_get("commercial_phone")?,
        site: profile_row.try_get("site")?,
        instagram: profile_row.try_get("instagram")?,
        hours: profile_row.try_get("hours")?,
        description: profile_row.try_get("description")?,
        service_areas,
        services,
        items,
        version: profile_row.try_get("version")?,
        updated_at: profile_row.try_get("updated_at")?,
    })
}

async fn insert_audit_row(
    tx: &mut Transaction<'_, Postgres>,
    actor: &CatalogActor,
    target: &str,
    old_value: &str,
    new_value: &str,
    created_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO catalog_audit_log (
            audit_id, actor_user_id, actor_username, target, old_value, new_value, created_at
         ) VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(Uuid::new_v4())
    .bind(actor.user_id)
    .bind(&actor.username)
    .bind(target)
    .bind(old_value)
    .bind(new_value)
    .bind(created_at)
    .execute(&mut **tx)
    .await?;
    Ok(())
}

#[async_trait]
impl CatalogStore for PgCatalogStore {
    async fn get_public_catalog(&self) -> Result<PublicCatalogResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let snapshot = load_snapshot_tx(&mut tx, false).await?;
        tx.commit().await?;
        snapshot.to_public_response()
    }

    async fn update_item(
        &self,
        item_id: &str,
        req: UpdateCatalogItemRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let mut snapshot = load_snapshot_tx(&mut tx, true).await?;

        let Some(index) = snapshot
            .items
            .iter()
            .position(|item| item.item_id == item_id)
        else {
            return Err(ApiError::NotFound(format!(
                "catalog item '{item_id}' not found"
            )));
        };

        let validated = validate_item_update(&snapshot.items[index], &req)?;
        if validated.changes.is_empty() {
            tx.commit().await?;
            return snapshot.to_public_response();
        }

        let now = Utc::now();
        sqlx::query(
            "UPDATE catalog_items
             SET name = $2,
                 treated_photos = $3,
                 pix_price_cents = $4,
                 card_price_cents = $5,
                 updated_at = $6
             WHERE item_id = $1",
        )
        .bind(item_id)
        .bind(&validated.name)
        .bind(validated.treated_photos)
        .bind(validated.pix_price_cents)
        .bind(validated.card_price_cents)
        .bind(now)
        .execute(&mut *tx)
        .await?;

        let next_version: i64 = sqlx::query_scalar(
            "UPDATE catalog_profile
             SET version = version + 1,
                 updated_at = $1
             WHERE profile_id = 1
             RETURNING version",
        )
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;

        for change in &validated.changes {
            insert_audit_row(
                &mut tx,
                actor,
                &change.target,
                &change.old_value,
                &change.new_value,
                now,
            )
            .await?;
        }

        tx.commit().await?;

        let item = &mut snapshot.items[index];
        item.name = validated.name;
        item.treated_photos = validated.treated_photos;
        item.pix_price_cents = validated.pix_price_cents;
        item.card_price_cents = validated.card_price_cents;
        item.updated_at = now;
        snapshot.version = next_version;
        snapshot.updated_at = now;

        snapshot.to_public_response()
    }

    async fn update_profile(
        &self,
        req: UpdateCatalogProfileRequest,
        actor: &CatalogActor,
    ) -> Result<PublicCatalogResponse, ApiError> {
        let mut tx = self.pool.begin().await?;
        let mut snapshot = load_snapshot_tx(&mut tx, true).await?;

        let validated = validate_profile_update(&snapshot, &req)?;
        if validated.changes.is_empty() {
            tx.commit().await?;
            return snapshot.to_public_response();
        }

        let now = Utc::now();
        let next_version: i64 = sqlx::query_scalar(
            "UPDATE catalog_profile
             SET brand = $1,
                 commercial_phone = $2,
                 site = $3,
                 instagram = $4,
                 hours = $5,
                 description = $6,
                 version = version + 1,
                 updated_at = $7
             WHERE profile_id = 1
             RETURNING version",
        )
        .bind(&validated.brand)
        .bind(&validated.commercial_phone)
        .bind(&validated.site)
        .bind(&validated.instagram)
        .bind(&validated.hours)
        .bind(&validated.description)
        .bind(now)
        .fetch_one(&mut *tx)
        .await?;

        if validated.areas_changed {
            sqlx::query("DELETE FROM catalog_service_areas")
                .execute(&mut *tx)
                .await?;
            for (idx, area) in validated.service_areas.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO catalog_service_areas (area_name, sort_order) VALUES ($1, $2)",
                )
                .bind(area)
                .bind((idx + 1) as i32)
                .execute(&mut *tx)
                .await?;
            }
        }

        if validated.services_changed {
            sqlx::query("DELETE FROM catalog_services")
                .execute(&mut *tx)
                .await?;
            for (idx, service) in validated.services.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO catalog_services (service_name, sort_order) VALUES ($1, $2)",
                )
                .bind(service)
                .bind((idx + 1) as i32)
                .execute(&mut *tx)
                .await?;
            }
        }

        for change in &validated.changes {
            insert_audit_row(
                &mut tx,
                actor,
                &change.target,
                &change.old_value,
                &change.new_value,
                now,
            )
            .await?;
        }

        tx.commit().await?;

        snapshot.brand = validated.brand;
        snapshot.commercial_phone = validated.commercial_phone;
        snapshot.site = validated.site;
        snapshot.instagram = validated.instagram;
        snapshot.hours = validated.hours;
        snapshot.description = validated.description;
        snapshot.service_areas = validated.service_areas;
        snapshot.services = validated.services;
        snapshot.version = next_version;
        snapshot.updated_at = now;

        snapshot.to_public_response()
    }

    async fn list_audit(&self, limit: i64) -> Result<Vec<CatalogAuditEntry>, ApiError> {
        let capped = limit.clamp(1, 200);
        let rows = sqlx::query(
            "SELECT audit_id, actor_user_id, actor_username, target, old_value, new_value, created_at
             FROM catalog_audit_log
             ORDER BY created_at DESC, audit_id DESC
             LIMIT $1",
        )
        .bind(capped)
        .fetch_all(&self.pool)
        .await?;

        let mut entries = Vec::with_capacity(rows.len());
        for row in rows {
            entries.push(CatalogAuditEntry {
                audit_id: row.try_get("audit_id")?,
                actor_user_id: row.try_get("actor_user_id")?,
                actor_username: row.try_get("actor_username")?,
                target: row.try_get("target")?,
                old_value: row.try_get("old_value")?,
                new_value: row.try_get("new_value")?,
                created_at: row.try_get("created_at")?,
            });
        }
        Ok(entries)
    }
}
