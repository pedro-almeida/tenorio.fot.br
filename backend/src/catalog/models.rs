/*
[PT-BR]: Modelos de dados, configuração de imagem Meta, formatação exata em centavos e gerador CSV do catálogo público.
[EN-GB]: Data models, Meta image configuration, exact integer-cent formatting, and Meta CSV generator for the public catalog.
[AI-CTX]:
@llm-context: Catalog domain models and CSV helpers at backend/src/catalog/models.rs.
@llm-invariant: Monetary values are strictly i64 integer cents with zero floating-point math; Meta CSV fails closed when CATALOG_META_IMAGE_URL is unset or invalid.
@llm-security: PublicCatalogResponse exposes only approved public fields; request structs deny unknown JSON fields.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::error::ApiError;

pub const ITEM_ESSENCIAL: &str = "pacote-essencial";
pub const ITEM_COMPLETO: &str = "pacote-completo";
pub const ITEM_PREMIUM: &str = "pacote-premium";
pub const ITEM_EXTRA_PHOTO: &str = "foto-extra-tratada";

#[derive(Debug, Clone, Default)]
pub struct CatalogConfig {
    pub meta_image_url: Option<String>,
}

impl CatalogConfig {
    pub fn from_env() -> Self {
        let meta_image_url = std::env::var("CATALOG_META_IMAGE_URL")
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty());
        Self { meta_image_url }
    }

    pub fn validated_meta_image_url(&self) -> Result<&str, ApiError> {
        let raw = self.meta_image_url.as_deref().map(str::trim).unwrap_or("");
        if !is_valid_https_url(raw) {
            return Err(ApiError::ServiceUnavailable(
                "CATALOG_META_IMAGE_URL is not configured with a valid absolute HTTPS URL"
                    .to_string(),
            ));
        }
        Ok(raw)
    }
}

pub fn is_valid_https_url(raw: &str) -> bool {
    let Some(rest) = raw.strip_prefix("https://") else {
        return false;
    };
    if rest.is_empty() || raw.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return false;
    }
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    !host.is_empty() && host.contains('.') && !host.starts_with('.') && !host.ends_with('.')
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CatalogItemKind {
    Package,
    ExtraPhoto,
}

impl CatalogItemKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CatalogItemKind::Package => "package",
            CatalogItemKind::ExtraPhoto => "extra_photo",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "package" => Ok(CatalogItemKind::Package),
            "extra_photo" => Ok(CatalogItemKind::ExtraPhoto),
            other => Err(format!("unsupported catalog item kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogItemRecord {
    pub item_id: String,
    pub kind: CatalogItemKind,
    pub name: String,
    pub treated_photos: i32,
    pub pix_price_cents: i64,
    pub card_price_cents: Option<i64>,
    pub sort_order: i32,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicPackageItem {
    pub item_id: String,
    pub name: String,
    pub treated_photos: i32,
    pub pix_price_cents: i64,
    pub card_price_cents: i64,
    pub sort_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicExtraPhotoItem {
    pub item_id: String,
    pub name: String,
    pub price_cents: i64,
    pub sort_order: i32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicCatalogResponse {
    pub brand: String,
    pub commercial_phone: String,
    pub site: String,
    pub instagram: String,
    pub service_areas: Vec<String>,
    pub hours: String,
    pub description: String,
    pub services: Vec<String>,
    pub packages: Vec<PublicPackageItem>,
    pub extra_photo: PublicExtraPhotoItem,
    pub version: i64,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogActor {
    pub user_id: Uuid,
    pub username: String,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateCatalogItemRequest {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub treated_photos: Option<i32>,
    #[serde(default)]
    pub pix_price_cents: Option<i64>,
    #[serde(default)]
    pub card_price_cents: Option<i64>,
    #[serde(default)]
    pub price_cents: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct UpdateCatalogProfileRequest {
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub commercial_phone: Option<String>,
    #[serde(default)]
    pub site: Option<String>,
    #[serde(default)]
    pub instagram: Option<String>,
    #[serde(default)]
    pub hours: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub service_areas: Option<Vec<String>>,
    #[serde(default)]
    pub services: Option<Vec<String>>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogAuditEntry {
    pub audit_id: Uuid,
    pub actor_user_id: Uuid,
    pub actor_username: String,
    pub target: String,
    pub old_value: String,
    pub new_value: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogAuditResponse {
    pub entries: Vec<CatalogAuditEntry>,
}

pub fn format_cents_meta_brl(cents: i64) -> String {
    let whole = cents / 100;
    let frac = (cents % 100).abs();
    format!("{whole}.{frac:02} BRL")
}

pub fn format_cents_brl_ptbr(cents: i64) -> String {
    let negative = cents < 0;
    let abs = cents.unsigned_abs();
    let whole = abs / 100;
    let frac = abs % 100;
    let whole_str = format_thousands_dot(whole);
    if negative {
        format!("-R$ {whole_str},{frac:02}")
    } else {
        format!("R$ {whole_str},{frac:02}")
    }
}

fn format_thousands_dot(value: u64) -> String {
    let digits = value.to_string();
    let len = digits.len();
    let mut out = String::with_capacity(len + len / 3);
    for (idx, ch) in digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push('.');
        }
        out.push(ch);
    }
    out
}

pub fn escape_csv_field(value: &str) -> String {
    if value.contains([',', '"', '\n', '\r']) {
        let escaped = value.replace('"', "\"\"");
        format!("\"{escaped}\"")
    } else {
        value.to_string()
    }
}

pub fn render_meta_catalog_csv(catalog: &PublicCatalogResponse, image_link: &str) -> String {
    let mut out =
        String::from("id,title,description,availability,condition,price,link,image_link,brand\n");
    let base_link = format!("{}/#pacotes", catalog.site.trim_end_matches('/'));

    for pkg in &catalog.packages {
        let title = format!("Pacote {}", pkg.name);
        let description = format!(
            "Pacote {}: {} fotos tratadas em alta resolução. Valor no cartão: {}.",
            pkg.name,
            pkg.treated_photos,
            format_cents_brl_ptbr(pkg.card_price_cents),
        );
        let price = format_cents_meta_brl(pkg.pix_price_cents);
        let row = [
            pkg.item_id.as_str(),
            title.as_str(),
            description.as_str(),
            "in stock",
            "new",
            price.as_str(),
            base_link.as_str(),
            image_link,
            catalog.brand.as_str(),
        ];
        append_csv_row(&mut out, &row);
    }

    let extra = &catalog.extra_photo;
    let extra_description = "Foto extra tratada adicional em alta resolução.";
    let extra_price = format_cents_meta_brl(extra.price_cents);
    let extra_row = [
        extra.item_id.as_str(),
        extra.name.as_str(),
        extra_description,
        "in stock",
        "new",
        extra_price.as_str(),
        base_link.as_str(),
        image_link,
        catalog.brand.as_str(),
    ];
    append_csv_row(&mut out, &extra_row);

    out
}

fn append_csv_row(out: &mut String, cols: &[&str]) {
    for (idx, col) in cols.iter().enumerate() {
        if idx > 0 {
            out.push(',');
        }
        out.push_str(&escape_csv_field(col));
    }
    out.push('\n');
}
