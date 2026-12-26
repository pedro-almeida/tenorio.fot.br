/*
[PT-BR]: Modelos de dados para recursos reserváveis, janelas de disponibilidade, reservas e sugestões de IA do Mistse.
[EN-GB]: Data models for Mistse bookable resources, availability windows, reservations, and AI suggestions.
[AI-CTX]:
@llm-context: Mistse booking domain models at backend/src/booking/models.rs.
@llm-invariant: Uses explicit typed enums (room/studio/equipment, active/cancelled) and synthetic holder_id values; zero payments or personal/client/work data.
@llm-workflow: Defines request/response JSON contracts for the /api/v1/booking API slice.
*/

use chrono::{DateTime, NaiveDate, NaiveTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ResourceKind {
    Room,
    Studio,
    Equipment,
}

impl ResourceKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            ResourceKind::Room => "room",
            ResourceKind::Studio => "studio",
            ResourceKind::Equipment => "equipment",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "room" => Ok(ResourceKind::Room),
            "studio" => Ok(ResourceKind::Studio),
            "equipment" => Ok(ResourceKind::Equipment),
            other => Err(format!("unsupported resource kind: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReservationStatus {
    Active,
    Cancelled,
}

impl ReservationStatus {
    pub fn as_str(&self) -> &'static str {
        match self {
            ReservationStatus::Active => "active",
            ReservationStatus::Cancelled => "cancelled",
        }
    }

    pub fn from_str_checked(value: &str) -> Result<Self, String> {
        match value {
            "active" => Ok(ReservationStatus::Active),
            "cancelled" => Ok(ReservationStatus::Cancelled),
            other => Err(format!("unsupported reservation status: {other}")),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateResourceRequest {
    pub name: String,
    pub resource_kind: ResourceKind,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub capacity: Option<i32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookableResource {
    pub resource_id: Uuid,
    pub name: String,
    pub resource_kind: ResourceKind,
    pub description: String,
    pub capacity: i32,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateAvailabilityWindowRequest {
    pub weekday: u8,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AvailabilityWindow {
    pub window_id: Uuid,
    pub resource_id: Uuid,
    pub weekday: u8,
    pub start_time: NaiveTime,
    pub end_time: NaiveTime,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct CreateReservationRequest {
    pub resource_id: Uuid,
    pub holder_id: String,
    pub title: String,
    #[serde(default)]
    pub notes: Option<String>,
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reservation {
    pub reservation_id: Uuid,
    pub resource_id: Uuid,
    pub holder_id: String,
    pub title: String,
    pub notes: String,
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
    pub status: ReservationStatus,
    pub cancelled_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ListReservationsQuery {
    #[serde(default)]
    pub resource_id: Option<Uuid>,
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub from: Option<DateTime<Utc>>,
    #[serde(default)]
    pub to: Option<DateTime<Utc>>,
    #[serde(default)]
    pub include_cancelled: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct BookingAiSuggestionRequest {
    #[serde(default)]
    pub resource_id: Option<Uuid>,
    #[serde(default)]
    pub date: Option<NaiveDate>,
    #[serde(default)]
    pub goal: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BookingAiSuggestionResponse {
    pub provider: String,
    pub model: String,
    pub suggestion: String,
}

pub const MISTSE_TEST_HOLD_HOLDER_ID: &str = "mistse-test-hold";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicBookableResource {
    pub resource_id: Uuid,
    pub name: String,
    pub resource_kind: ResourceKind,
    pub description: String,
    pub capacity: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlotAvailabilityStatus {
    Free,
    Occupied,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PublicSlotView {
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
    pub status: SlotAvailabilityStatus,
}

#[derive(Debug, Clone, Deserialize)]
pub struct DaySlotsQuery {
    pub resource_id: Uuid,
    pub date: NaiveDate,
    #[serde(default)]
    pub slot_minutes: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DaySlotsResponse {
    pub resource_id: Uuid,
    pub date: NaiveDate,
    pub slot_minutes: i64,
    pub test_only: bool,
    pub gates_off: bool,
    pub slots: Vec<PublicSlotView>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CreateTestHoldRequest {
    pub resource_id: Uuid,
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TestHoldResponse {
    pub hold_id: Uuid,
    pub resource_id: Uuid,
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
    pub status: ReservationStatus,
    pub test_only: bool,
    pub real_booking_confirmed: bool,
    pub gates_off: bool,
    pub notice_ptbr: &'static str,
}
