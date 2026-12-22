/*
[PT-BR]: Pedidos públicos de reserva com contrato Autentique e sinal InfinitePay de 50 por cento, todos atrás de gates desligados.
[EN-GB]: Public booking orders with Autentique contract and 50 percent InfinitePay deposit, all behind disabled gates.
[AI-CTX]:
@llm-context: Orders domain, validation, state machine, provider traits and gated routes at backend/src/orders.rs.
@llm-invariant: Catalog is the only price source; deposit is exactly half; booking confirms only after signature and server-confirmed payment.
@llm-security: No secrets, no CPF in logs or responses, webhook alone never confirms payment, providers fail closed.
*/

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

use axum::body::Bytes;
use axum::extract::{Extension, Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::routing::{get, post};
use axum::{Json, Router};
use chrono::{DateTime, NaiveDate, Utc};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::autentique::{verify_webhook_signature, AutentiqueClient};
use crate::error::ApiError;
use crate::routes::AppState;

#[derive(Debug, Clone, Default)]
pub struct OrdersConfig {
    pub public_enabled: bool,
    pub signature_enabled: bool,
    pub deposit_enabled: bool,
    pub notifications_enabled: bool,
    pub autentique_template_id: Option<String>,
    pub autentique_contract_pdf_path: Option<String>,
    pub autentique_webhook_secret: Option<String>,
    pub infinitepay_handle: Option<String>,
}

fn env_bool(name: &str) -> bool {
    std::env::var(name)
        .map(|v| v.trim().eq_ignore_ascii_case("true"))
        .unwrap_or(false)
}

fn env_nonempty(name: &str) -> Option<String> {
    std::env::var(name)
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty())
}

