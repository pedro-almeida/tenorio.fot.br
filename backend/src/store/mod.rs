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
    CreatePrintReleaseRequest, CreateSyntheticMediaRequest, DecidePublicationApprovalRequest,
    DownloadRecord, EditQueueStatus, GalleryMetadata, PrintReleaseRecord,
    PublicationApprovalRecord, PublicationApprovalStatus, RecordDownloadRequest,
    RequestPublicationApprovalRequest, SelectionRecord, SelectionsDocument, SubmitSelectionRequest,
    SyntheticMediaRecord, UpdateEditQueueRequest, UpsertGalleryRequest, SELECTIONS_SCHEMA_VERSION,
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

    async fn create_synthetic_media(
        &self,
        gallery_id: &str,
        req: CreateSyntheticMediaRequest,
    ) -> Result<SyntheticMediaRecord, ApiError>;
    async fn list_synthetic_media(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<SyntheticMediaRecord>, ApiError>;
    async fn update_edit_queue(
        &self,
        gallery_id: &str,
        media_id: Uuid,
        req: UpdateEditQueueRequest,
    ) -> Result<SyntheticMediaRecord, ApiError>;

    async fn record_download(
        &self,
        gallery_id: &str,
        actor_role: &str,
        actor_ref: &str,
        req: RecordDownloadRequest,
    ) -> Result<DownloadRecord, ApiError>;
    async fn list_downloads(&self, gallery_id: &str) -> Result<Vec<DownloadRecord>, ApiError>;

    async fn create_print_release(
        &self,
        gallery_id: &str,
        issued_by: &str,
        req: CreatePrintReleaseRequest,
    ) -> Result<PrintReleaseRecord, ApiError>;
    async fn list_print_releases(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PrintReleaseRecord>, ApiError>;
    async fn revoke_print_release(
        &self,
        gallery_id: &str,
        release_id: Uuid,
    ) -> Result<PrintReleaseRecord, ApiError>;

    async fn request_publication_approval(
        &self,
        gallery_id: &str,
        requested_by: &str,
        req: RequestPublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError>;
    async fn list_publication_approvals(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PublicationApprovalRecord>, ApiError>;
    async fn decide_publication_approval(
        &self,
        gallery_id: &str,
        approval_id: Uuid,
        decided_by: &str,
        req: DecidePublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError>;
}

pub fn reject_literal_pii(field_name: &str, value: &str) -> Result<(), ApiError> {
    if value.contains('@') && value.contains('.') {
        return Err(ApiError::BadRequest(format!(
            "{field_name} must not contain literal email addresses"
        )));
    }
    let digit_count = value.chars().filter(|c| c.is_ascii_digit()).count();
    let only_digits_and_punct = !value.is_empty()
        && value
            .chars()
            .all(|c| c.is_ascii_digit() || matches!(c, '.' | '-' | '/' | ' '));
    if only_digits_and_punct && (digit_count == 11 || digit_count == 14) {
        return Err(ApiError::BadRequest(format!(
            "{field_name} must not contain literal personal document numbers"
        )));
    }
    Ok(())
}

pub fn validate_synthetic_media_request(
    gallery: &GalleryMetadata,
    req: &CreateSyntheticMediaRequest,
) -> Result<(), ApiError> {
    if req.item_id.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "item_id must not be empty".to_string(),
        ));
    }
    if !gallery.items.iter().any(|i| i.item_id == req.item_id) {
        return Err(ApiError::BadRequest(format!(
            "item_id '{}' does not exist in gallery '{}'",
            req.item_id, gallery.gallery_id
        )));
    }
    let synthetic_ref = req.synthetic_ref.trim();
    if synthetic_ref.is_empty() || !synthetic_ref.starts_with("syn://") {
        return Err(ApiError::BadRequest(
            "synthetic_ref must start with 'syn://'".to_string(),
        ));
    }
    reject_literal_pii("synthetic_ref", synthetic_ref)?;
    if req.filename.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "filename must not be empty".to_string(),
        ));
    }
    if !matches!(
        req.mime_type.trim(),
        "image/webp" | "image/jpeg" | "image/png" | "image/tiff"
    ) {
        return Err(ApiError::BadRequest(
            "mime_type must be image/webp, image/jpeg, image/png, or image/tiff".to_string(),
        ));
    }
    if req.width_px <= 0 || req.height_px <= 0 {
        return Err(ApiError::BadRequest(
            "width_px and height_px must be positive".to_string(),
        ));
    }
    let checksum = req.checksum_sha256.trim();
    if checksum.len() != 64 || !checksum.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::BadRequest(
            "checksum_sha256 must be a 64-character hex SHA-256 digest".to_string(),
        ));
    }
    if let Some(ref editor) = req.assigned_editor {
        reject_literal_pii("assigned_editor", editor)?;
    }
    if let Some(ref notes) = req.editor_notes {
        reject_literal_pii("editor_notes", notes)?;
    }
    Ok(())
}

