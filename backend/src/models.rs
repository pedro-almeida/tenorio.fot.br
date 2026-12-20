/*
[PT-BR]: Modelos de dados para upload de metadados de galeria, envio de seleção e retorno compatível com selections.json (Zorya Photo).
[EN-GB]: Data models for gallery metadata upload, selection submission, and Zorya Photo selections.json response format.
[AI-CTX]:
@llm-context: Domain models at backend/src/models.rs.
@llm-invariant: Contains strictly synthetic/opaque metadata references (no image binaries, no personal data).
@llm-workflow: Mirrors Zorya Photo gallery/selections.json contract with schema_version 1.0.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const SELECTIONS_SCHEMA_VERSION: &str = "1.0";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryItem {
    pub item_id: String,
    pub filename: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct UpsertGalleryRequest {
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub items: Vec<GalleryItem>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GalleryMetadata {
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub items: Vec<GalleryItem>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct SubmitSelectionRequest {
    pub client_ref: String,
    pub selected_ids: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionRecord {
    pub selection_id: Uuid,
    pub gallery_id: String,
    pub client_ref: String,
    pub selected_ids: Vec<String>,
    pub selected_count: i32,
    pub extra_count: i32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub notes: Option<String>,
    pub submitted_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SelectionsDocument {
    pub schema_version: String,
    pub gallery_id: String,
    pub title: String,
    pub package_limit: i32,
    pub latest_selection: Option<SelectionRecord>,
    pub history: Vec<SelectionRecord>,
}
