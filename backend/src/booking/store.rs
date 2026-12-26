/*
[PT-BR]: Contrato de armazenamento BookingStore, validação compartilhada e implementação em memória do módulo de reservas do Mistse.
[EN-GB]: BookingStore storage trait, shared validation helpers, and in-memory adapter for the Mistse booking module.
[AI-CTX]:
@llm-context: Booking storage abstraction at backend/src/booking/store.rs.
@llm-invariant: Keeps InMemoryBookingStore and PgBookingStore semantically identical; enforces start < end, overlap rejection, and adjacent end==start acceptance.
@llm-workflow: Supports resources, weekday availability windows, conflict-checked reservations, cancellation, and day/period/resource listing.
*/

use std::collections::HashMap;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Datelike, Duration, NaiveTime, Utc};
use tokio::sync::RwLock;
use uuid::Uuid;

use crate::booking::models::{
    AvailabilityWindow, BookableResource, CreateAvailabilityWindowRequest,
    CreateReservationRequest, CreateResourceRequest, ListReservationsQuery, Reservation,
    ReservationStatus,
};
use crate::error::ApiError;

#[async_trait]
pub trait BookingStore: Send + Sync {
    async fn create_resource(
        &self,
        req: CreateResourceRequest,
    ) -> Result<BookableResource, ApiError>;
    async fn list_resources(&self) -> Result<Vec<BookableResource>, ApiError>;
    async fn get_resource(&self, resource_id: Uuid) -> Result<Option<BookableResource>, ApiError>;

    async fn add_availability_window(
        &self,
        resource_id: Uuid,
        req: CreateAvailabilityWindowRequest,
    ) -> Result<AvailabilityWindow, ApiError>;
    async fn list_availability_windows(
        &self,
        resource_id: Uuid,
    ) -> Result<Vec<AvailabilityWindow>, ApiError>;

    async fn create_reservation(
        &self,
        req: CreateReservationRequest,
    ) -> Result<Reservation, ApiError>;
    async fn get_reservation(&self, reservation_id: Uuid) -> Result<Option<Reservation>, ApiError>;
    async fn cancel_reservation(&self, reservation_id: Uuid) -> Result<Reservation, ApiError>;
    async fn list_reservations(
        &self,
        query: ListReservationsQuery,
    ) -> Result<Vec<Reservation>, ApiError>;
}

pub const MAX_RESOURCE_NAME_LEN: usize = 120;
pub const MAX_RESOURCE_DESCRIPTION_LEN: usize = 500;
pub const MAX_RESOURCE_CAPACITY: i32 = 10_000;
pub const MAX_HOLDER_ID_LEN: usize = 120;
pub const MAX_RESERVATION_TITLE_LEN: usize = 160;
pub const MAX_RESERVATION_NOTES_LEN: usize = 1_000;

fn contains_control_chars(value: &str) -> bool {
    value.chars().any(char::is_control)
}

pub fn contains_possible_pii(text: &str) -> bool {
    if text.contains('@') {
        return true;
    }
    let mut span_digits: usize = 0;
    for ch in text.chars() {
        if ch.is_ascii_digit() {
            span_digits += 1;
            if span_digits >= 11 {
                return true;
            }
        } else if !matches!(ch, '.' | '-' | '/' | '(' | ')' | '+') {
            span_digits = 0;
        }
    }
    false
}

