/*
[PT-BR]: Contrato de armazenamento, validação compartilhada e implementação em memória para testes sintéticos de aceitação.
[EN-GB]: Storage trait, shared validation helpers, and in-memory implementation for synthetic acceptance tests.
[AI-CTX]:
@llm-context: Store abstraction module at backend/src/store/mod.rs.
@llm-invariant: Rejects empty identifiers, negative package limits, duplicate item IDs, and unknown selected IDs.
@llm-workflow: Shares exact validation semantics between InMemoryGalleryStore and PgGalleryStore.
*/

pub mod postgres;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use async_trait::async_trait;
use chrono::Utc;
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::error::ApiError;
use crate::models::{
    GalleryMetadata, SelectionRecord, SelectionsDocument, SubmitSelectionRequest,
    UpsertGalleryRequest, SELECTIONS_SCHEMA_VERSION,
};

#[async_trait]
pub trait GalleryStore: Send + Sync {
    async fn upsert_gallery(&self, req: UpsertGalleryRequest) -> Result<GalleryMetadata, ApiError>;
    async fn get_gallery(&self, gallery_id: &str) -> Result<Option<GalleryMetadata>, ApiError>;
    async fn submit_selection(
        &self,
        gallery_id: &str,
        req: SubmitSelectionRequest,
    ) -> Result<SelectionRecord, ApiError>;
    async fn get_selections_document(
        &self,
        gallery_id: &str,
    ) -> Result<Option<SelectionsDocument>, ApiError>;
}

pub fn validate_gallery_request(req: &UpsertGalleryRequest) -> Result<(), ApiError> {
    if req.gallery_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "gallery_id must not be empty".to_string(),
        ));
    }
    if req.title.trim().is_empty() {
        return Err(ApiError::BadRequest("title must not be empty".to_string()));
    }
    if req.package_limit < 0 {
        return Err(ApiError::BadRequest(
            "package_limit must be non-negative".to_string(),
        ));
    }
    if req.items.is_empty() {
        return Err(ApiError::BadRequest(
            "items must contain at least one entry".to_string(),
        ));
    }
    let mut seen = HashSet::new();
    for item in &req.items {
        if item.item_id.trim().is_empty() || item.filename.trim().is_empty() {
            return Err(ApiError::BadRequest(
                "each item must have non-empty item_id and filename".to_string(),
            ));
        }
        if !seen.insert(item.item_id.as_str()) {
            return Err(ApiError::BadRequest(format!(
                "duplicate item_id: {}",
                item.item_id
            )));
        }
    }
    Ok(())
}

pub fn validate_and_normalize_selection(
    gallery: &GalleryMetadata,
    req: &SubmitSelectionRequest,
) -> Result<(Vec<String>, i32, i32), ApiError> {
    if req.client_ref.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "client_ref must not be empty".to_string(),
        ));
    }
    let allowed: HashSet<&str> = gallery.items.iter().map(|i| i.item_id.as_str()).collect();
    let mut seen = HashSet::new();
    let mut normalized = Vec::with_capacity(req.selected_ids.len());
    for id in &req.selected_ids {
        if !allowed.contains(id.as_str()) {
            return Err(ApiError::BadRequest(format!(
                "unknown item_id in selection: {id}"
            )));
        }
        if seen.insert(id.as_str()) {
            normalized.push(id.clone());
        }
    }
    let selected_count = i32::try_from(normalized.len())
        .map_err(|_| ApiError::BadRequest("too many selected items".to_string()))?;
    let extra_count = (selected_count - gallery.package_limit).max(0);
    Ok((normalized, selected_count, extra_count))
}

#[derive(Default, Clone)]
pub struct InMemoryGalleryStore {
    inner: Arc<RwLock<InMemoryState>>,
}

#[derive(Default)]
struct InMemoryState {
    galleries: HashMap<String, GalleryMetadata>,
    selections: HashMap<String, Vec<SelectionRecord>>,
}

impl InMemoryGalleryStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl GalleryStore for InMemoryGalleryStore {
    async fn upsert_gallery(&self, req: UpsertGalleryRequest) -> Result<GalleryMetadata, ApiError> {
        validate_gallery_request(&req)?;
        let now = Utc::now();
        let mut state = self.inner.write().await;
        let created_at = state
            .galleries
            .get(&req.gallery_id)
            .map(|g| g.created_at)
            .unwrap_or(now);
        let record = GalleryMetadata {
            gallery_id: req.gallery_id.clone(),
            title: req.title,
            package_limit: req.package_limit,
            items: req.items,
            created_at,
            updated_at: now,
        };
        state.galleries.insert(req.gallery_id, record.clone());
        Ok(record)
    }

    async fn get_gallery(&self, gallery_id: &str) -> Result<Option<GalleryMetadata>, ApiError> {
        let state = self.inner.read().await;
        Ok(state.galleries.get(gallery_id).cloned())
    }

    async fn submit_selection(
        &self,
        gallery_id: &str,
        req: SubmitSelectionRequest,
    ) -> Result<SelectionRecord, ApiError> {
        let mut state = self.inner.write().await;
        let gallery = state
            .galleries
            .get(gallery_id)
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        let (selected_ids, selected_count, extra_count) =
            validate_and_normalize_selection(gallery, &req)?;
        let record = SelectionRecord {
            selection_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            client_ref: req.client_ref,
            selected_ids,
            selected_count,
            extra_count,
            notes: req.notes,
            submitted_at: Utc::now(),
        };
        state
            .selections
            .entry(gallery_id.to_string())
            .or_default()
            .insert(0, record.clone());
        Ok(record)
    }

    async fn get_selections_document(
        &self,
        gallery_id: &str,
    ) -> Result<Option<SelectionsDocument>, ApiError> {
        let state = self.inner.read().await;
        let Some(gallery) = state.galleries.get(gallery_id) else {
            return Ok(None);
        };
        let history = state
            .selections
            .get(gallery_id)
            .cloned()
            .unwrap_or_default();
        let latest_selection = history.first().cloned();
        Ok(Some(SelectionsDocument {
            schema_version: SELECTIONS_SCHEMA_VERSION.to_string(),
            gallery_id: gallery.gallery_id.clone(),
            title: gallery.title.clone(),
            package_limit: gallery.package_limit,
            latest_selection,
            history,
        }))
    }
}
