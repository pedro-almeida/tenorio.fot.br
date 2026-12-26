/*
[PT-BR]: Modelos de dados, configuração de imagem Meta, formatação exata em centavos e gerador CSV do catálogo público.
[EN-GB]: Data models, Meta image configuration, exact integer-cent formatting, and Meta CSV generator for the public catalog.
[AI-CTX]:
@llm-context: Catalog domain models and CSV helpers at backend/src/catalog/models.rs.
@llm-invariant: Monetary values are strictly i64 integer cents with zero floating-point math; Meta CSV lists only the 3 packages with Pedro-approved portfolio photos per package, extra photo price stays in the description from catalog data.
@llm-security: PublicCatalogResponse exposes only approved public fields; request structs deny unknown JSON fields.
*/

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const ITEM_ESSENCIAL: &str = "pacote-essencial";
pub const ITEM_COMPLETO: &str = "pacote-completo";
pub const ITEM_PREMIUM: &str = "pacote-premium";
pub const ITEM_EXTRA_PHOTO: &str = "foto-extra-tratada";

/// Catalog configuration placeholder kept for AppState shape stability.
///
/// The Meta CSV no longer needs `CATALOG_META_IMAGE_URL`: package images are
/// the fixed Pedro-approved portfolio photos in `meta_package_spec` below,
/// so the feed cannot point at an unapproved image through configuration.
/// A stale environment variable with that name is ignored.
#[derive(Debug, Clone, Default)]
pub struct CatalogConfig {
    _private: (),
}