pub fn normalize_non_empty(value: &str, field: &str) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return Err(ApiError::BadRequest(format!("{field} must not be empty")));
    }
    if contains_control_chars(trimmed) {
        return Err(ApiError::BadRequest(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn normalize_non_empty_bounded(
    value: &str,
    field: &str,
    max_chars: usize,
) -> Result<String, ApiError> {
    let trimmed = normalize_non_empty(value, field)?;
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    Ok(trimmed)
}

pub fn normalize_optional_bounded(
    value: Option<&str>,
    field: &str,
    max_chars: usize,
) -> Result<String, ApiError> {
    let trimmed = value.unwrap_or_default().trim();
    if trimmed.chars().count() > max_chars {
        return Err(ApiError::BadRequest(format!(
            "{field} must be at most {max_chars} characters"
        )));
    }
    if contains_control_chars(trimmed) {
        return Err(ApiError::BadRequest(format!(
            "{field} must not contain control characters"
        )));
    }
    Ok(trimmed.to_string())
}

pub fn validate_resource_inputs(
    req: &CreateResourceRequest,
) -> Result<(String, String, i32), ApiError> {
    let name = normalize_non_empty_bounded(&req.name, "resource name", MAX_RESOURCE_NAME_LEN)?;
    let description = normalize_optional_bounded(
        req.description.as_deref(),
        "resource description",
        MAX_RESOURCE_DESCRIPTION_LEN,
    )?;
    if contains_possible_pii(&name) || contains_possible_pii(&description) {
        return Err(ApiError::BadRequest(
            "resource metadata must use synthetic or operational labels without e-mail or document numbers"
                .to_string(),
        ));
    }
    let capacity = validate_capacity(req.capacity)?;
    Ok((name, description, capacity))
}

pub fn validate_reservation_inputs(
    req: &CreateReservationRequest,
) -> Result<(String, String, String), ApiError> {
    let holder_id = normalize_non_empty_bounded(&req.holder_id, "holder_id", MAX_HOLDER_ID_LEN)?;
    let title =
        normalize_non_empty_bounded(&req.title, "reservation title", MAX_RESERVATION_TITLE_LEN)?;
    let notes = normalize_optional_bounded(
        req.notes.as_deref(),
        "reservation notes",
        MAX_RESERVATION_NOTES_LEN,
    )?;
    if contains_possible_pii(&holder_id)
        || contains_possible_pii(&title)
        || contains_possible_pii(&notes)
    {
        return Err(ApiError::BadRequest(
            "reservation fields must use synthetic identifiers without e-mail or document numbers"
                .to_string(),
        ));
    }
    validate_reservation_range(req.start_at, req.end_at)?;
    Ok((holder_id, title, notes))
}

pub fn validate_capacity(capacity: Option<i32>) -> Result<i32, ApiError> {
    let value = capacity.unwrap_or(1);
    if !(1..=MAX_RESOURCE_CAPACITY).contains(&value) {
        return Err(ApiError::BadRequest(format!(
            "resource capacity must be between 1 and {MAX_RESOURCE_CAPACITY}"
        )));
    }
    Ok(value)
}

pub fn validate_availability_window(
    weekday: u8,
    start_time: NaiveTime,
    end_time: NaiveTime,
) -> Result<(), ApiError> {
    if !(1..=7).contains(&weekday) {
        return Err(ApiError::BadRequest(
            "weekday must be between 1 (Monday) and 7 (Sunday)".to_string(),
        ));
    }
    if start_time >= end_time {
        return Err(ApiError::BadRequest(
            "availability window start_time must be before end_time".to_string(),
        ));
    }
    Ok(())
}

pub fn validate_reservation_range(
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    if start_at >= end_at {
        return Err(ApiError::BadRequest(
            "reservation start_at must be before end_at".to_string(),
        ));
    }
    Ok(())
}

/// Returns true when two half-open intervals `[a_start, a_end)` and `[b_start, b_end)` overlap.
/// Adjacent intervals where `a_end == b_start` or `b_end == a_start` do NOT overlap.
pub fn slots_overlap(
    a_start: DateTime<Utc>,
    a_end: DateTime<Utc>,
    b_start: DateTime<Utc>,
    b_end: DateTime<Utc>,
) -> bool {
    a_start < b_end && a_end > b_start
}

pub fn check_within_availability_windows(
    windows: &[AvailabilityWindow],
    start_at: DateTime<Utc>,
    end_at: DateTime<Utc>,
) -> Result<(), ApiError> {
    if windows.is_empty() {
        return Ok(());
    }
    if start_at.date_naive() != end_at.date_naive() {
        return Err(ApiError::BadRequest(
            "reservation must start and end on the same UTC date to match availability windows"
                .to_string(),
        ));
    }
    let weekday = start_at.weekday().number_from_monday() as u8;
    let start_time = start_at.time();
    let end_time = end_at.time();
    let covered = windows
        .iter()
        .any(|w| w.weekday == weekday && w.start_time <= start_time && end_time <= w.end_time);
    if !covered {
        return Err(ApiError::BadRequest(format!(
            "requested slot {start_time}-{end_time} (weekday {weekday}) is outside configured availability windows"
        )));
    }
    Ok(())
}

pub type ResolvedListWindow = (Option<DateTime<Utc>>, Option<DateTime<Utc>>, bool);

pub fn resolve_list_window(query: &ListReservationsQuery) -> Result<ResolvedListWindow, ApiError> {
    if query.date.is_some() && (query.from.is_some() || query.to.is_some()) {
        return Err(ApiError::BadRequest(
            "provide either 'date' or 'from'/'to' query parameters, not both".to_string(),
        ));
    }
    let (from, to) = if let Some(date) = query.date {
        let start = date
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| ApiError::BadRequest("invalid date".to_string()))?
            .and_utc();
        let next_day = date
            .checked_add_signed(Duration::days(1))
            .ok_or_else(|| ApiError::BadRequest("date out of range".to_string()))?;
        let end = next_day
            .and_hms_opt(0, 0, 0)
            .ok_or_else(|| ApiError::BadRequest("invalid date".to_string()))?
            .and_utc();
        (Some(start), Some(end))
    } else {
        if let (Some(f), Some(t)) = (query.from, query.to) {
            if f >= t {
                return Err(ApiError::BadRequest(
                    "query parameter 'from' must be before 'to'".to_string(),
                ));
            }
        }
        (query.from, query.to)
    };
    let include_cancelled = query.include_cancelled.unwrap_or(false);
    Ok((from, to, include_cancelled))
}

#[derive(Default)]
struct MemoryState {
    resources: HashMap<Uuid, BookableResource>,
    windows: HashMap<Uuid, AvailabilityWindow>,
    reservations: HashMap<Uuid, Reservation>,
}

#[derive(Clone, Default)]
pub struct InMemoryBookingStore {
    inner: Arc<RwLock<MemoryState>>,
}

impl InMemoryBookingStore {
    pub fn new() -> Self {
        Self::default()
    }
}

#[async_trait]
impl BookingStore for InMemoryBookingStore {
    async fn create_resource(
        &self,
        req: CreateResourceRequest,
    ) -> Result<BookableResource, ApiError> {
        let (name, description, capacity) = validate_resource_inputs(&req)?;
        let now = Utc::now();
        let resource = BookableResource {
            resource_id: Uuid::new_v4(),
            name,
            resource_kind: req.resource_kind,
            description,
            capacity,
            active: true,
            created_at: now,
            updated_at: now,
        };
        self.inner
            .write()
            .await
            .resources
            .insert(resource.resource_id, resource.clone());
        Ok(resource)
    }

    async fn list_resources(&self) -> Result<Vec<BookableResource>, ApiError> {
        let state = self.inner.read().await;
        let mut resources: Vec<BookableResource> = state.resources.values().cloned().collect();
        resources.sort_by(|a, b| {
            b.created_at
                .cmp(&a.created_at)
                .then_with(|| a.resource_id.cmp(&b.resource_id))
        });
        Ok(resources)
    }

    async fn get_resource(&self, resource_id: Uuid) -> Result<Option<BookableResource>, ApiError> {
        Ok(self.inner.read().await.resources.get(&resource_id).cloned())
    }

    async fn add_availability_window(
        &self,
        resource_id: Uuid,
        req: CreateAvailabilityWindowRequest,
    ) -> Result<AvailabilityWindow, ApiError> {
        validate_availability_window(req.weekday, req.start_time, req.end_time)?;
        let mut state = self.inner.write().await;
        if !state.resources.contains_key(&resource_id) {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }
        let duplicate = state.windows.values().any(|w| {
            w.resource_id == resource_id
                && w.weekday == req.weekday
                && w.start_time == req.start_time
                && w.end_time == req.end_time
        });
        if duplicate {
            return Err(ApiError::Conflict(
                "duplicate availability window for resource and weekday".to_string(),
            ));
        }
        let window = AvailabilityWindow {
            window_id: Uuid::new_v4(),
            resource_id,
            weekday: req.weekday,
            start_time: req.start_time,
            end_time: req.end_time,
            created_at: Utc::now(),
        };
        state.windows.insert(window.window_id, window.clone());
        Ok(window)
    }

    async fn list_availability_windows(
        &self,
        resource_id: Uuid,
    ) -> Result<Vec<AvailabilityWindow>, ApiError> {
        let state = self.inner.read().await;
        if !state.resources.contains_key(&resource_id) {
            return Err(ApiError::NotFound(format!(
                "booking resource '{resource_id}' not found"
            )));
        }
        let mut windows: Vec<AvailabilityWindow> = state
            .windows
            .values()
            .filter(|w| w.resource_id == resource_id)
            .cloned()
            .collect();
        windows.sort_by(|a, b| {
            a.weekday
                .cmp(&b.weekday)
                .then_with(|| a.start_time.cmp(&b.start_time))
                .then_with(|| a.window_id.cmp(&b.window_id))
        });
        Ok(windows)
    }

    async fn create_reservation(
        &self,
        req: CreateReservationRequest,
    ) -> Result<Reservation, ApiError> {
        let (holder_id, title, notes) = validate_reservation_inputs(&req)?;

        let mut state = self.inner.write().await;
        let resource = state.resources.get(&req.resource_id).ok_or_else(|| {
            ApiError::NotFound(format!("booking resource '{}' not found", req.resource_id))
        })?;
        if !resource.active {
            return Err(ApiError::Conflict(format!(
                "booking resource '{}' is inactive",
                req.resource_id
            )));
        }

        let windows: Vec<AvailabilityWindow> = state
            .windows
            .values()
            .filter(|w| w.resource_id == req.resource_id)
            .cloned()
            .collect();
        check_within_availability_windows(&windows, req.start_at, req.end_at)?;

        let has_conflict = state.reservations.values().any(|existing| {
            existing.resource_id == req.resource_id
                && existing.status == ReservationStatus::Active
                && slots_overlap(req.start_at, req.end_at, existing.start_at, existing.end_at)
        });
        if has_conflict {
            return Err(ApiError::Conflict(format!(
                "time slot {start} to {end} conflicts with an active reservation on resource '{resource_id}'",
                start = req.start_at.to_rfc3339(),
                end = req.end_at.to_rfc3339(),
                resource_id = req.resource_id,
            )));
        }

        let now = Utc::now();
        let reservation = Reservation {
            reservation_id: Uuid::new_v4(),
            resource_id: req.resource_id,
            holder_id,
            title,
            notes,
            start_at: req.start_at,
            end_at: req.end_at,
            status: ReservationStatus::Active,
            cancelled_at: None,
            created_at: now,
            updated_at: now,
        };
        state
            .reservations
            .insert(reservation.reservation_id, reservation.clone());
        Ok(reservation)
    }

    async fn get_reservation(&self, reservation_id: Uuid) -> Result<Option<Reservation>, ApiError> {
        Ok(self
            .inner
            .read()
            .await
            .reservations
            .get(&reservation_id)
            .cloned())
    }

    async fn cancel_reservation(&self, reservation_id: Uuid) -> Result<Reservation, ApiError> {
        let mut state = self.inner.write().await;
        let reservation = state.reservations.get_mut(&reservation_id).ok_or_else(|| {
            ApiError::NotFound(format!("reservation '{reservation_id}' not found"))
        })?;
        if reservation.status == ReservationStatus::Cancelled {
            return Err(ApiError::Conflict(format!(
                "reservation '{reservation_id}' is already cancelled"
            )));
        }
        let now = Utc::now();
        reservation.status = ReservationStatus::Cancelled;
        reservation.cancelled_at = Some(now);
        reservation.updated_at = now;
        Ok(reservation.clone())
    }

    async fn list_reservations(
        &self,
        query: ListReservationsQuery,
    ) -> Result<Vec<Reservation>, ApiError> {
        let (from, to, include_cancelled) = resolve_list_window(&query)?;
        let state = self.inner.read().await;
        let mut reservations: Vec<Reservation> = state
            .reservations
            .values()
            .filter(|r| {
                if let Some(resource_id) = query.resource_id {
                    if r.resource_id != resource_id {
                        return false;
                    }
                }
                if !include_cancelled && r.status != ReservationStatus::Active {
                    return false;
                }
                if let Some(f) = from {
                    if r.end_at <= f {
                        return false;
                    }
                }
                if let Some(t) = to {
                    if r.start_at >= t {
                        return false;
                    }
                }
                true
            })
            .cloned()
            .collect();
        reservations.sort_by(|a, b| {
            a.start_at
                .cmp(&b.start_at)
                .then_with(|| a.end_at.cmp(&b.end_at))
                .then_with(|| a.reservation_id.cmp(&b.reservation_id))
        });
        Ok(reservations)
    }
}