pub fn validate_print_release_request(req: &CreatePrintReleaseRequest) -> Result<(), ApiError> {
    let recipient = req.recipient_ref.trim();
    if recipient.is_empty() {
        return Err(ApiError::BadRequest(
            "recipient_ref must not be empty".to_string(),
        ));
    }
    reject_literal_pii("recipient_ref", recipient)?;
    if req.allowed_media_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "allowed_media_ids must contain at least one media_id".to_string(),
        ));
    }
    if req.max_print_size.trim().is_empty() {
        return Err(ApiError::BadRequest(
            "max_print_size must not be empty".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_publication_approval_request(
    req: &RequestPublicationApprovalRequest,
) -> Result<(), ApiError> {
    if req.auto_publish == Some(true) {
        return Err(ApiError::BadRequest(
            "automatic publication is permanently OFF; explicit human approval is required"
                .to_string(),
        ));
    }
    if req.media_ids.is_empty() {
        return Err(ApiError::BadRequest(
            "media_ids must contain at least one media_id".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_publication_decision_request(
    req: &DecidePublicationApprovalRequest,
) -> Result<(), ApiError> {
    let note = req.human_decision_note.trim();
    if note.is_empty() {
        return Err(ApiError::BadRequest(
            "human_decision_note must not be empty".to_string(),
        ));
    }
    reject_literal_pii("human_decision_note", note)?;
    if req.approve && !req.explicit_human_confirmation {
        return Err(ApiError::BadRequest(
            "explicit_human_confirmation must be true to approve publication".to_string(),
        ));
    }
    Ok(())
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
    media: HashMap<String, Vec<SyntheticMediaRecord>>,
    downloads: HashMap<String, Vec<DownloadRecord>>,
    print_releases: HashMap<String, Vec<PrintReleaseRecord>>,
    publication_approvals: HashMap<String, Vec<PublicationApprovalRecord>>,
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

    async fn create_synthetic_media(
        &self,
        gallery_id: &str,
        req: CreateSyntheticMediaRequest,
    ) -> Result<SyntheticMediaRecord, ApiError> {
        let mut state = self.inner.write().await;
        let gallery = state
            .galleries
            .get(gallery_id)
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        validate_synthetic_media_request(gallery, &req)?;

        let list = state.media.entry(gallery_id.to_string()).or_default();
        if list.iter().any(|m| m.item_id == req.item_id) {
            return Err(ApiError::Conflict(format!(
                "synthetic media record already exists for item_id '{}'",
                req.item_id
            )));
        }

        let now = Utc::now();
        let record = SyntheticMediaRecord {
            media_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            item_id: req.item_id,
            synthetic_ref: req.synthetic_ref.trim().to_string(),
            filename: req.filename.trim().to_string(),
            mime_type: req.mime_type.trim().to_string(),
            width_px: req.width_px,
            height_px: req.height_px,
            checksum_sha256: req.checksum_sha256.trim().to_ascii_lowercase(),
            watermark_profile: req
                .watermark_profile
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .unwrap_or("proof_grid")
                .to_string(),
            edit_status: EditQueueStatus::Queued,
            editor_notes: req
                .editor_notes
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            assigned_editor: req
                .assigned_editor
                .as_deref()
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_string),
            created_at: now,
            updated_at: now,
        };
        list.insert(0, record.clone());
        Ok(record)
    }

    async fn list_synthetic_media(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<SyntheticMediaRecord>, ApiError> {
        let state = self.inner.read().await;
        if !state.galleries.contains_key(gallery_id) {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        Ok(state.media.get(gallery_id).cloned().unwrap_or_default())
    }

    async fn update_edit_queue(
        &self,
        gallery_id: &str,
        media_id: Uuid,
        req: UpdateEditQueueRequest,
    ) -> Result<SyntheticMediaRecord, ApiError> {
        if let Some(ref notes) = req.editor_notes {
            reject_literal_pii("editor_notes", notes)?;
        }
        if let Some(ref editor) = req.assigned_editor {
            reject_literal_pii("assigned_editor", editor)?;
        }
        let mut state = self.inner.write().await;
        let list = state
            .media
            .get_mut(gallery_id)
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        let record = list
            .iter_mut()
            .find(|m| m.media_id == media_id)
            .ok_or_else(|| ApiError::NotFound("synthetic media record not found".to_string()))?;

        record.edit_status = req.edit_status;
        if let Some(notes) = req.editor_notes {
            let trimmed = notes.trim();
            record.editor_notes = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        if let Some(editor) = req.assigned_editor {
            let trimmed = editor.trim();
            record.assigned_editor = if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            };
        }
        record.updated_at = Utc::now();
        Ok(record.clone())
    }

    async fn record_download(
        &self,
        gallery_id: &str,
        actor_role: &str,
        actor_ref: &str,
        req: RecordDownloadRequest,
    ) -> Result<DownloadRecord, ApiError> {
        let mut state = self.inner.write().await;
        let media_exists = state
            .media
            .get(gallery_id)
            .map(|list| list.iter().any(|m| m.media_id == req.media_id))
            .unwrap_or(false);
        if !media_exists {
            return Err(ApiError::NotFound(
                "synthetic media record not found in gallery".to_string(),
            ));
        }

        let record = DownloadRecord {
            download_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            media_id: req.media_id,
            actor_role: actor_role.to_string(),
            actor_ref: actor_ref.to_string(),
            format: req.format,
            recorded_at: Utc::now(),
        };
        state
            .downloads
            .entry(gallery_id.to_string())
            .or_default()
            .insert(0, record.clone());
        Ok(record)
    }

    async fn list_downloads(&self, gallery_id: &str) -> Result<Vec<DownloadRecord>, ApiError> {
        let state = self.inner.read().await;
        if !state.galleries.contains_key(gallery_id) {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        Ok(state.downloads.get(gallery_id).cloned().unwrap_or_default())
    }

    async fn create_print_release(
        &self,
        gallery_id: &str,
        issued_by: &str,
        req: CreatePrintReleaseRequest,
    ) -> Result<PrintReleaseRecord, ApiError> {
        validate_print_release_request(&req)?;
        let mut state = self.inner.write().await;
        let media_list = state
            .media
            .get(gallery_id)
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        let known_ids: HashSet<Uuid> = media_list.iter().map(|m| m.media_id).collect();
        for id in &req.allowed_media_ids {
            if !known_ids.contains(id) {
                return Err(ApiError::BadRequest(format!(
                    "unknown media_id '{id}' in print release"
                )));
            }
        }

        let record = PrintReleaseRecord {
            release_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            recipient_ref: req.recipient_ref.trim().to_string(),
            allowed_media_ids: req.allowed_media_ids,
            max_print_size: req.max_print_size.trim().to_string(),
            personal_use_only: req.personal_use_only,
            issued_by: issued_by.to_string(),
            issued_at: Utc::now(),
            revoked_at: None,
        };
        state
            .print_releases
            .entry(gallery_id.to_string())
            .or_default()
            .insert(0, record.clone());
        Ok(record)
    }

    async fn list_print_releases(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PrintReleaseRecord>, ApiError> {
        let state = self.inner.read().await;
        if !state.galleries.contains_key(gallery_id) {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        Ok(state
            .print_releases
            .get(gallery_id)
            .cloned()
            .unwrap_or_default())
    }

    async fn revoke_print_release(
        &self,
        gallery_id: &str,
        release_id: Uuid,
    ) -> Result<PrintReleaseRecord, ApiError> {
        let mut state = self.inner.write().await;
        let list = state
            .print_releases
            .get_mut(gallery_id)
            .ok_or_else(|| ApiError::NotFound("print release not found".to_string()))?;
        let record = list
            .iter_mut()
            .find(|r| r.release_id == release_id)
            .ok_or_else(|| ApiError::NotFound("print release not found".to_string()))?;
        if record.revoked_at.is_none() {
            record.revoked_at = Some(Utc::now());
        }
        Ok(record.clone())
    }

    async fn request_publication_approval(
        &self,
        gallery_id: &str,
        requested_by: &str,
        req: RequestPublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError> {
        validate_publication_approval_request(&req)?;
        let mut state = self.inner.write().await;
        let media_list = state
            .media
            .get(gallery_id)
            .ok_or_else(|| ApiError::NotFound(format!("gallery '{gallery_id}' not found")))?;
        let known_ids: HashSet<Uuid> = media_list.iter().map(|m| m.media_id).collect();
        for id in &req.media_ids {
            if !known_ids.contains(id) {
                return Err(ApiError::BadRequest(format!(
                    "unknown media_id '{id}' in publication approval request"
                )));
            }
        }

        let record = PublicationApprovalRecord {
            approval_id: Uuid::new_v4(),
            gallery_id: gallery_id.to_string(),
            media_ids: req.media_ids,
            status: PublicationApprovalStatus::PendingHumanApproval,
            auto_publish: false,
            requested_by: requested_by.to_string(),
            requested_at: Utc::now(),
            decided_by: None,
            decided_at: None,
            human_decision_note: None,
            explicit_human_confirmation: false,
        };
        state
            .publication_approvals
            .entry(gallery_id.to_string())
            .or_default()
            .insert(0, record.clone());
        Ok(record)
    }

    async fn list_publication_approvals(
        &self,
        gallery_id: &str,
    ) -> Result<Vec<PublicationApprovalRecord>, ApiError> {
        let state = self.inner.read().await;
        if !state.galleries.contains_key(gallery_id) {
            return Err(ApiError::NotFound(format!(
                "gallery '{gallery_id}' not found"
            )));
        }
        Ok(state
            .publication_approvals
            .get(gallery_id)
            .cloned()
            .unwrap_or_default())
    }

    async fn decide_publication_approval(
        &self,
        gallery_id: &str,
        approval_id: Uuid,
        decided_by: &str,
        req: DecidePublicationApprovalRequest,
    ) -> Result<PublicationApprovalRecord, ApiError> {
        validate_publication_decision_request(&req)?;
        let mut state = self.inner.write().await;
        let list = state
            .publication_approvals
            .get_mut(gallery_id)
            .ok_or_else(|| ApiError::NotFound("publication approval not found".to_string()))?;
        let record = list
            .iter_mut()
            .find(|a| a.approval_id == approval_id)
            .ok_or_else(|| ApiError::NotFound("publication approval not found".to_string()))?;

        if record.status != PublicationApprovalStatus::PendingHumanApproval {
            return Err(ApiError::Conflict(
                "publication approval has already been decided".to_string(),
            ));
        }

        record.status = if req.approve {
            PublicationApprovalStatus::ApprovedForManualPublish
        } else {
            PublicationApprovalStatus::Rejected
        };
        record.auto_publish = false;
        record.decided_by = Some(decided_by.to_string());
        record.decided_at = Some(Utc::now());
        record.human_decision_note = Some(req.human_decision_note.trim().to_string());
        record.explicit_human_confirmation = req.explicit_human_confirmation;
        Ok(record.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::GalleryItem;

    fn sample_gallery() -> GalleryMetadata {
        let now = Utc::now();
        GalleryMetadata {
            gallery_id: "syn-gal-01".to_string(),
            title: "Synthetic Gallery 01".to_string(),
            package_limit: 5,
            items: vec![GalleryItem {
                item_id: "item-01".to_string(),
                filename: "SYN_0001.webp".to_string(),
                label: Some("Proof 01".to_string()),
            }],
            created_at: now,
            updated_at: now,
        }
    }

    #[test]
    fn pii_guard_blocks_email_and_cpf_like_values_but_allows_synthetic_refs() {
        assert!(reject_literal_pii("recipient_ref", "client-syn-001").is_ok());
        assert!(reject_literal_pii("recipient_ref", "person@example.com").is_err());
        assert!(reject_literal_pii("recipient_ref", "123.456.789-01").is_err());
    }

    #[test]
    fn publication_approval_permanently_blocks_auto_publish_and_requires_human_confirmation() {
        let auto_req = RequestPublicationApprovalRequest {
            media_ids: vec![Uuid::new_v4()],
            auto_publish: Some(true),
        };
        assert!(matches!(
            validate_publication_approval_request(&auto_req),
            Err(ApiError::BadRequest(_))
        ));

        let unconfirmed = DecidePublicationApprovalRequest {
            approve: true,
            explicit_human_confirmation: false,
            human_decision_note: "Reviewed locally".to_string(),
        };
        assert!(matches!(
            validate_publication_decision_request(&unconfirmed),
            Err(ApiError::BadRequest(_))
        ));

        let confirmed = DecidePublicationApprovalRequest {
            approve: true,
            explicit_human_confirmation: true,
            human_decision_note: "Human reviewer approved for manual publication".to_string(),
        };
        assert!(validate_publication_decision_request(&confirmed).is_ok());
    }

    #[test]
    fn synthetic_media_validation_requires_syn_scheme_and_sha256_hex() {
        let gal = sample_gallery();
        let valid = CreateSyntheticMediaRequest {
            item_id: "item-01".to_string(),
            synthetic_ref: "syn://zorya/syn-gal-01/SYN_0001.webp".to_string(),
            filename: "SYN_0001.webp".to_string(),
            mime_type: "image/webp".to_string(),
            width_px: 2048,
            height_px: 1365,
            checksum_sha256: "a".repeat(64),
            watermark_profile: None,
            assigned_editor: Some("editor-syn-01".to_string()),
            editor_notes: None,
        };
        assert!(validate_synthetic_media_request(&gal, &valid).is_ok());

        let mut bad_ref = valid.clone();
        bad_ref.synthetic_ref = "https://external.example/photo.webp".to_string();
        assert!(validate_synthetic_media_request(&gal, &bad_ref).is_err());
    }
}