impl OrdersConfig {
    pub fn from_env() -> Self {
        Self {
            public_enabled: env_bool("ORDERS_PUBLIC_ENABLED"),
            signature_enabled: env_bool("CONTRACT_SIGNATURE_ENABLED"),
            deposit_enabled: env_bool("DEPOSIT_PAYMENT_ENABLED"),
            notifications_enabled: env_bool("ORDER_NOTIFICATIONS_ENABLED"),
            autentique_template_id: env_nonempty("AUTENTIQUE_TEMPLATE_ID"),
            autentique_contract_pdf_path: env_nonempty("AUTENTIQUE_CONTRACT_PDF_PATH"),
            autentique_webhook_secret: env_nonempty("AUTENTIQUE_WEBHOOK_SECRET"),
            infinitepay_handle: env_nonempty("INFINITEPAY_HANDLE"),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OrderStatus {
    AguardandoAssinatura,
    AssinadoAguardandoSinal,
    Confirmado,
    Expirado,
    CanceladoAntesDoSinal,
    PagamentoFalhou,
    AssinaturaExpirada,
}

impl OrderStatus {
    pub fn can_transition_to(self, next: Self) -> bool {
        matches!(
            (self, next),
            (Self::AguardandoAssinatura, Self::AssinadoAguardandoSinal)
                | (Self::AguardandoAssinatura, Self::Expirado)
                | (Self::AguardandoAssinatura, Self::CanceladoAntesDoSinal)
                | (Self::AguardandoAssinatura, Self::AssinaturaExpirada)
                | (Self::AssinadoAguardandoSinal, Self::Confirmado)
                | (Self::AssinadoAguardandoSinal, Self::Expirado)
                | (Self::AssinadoAguardandoSinal, Self::CanceladoAntesDoSinal)
                | (Self::AssinadoAguardandoSinal, Self::PagamentoFalhou)
                | (Self::PagamentoFalhou, Self::AssinadoAguardandoSinal)
        )
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticipantConsent {
    pub full_name: String,
    pub is_adult: bool,
    pub image_authorization: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateOrderRequest {
    pub package_id: String,
    pub payment_method: String,
    pub session_type: String,
    pub city: String,
    pub desired_date: NaiveDate,
    pub desired_time: String,
    pub full_name: String,
    pub cpf: String,
    pub email: String,
    pub phone: String,
    pub is_adult: bool,
    pub image_authorization: Option<bool>,
    #[serde(default)]
    pub participants: Vec<ParticipantConsent>,
    #[serde(default)]
    pub notes: Option<String>,
    pub terms_accepted: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct OrderResponse {
    pub order_id: Uuid,
    pub status: OrderStatus,
    pub package_id: String,
    pub package_name: String,
    pub payment_method: String,
    pub total_cents: i64,
    pub deposit_cents: i64,
    pub remaining_cents: i64,
    pub contract_template_source: &'static str,
    pub next_step: &'static str,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
struct OrderRecord {
    response: OrderResponse,
    status_token_hash: String,
    contract_hash: String,
    signer_name: String,
    signer_email: String,
    autentique_document_id: Option<String>,
    signature_link: Option<String>,
    processed_events: HashSet<String>,
}

#[derive(Debug, Clone, Default)]
pub struct OrdersState {
    pub config: OrdersConfig,
    orders: Arc<RwLock<HashMap<Uuid, OrderRecord>>>,
}

impl OrdersState {
    pub fn from_env() -> Self {
        Self {
            config: OrdersConfig::from_env(),
            orders: Arc::new(RwLock::new(HashMap::new())),
        }
    }
}

pub fn split_deposit(total_cents: i64) -> Result<(i64, i64), ApiError> {
    if total_cents <= 0 {
        return Err(ApiError::BadRequest("total must be positive".into()));
    }
    let deposit = total_cents.div_ceil(2);
    Ok((deposit, total_cents - deposit))
}

fn valid_cpf(raw: &str) -> bool {
    let digits: Vec<u32> = raw.chars().filter_map(|c| c.to_digit(10)).collect();
    if digits.len() != 11 || digits.iter().all(|d| *d == digits[0]) {
        return false;
    }
    for check_len in [9usize, 10usize] {
        let sum: u32 = digits[..check_len]
            .iter()
            .enumerate()
            .map(|(i, d)| d * (check_len + 1 - i) as u32)
            .sum();
        let expected = (sum * 10) % 11 % 10;
        if digits[check_len] != expected {
            return false;
        }
    }
    true
}

fn validate_request(req: &CreateOrderRequest) -> Result<(), ApiError> {
    let bad = |msg: &str| ApiError::BadRequest(msg.to_string());
    if !req.terms_accepted {
        return Err(bad("terms_accepted must be true"));
    }
    if !req.is_adult {
        return Err(bad("minors cannot book alone; contact Pedro"));
    }
    if req.image_authorization.is_none() {
        return Err(bad("image_authorization must be answered SIM or NAO"));
    }
    if req.full_name.trim().split_whitespace().count() < 2 {
        return Err(bad("full_name is required"));
    }
    if !valid_cpf(&req.cpf) {
        return Err(bad("cpf is invalid"));
    }
    let email = req.email.trim();
    if !email.contains('@') || email.starts_with('@') || email.ends_with('@') {
        return Err(bad("email is invalid"));
    }
    let phone_digits = req.phone.chars().filter(|c| c.is_ascii_digit()).count();
    if !(10..=13).contains(&phone_digits) {
        return Err(bad("phone with area code is required"));
    }
    if req.desired_date < Utc::now().date_naive() {
        return Err(bad("desired_date cannot be in the past"));
    }
    if req.city.trim().is_empty() || req.session_type.trim().is_empty() {
        return Err(bad("city and session_type are required"));
    }
    if !matches!(req.payment_method.as_str(), "pix" | "card") {
        return Err(bad("payment_method must be pix or card"));
    }
    for participant in &req.participants {
        if participant.full_name.trim().is_empty() || participant.image_authorization.is_none() {
            return Err(bad(
                "each participant must answer image authorization SIM or NAO",
            ));
        }
        if !participant.is_adult {
            return Err(bad(
                "minors in a group need a responsible adult handled by Pedro",
            ));
        }
    }
    Ok(())
}

fn sha256_hex(value: &str) -> String {
    hex::encode(Sha256::digest(value.as_bytes()))
}

fn contract_canonical_hash(req: &CreateOrderRequest, total: i64, deposit: i64) -> String {
    // No new legal clause is invented here. The binding text is the existing
    // Autentique model configured by AUTENTIQUE_TEMPLATE_ID; this hash binds
    // the order variables that will be sent to that model.
    sha256_hex(&format!(
        "autentique-existing-model|{}|{}|{}|{}|{}|{}|{}",
        req.package_id,
        req.desired_date,
        req.city.trim(),
        req.payment_method,
        total,
        deposit,
        req.image_authorization.unwrap_or(false)
    ))
}

pub trait SignatureProvider: Send + Sync {
    fn create_from_existing_template(&self, order_id: Uuid) -> Result<String, ApiError>;
}

pub trait PaymentProvider: Send + Sync {
    fn create_deposit_checkout(
        &self,
        order_id: Uuid,
        deposit_cents: i64,
    ) -> Result<String, ApiError>;
    fn payment_check(&self, external_id: &str) -> Result<PaymentCheck, ApiError>;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaymentCheck {
    pub order_id: Uuid,
    pub amount_cents: i64,
    pub paid: bool,
}

pub struct DisabledProviders;

impl SignatureProvider for DisabledProviders {
    fn create_from_existing_template(&self, _order_id: Uuid) -> Result<String, ApiError> {
        Err(ApiError::ServiceUnavailable(
            "Autentique adapter is disabled until Pedro connects the existing template".into(),
        ))
    }
}

impl PaymentProvider for DisabledProviders {
    fn create_deposit_checkout(
        &self,
        _order_id: Uuid,
        _deposit_cents: i64,
    ) -> Result<String, ApiError> {
        Err(ApiError::ServiceUnavailable(
            "InfinitePay adapter is disabled until Pedro sets the server key".into(),
        ))
    }
    fn payment_check(&self, _external_id: &str) -> Result<PaymentCheck, ApiError> {
        Err(ApiError::ServiceUnavailable(
            "InfinitePay payment_check is disabled".into(),
        ))
    }
}

pub fn confirm_payment(
    status: OrderStatus,
    expected_order: Uuid,
    expected_deposit: i64,
    check: &PaymentCheck,
) -> Result<OrderStatus, ApiError> {
    if status != OrderStatus::AssinadoAguardandoSinal {
        return Err(ApiError::Conflict(
            "booking confirms only after contract signature".into(),
        ));
    }
    if !check.paid || check.order_id != expected_order || check.amount_cents != expected_deposit {
        return Err(ApiError::Conflict(
            "payment_check does not match order and 50 percent deposit".into(),
        ));
    }
    Ok(OrderStatus::Confirmado)
}

async fn create_order(
    State(app): State<AppState>,
    Extension(orders): Extension<OrdersState>,
    Json(req): Json<CreateOrderRequest>,
) -> Result<(StatusCode, Json<OrderResponse>), ApiError> {
    if !orders.config.public_enabled {
        return Err(ApiError::ServiceUnavailable(
            "public booking is disabled by ORDERS_PUBLIC_ENABLED=false".into(),
        ));
    }
    validate_request(&req)?;
    let catalog = app.catalog.get_public_catalog().await?;
    let package = catalog
        .packages
        .iter()
        .find(|p| p.item_id == req.package_id)
        .ok_or_else(|| ApiError::BadRequest("package_id is not in the catalog".into()))?;
    let total = if req.payment_method == "pix" {
        package.pix_price_cents
    } else {
        package.card_price_cents
    };
    let (deposit, remaining) = split_deposit(total)?;
    let order_id = Uuid::new_v4();
    let response = OrderResponse {
        order_id,
        status: OrderStatus::AguardandoAssinatura,
        package_id: package.item_id.clone(),
        package_name: package.name.clone(),
        payment_method: req.payment_method.clone(),
        total_cents: total,
        deposit_cents: deposit,
        remaining_cents: remaining,
        contract_template_source: "autentique_existing_model",
        next_step: "assinatura_do_contrato",
        created_at: Utc::now(),
    };
    let record = OrderRecord {
        response: response.clone(),
        status_token_hash: sha256_hex(&order_id.to_string()),
        contract_hash: contract_canonical_hash(&req, total, deposit),
        signer_name: req.full_name.trim().to_string(),
        signer_email: req.email.trim().to_string(),
        autentique_document_id: None,
        signature_link: None,
        processed_events: HashSet::new(),
    };
    orders
        .orders
        .write()
        .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?
        .insert(order_id, record);
    Ok((StatusCode::CREATED, Json(response)))
}

async fn get_order(
    Extension(orders): Extension<OrdersState>,
    Path(order_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<OrderResponse>, ApiError> {
    let token = headers
        .get("x-order-token")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    let guard = orders
        .orders
        .read()
        .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
    let record = guard
        .get(&order_id)
        .ok_or_else(|| ApiError::NotFound("order not found".into()))?;
    if sha256_hex(token) != record.status_token_hash {
        return Err(ApiError::Forbidden("invalid order token".into()));
    }
    Ok(Json(record.response.clone()))
}

async fn start_signature(
    Extension(orders): Extension<OrdersState>,
    Path(order_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !orders.config.signature_enabled {
        return Err(ApiError::ServiceUnavailable(
            "contract signature is disabled by CONTRACT_SIGNATURE_ENABLED=false".into(),
        ));
    }
    let (signer_name, signer_email, existing_id, existing_link) = {
        let guard = orders
            .orders
            .read()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        let record = guard
            .get(&order_id)
            .ok_or_else(|| ApiError::NotFound("order not found".into()))?;
        (
            record.signer_name.clone(),
            record.signer_email.clone(),
            record.autentique_document_id.clone(),
            record.signature_link.clone(),
        )
    };
    if let Some(document_id) = existing_id {
        return Ok(Json(serde_json::json!({
            "autentique_document_id": document_id,
            "signature_url": existing_link,
            "idempotent": true
        })));
    }
    let pdf_path = orders
        .config
        .autentique_contract_pdf_path
        .clone()
        .ok_or_else(|| {
            ApiError::ServiceUnavailable(
                "AUTENTIQUE_CONTRACT_PDF_PATH must point to Pedro existing contract model PDF on the server".into(),
            )
        })?;
    let pdf_bytes = tokio::fs::read(&pdf_path).await.map_err(|_| {
        ApiError::ServiceUnavailable("existing Autentique contract PDF could not be read".into())
    })?;
    let client = AutentiqueClient::from_env()?;
    let created = client
        .create_document(
            &format!("Contrato Tenorio Fotografias {order_id}"),
            &signer_name,
            &signer_email,
            pdf_bytes,
        )
        .await?;
    {
        let mut guard = orders
            .orders
            .write()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        if let Some(record) = guard.get_mut(&order_id) {
            record.autentique_document_id = Some(created.id.clone());
            record.signature_link = created.signature_link.clone();
        }
    }
    Ok(Json(serde_json::json!({
        "autentique_document_id": created.id,
        "signature_url": created.signature_link,
        "idempotent": false
    })))
}

async fn autentique_webhook(
    Extension(orders): Extension<OrdersState>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<StatusCode, ApiError> {
    if !orders.config.signature_enabled {
        return Err(ApiError::ServiceUnavailable(
            "contract signature is disabled".into(),
        ));
    }
    let secret = orders
        .config
        .autentique_webhook_secret
        .clone()
        .ok_or_else(|| {
            ApiError::ServiceUnavailable("AUTENTIQUE_WEBHOOK_SECRET is not configured".into())
        })?;
    let signature = headers
        .get("x-autentique-signature")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if !verify_webhook_signature(&secret, &body, signature) {
        return Err(ApiError::Forbidden("invalid Autentique webhook signature".into()));
    }
    let event: serde_json::Value = serde_json::from_slice(&body)
        .map_err(|_| ApiError::BadRequest("invalid Autentique webhook JSON".into()))?;
    let event_id = event
        .get("id")
        .or_else(|| event.get("event_id"))
        .and_then(|v| v.as_str())
        .unwrap_or("autentique-event-without-id")
        .to_string();
    let document_id = event
        .pointer("/data/document/id")
        .or_else(|| event.pointer("/document/id"))
        .or_else(|| event.get("document_id"))
        .and_then(|v| v.as_str())
        .ok_or_else(|| ApiError::BadRequest("Autentique document id missing".into()))?
        .to_string();
    let order_id = {
        let mut guard = orders
            .orders
            .write()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        let found = guard
            .iter_mut()
            .find(|(_, record)| record.autentique_document_id.as_deref() == Some(&document_id));
        let Some((order_id, record)) = found else {
            return Ok(StatusCode::OK);
        };
        if !record.processed_events.insert(event_id) {
            return Ok(StatusCode::OK);
        }
        *order_id
    };
    let client = AutentiqueClient::from_env()?;
    if client.document_is_fully_signed(&document_id).await? {
        let mut guard = orders
            .orders
            .write()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        if let Some(record) = guard.get_mut(&order_id) {
            if record.response.status == OrderStatus::AguardandoAssinatura {
                record.response.status = OrderStatus::AssinadoAguardandoSinal;
                record.response.next_step = "pagamento_do_sinal_50_por_cento";
            }
        }
    }
    Ok(StatusCode::OK)
}

async fn start_deposit(
    Extension(orders): Extension<OrdersState>,
    Path(order_id): Path<Uuid>,
) -> Result<Json<serde_json::Value>, ApiError> {
    if !orders.config.deposit_enabled || orders.config.infinitepay_handle.is_none() {
        return Err(ApiError::ServiceUnavailable(
            "deposit payment is disabled until InfinitePay is connected on the server".into(),
        ));
    }
    let deposit = {
        let guard = orders
            .orders
            .read()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        let record = guard
            .get(&order_id)
            .ok_or_else(|| ApiError::NotFound("order not found".into()))?;
        if record.response.status != OrderStatus::AssinadoAguardandoSinal {
            return Err(ApiError::Conflict(
                "deposit starts only after contract signature".into(),
            ));
        }
        record.response.deposit_cents
    };
    let url = DisabledProviders.create_deposit_checkout(order_id, deposit)?;
    Ok(Json(serde_json::json!({"checkout_url": url})))
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct InfinitePayWebhook {
    event_id: String,
    order_id: Uuid,
    external_id: String,
}

async fn infinitepay_webhook(
    Extension(orders): Extension<OrdersState>,
    Json(event): Json<InfinitePayWebhook>,
) -> Result<StatusCode, ApiError> {
    if !orders.config.deposit_enabled {
        return Err(ApiError::ServiceUnavailable(
            "deposit payment is disabled".into(),
        ));
    }
    {
        let mut guard = orders
            .orders
            .write()
            .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
        let record = guard
            .get_mut(&event.order_id)
            .ok_or_else(|| ApiError::NotFound("order not found".into()))?;
        if !record.processed_events.insert(event.event_id.clone()) {
            return Ok(StatusCode::OK);
        }
    }
    // InfinitePay webhook has no signature in the researched flow, so it is
    // only a hint. Confirmation requires payment_check on the server.
    let check = DisabledProviders.payment_check(&event.external_id)?;
    let mut guard = orders
        .orders
        .write()
        .map_err(|_| ApiError::Internal("orders lock poisoned".into()))?;
    let record = guard
        .get_mut(&event.order_id)
        .ok_or_else(|| ApiError::NotFound("order not found".into()))?;
    record.response.status = confirm_payment(
        record.response.status,
        event.order_id,
        record.response.deposit_cents,
        &check,
    )?;
    record.response.next_step = "reserva_confirmada";
    Ok(StatusCode::OK)
}

pub fn orders_routes() -> Router<AppState> {
    Router::new()
        .route("/api/publico/reservas", post(create_order))
        .route("/api/publico/reservas/{order_id}", get(get_order))
        .route(
            "/api/publico/reservas/{order_id}/assinatura",
            post(start_signature),
        )
        .route(
            "/api/publico/reservas/{order_id}/sinal",
            post(start_deposit),
        )
        .route("/api/webhooks/infinitepay", post(infinitepay_webhook))
        .route("/api/webhooks/autentique", post(autentique_webhook))
        .layer(Extension(OrdersState::from_env()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn synthetic_request() -> CreateOrderRequest {
        CreateOrderRequest {
            package_id: "pacote-essencial".into(),
            payment_method: "pix".into(),
            session_type: "retrato".into(),
            city: "Juazeiro do Norte".into(),
            desired_date: Utc::now().date_naive() + chrono::Duration::days(7),
            desired_time: "16:00".into(),
            full_name: "Pessoa Sintetica".into(),
            cpf: "529.982.247-25".into(),
            email: "sintetica@example.invalid".into(),
            phone: "88999999999".into(),
            is_adult: true,
            image_authorization: Some(false),
            participants: vec![],
            notes: None,
            terms_accepted: true,
        }
    }

    #[test]
    fn deposit_is_exactly_half() {
        assert_eq!(split_deposit(29_990).unwrap(), (14_995, 14_995));
        assert_eq!(split_deposit(32_990).unwrap(), (16_495, 16_495));
        assert_eq!(split_deposit(101).unwrap(), (51, 50));
    }

    #[test]
    fn consent_and_adult_are_required() {
        let mut req = synthetic_request();
        req.image_authorization = None;
        assert!(validate_request(&req).is_err());
        req.image_authorization = Some(true);
        req.is_adult = false;
        assert!(validate_request(&req).is_err());
    }

    #[test]
    fn payment_never_confirms_before_signature_or_with_wrong_amount() {
        let order_id = Uuid::new_v4();
        let check = PaymentCheck {
            order_id,
            amount_cents: 14_995,
            paid: true,
        };
        assert!(confirm_payment(
            OrderStatus::AguardandoAssinatura,
            order_id,
            14_995,
            &check
        )
        .is_err());
        let wrong = PaymentCheck {
            amount_cents: 1,
            ..check.clone()
        };
        assert!(confirm_payment(
            OrderStatus::AssinadoAguardandoSinal,
            order_id,
            14_995,
            &wrong
        )
        .is_err());
        assert_eq!(
            confirm_payment(
                OrderStatus::AssinadoAguardandoSinal,
                order_id,
                14_995,
                &check
            )
            .unwrap(),
            OrderStatus::Confirmado
        );
    }

    #[test]
    fn gates_default_off() {
        let config = OrdersConfig::default();
        assert!(!config.public_enabled);
        assert!(!config.signature_enabled);
        assert!(!config.deposit_enabled);
        assert!(!config.notifications_enabled);
    }
}