impl CatalogConfig {
    pub fn from_env() -> Self {
        Self::default()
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
    #[serde(skip_serializing, default)]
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

/// Approved portfolio photo base. Only Pedro-approved photos may appear here.
const META_IMAGE_BASE: &str = "https://tenorio.fot.br/assets/img/portfolio";

/// Portfolio bonus photos granted with image-use authorization, per package.
const PORTFOLIO_BONUS_PHOTOS: i32 = 10;
/// Additional person price in cents, granting 5 extra treated photos.
const ADDITIONAL_PERSON_CENTS: i64 = 5_000;
const ADDITIONAL_PERSON_PHOTOS: i32 = 5;
/// Additional 30 minutes price in cents, granting 5 extra treated photos.
const ADDITIONAL_TIME_CENTS: i64 = 5_000;
const ADDITIONAL_TIME_PHOTOS: i32 = 5;

struct MetaPackageSpec {
    people: i32,
    duration: &'static str,
    /// Approved descriptive paragraphs between the header line and the value block.
    body: &'static str,
    primary_image: &'static str,
    additional_images: &'static [&'static str],
}

/// Fixed, tested map of Pedro-approved photos and package facts by item_id.
/// Approved set only: a01, a03, a05, a06, a07, a08, a09, a10, a11, a12.
fn meta_package_spec(item_id: &str) -> Option<MetaPackageSpec> {
    match item_id {
        ITEM_ESSENCIAL => Some(MetaPackageSpec {
            people: 1,
            duration: "1 hora",
            body: "Um ensaio tranquilo e sem pressa para você ter fotos bonitas e com a sua cara, mesmo que não tenha costume de posar. Durante a sessão, eu conduzo a luz, a postura e as expressões de um jeito simples e respeitoso.\n\nO tratamento cuida da luz, das cores reais e de um aspecto natural de pele. Você recebe as fotos em alta resolução, em formato digital, prontas para baixar e compartilhar.",
            primary_image: "a01.webp",
            additional_images: &["a03.webp", "a09.webp"],
        }),
        ITEM_COMPLETO => Some(MetaPackageSpec {
            people: 1,
            duration: "1 hora e meia",
            body: "Indicado para quem quer mais respiro durante o ensaio, testar poses e ângulos diferentes e sair com uma seleção mais variada. Você não precisa saber posar: eu vou orientando a luz e os movimentos ao longo de toda a sessão.\n\nO tratamento cuida da luz, das cores reais e da textura natural da sua pele. Você recebe todas as fotos em alta resolução, em entrega digital.",
            primary_image: "a07.webp",
            additional_images: &["a10.webp", "a05.webp"],
        }),
        ITEM_PREMIUM => Some(MetaPackageSpec {
            people: 2,
            duration: "2 horas",
            body: "Feito para duplas, formaturas, pequenas equipes ou para quem quer um ensaio completo sem olhar o relógio. A condução é tranquila do início ao fim, respeitando o jeito e o tempo de cada pessoa.\n\nO tratamento cuida da luz, das cores reais e da pele natural, sem artificialidade. A entrega é digital, em alta resolução, pronta para guardar e usar como quiser.",
            primary_image: "a11.webp",
            additional_images: &["a12.webp", "a06.webp", "a08.webp"],
        }),
        _ => None,
    }
}

fn meta_package_description(
    pkg: &PublicPackageItem,
    spec: &MetaPackageSpec,
    extra_photo_price_cents: i64,
) -> String {
    let people_label = if spec.people == 1 {
        "pessoa"
    } else {
        "pessoas"
    };
    format!(
        "{duration} · {people} {people_label} · {treated} fotos tratadas\n\n{body}\n\nValor: {pix} no Pix ou {card} no cartão.\nBônus de portfólio: com autorização de uso das fotos no meu portfólio, você ganha {bonus} fotos a mais (total de {total} fotos tratadas).\n\nAdicionais opcionais:\n- Foto extra tratada: {extra} cada\n- Pessoa a mais: {person_price} (ganha {person_photos} fotos)\n- 30 minutos a mais: {time_price} (ganha {time_photos} fotos)",
        duration = spec.duration,
        people = spec.people,
        treated = pkg.treated_photos,
        body = spec.body,
        pix = format_cents_brl_ptbr(pkg.pix_price_cents),
        card = format_cents_brl_ptbr(pkg.card_price_cents),
        bonus = PORTFOLIO_BONUS_PHOTOS,
        total = pkg.treated_photos + PORTFOLIO_BONUS_PHOTOS,
        extra = format_cents_brl_ptbr(extra_photo_price_cents),
        person_price = format_cents_brl_ptbr(ADDITIONAL_PERSON_CENTS),
        person_photos = ADDITIONAL_PERSON_PHOTOS,
        time_price = format_cents_brl_ptbr(ADDITIONAL_TIME_CENTS),
        time_photos = ADDITIONAL_TIME_PHOTOS,
    )
}

/// Renders the Meta catalog CSV with only the 3 packages.
///
/// The extra photo stays in catalog data and in the public JSON; in this
/// feed it appears only inside each package description, priced from
/// `catalog.extra_photo`, never as its own row.
pub fn render_meta_catalog_csv(catalog: &PublicCatalogResponse) -> String {
    let mut out = String::from(
        "id,title,description,availability,condition,price,link,image_link,additional_image_link,brand\n",
    );
    let base_link = format!("{}/#pacotes", catalog.site.trim_end_matches('/'));

    for pkg in &catalog.packages {
        let Some(spec) = meta_package_spec(&pkg.item_id) else {
            continue;
        };
        let title = format!("Pacote {}", pkg.name);
        let description = meta_package_description(pkg, &spec, catalog.extra_photo.price_cents);
        let price = format_cents_meta_brl(pkg.pix_price_cents);
        let image_link = format!("{META_IMAGE_BASE}/{}", spec.primary_image);
        let additional_image_link = spec
            .additional_images
            .iter()
            .map(|name| format!("{META_IMAGE_BASE}/{name}"))
            .collect::<Vec<_>>()
            .join(",");
        let row = [
            pkg.item_id.as_str(),
            title.as_str(),
            description.as_str(),
            "in stock",
            "new",
            price.as_str(),
            base_link.as_str(),
            image_link.as_str(),
            additional_image_link.as_str(),
            catalog.brand.as_str(),
        ];
        append_csv_row(&mut out, &row);
    }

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
