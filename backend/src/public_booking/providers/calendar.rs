/*
[PT-BR]: Trait isolada CalendarProvider, adaptador Google Calendar ("Fotografias") desativado por padrão e mock determinístico para testes.
[EN-GB]: Isolated CalendarProvider trait, default-OFF Google Calendar ("Fotografias") adapter, and deterministic mock provider for tests.
[AI-CTX]:
@llm-context: Google Calendar integration boundary at backend/src/public_booking/providers/calendar.rs.
@llm-invariant: Fails closed when GOOGLE_CALENDAR_ENABLED=false or credentials are missing; never logs service-account keys or other event details; event IDs are deterministically derived from booking_id for idempotency.
@llm-security: Isolates unconfirmed Google Calendar v3 wire details behind TODO(verify-doc) markers; exposes only busy time intervals publicly.
*/

use std::collections::{HashMap, HashSet};
use std::fmt;
use std::sync::Mutex;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::public_booking::models::PackageCode;
use crate::public_booking::providers::ProviderError;

pub const DEFAULT_GOOGLE_CALENDAR_API_BASE_URL: &str = "https://www.googleapis.com/calendar/v3";
pub const DEFAULT_GOOGLE_CALENDAR_NAME: &str = "Fotografias";
pub const DEFAULT_GOOGLE_CALENDAR_TIMEZONE: &str = "America/Fortaleza";

/// Least-privilege Google Calendar OAuth 2.0 scope for read-only availability (`freeBusy`).
pub const GOOGLE_CALENDAR_MIN_FREEBUSY_SCOPE: &str =
    "https://www.googleapis.com/auth/calendar.freebusy";
/// Least-privilege Google Calendar OAuth 2.0 scope for creating confirmed events on `"Fotografias"`.
pub const GOOGLE_CALENDAR_MIN_EVENTS_SCOPE: &str =
    "https://www.googleapis.com/auth/calendar.events";
/// Existing owner-only AEAD vault field names for `google_calendar` (see ADR 0003).
pub const GOOGLE_CALENDAR_VAULT_OAUTH_FIELDS: &[&str] =
    &["client_id", "client_secret", "refresh_token"];

/// Authentication strategy for Google Calendar (ADR 0003, issue #177).
/// Vault-stored OAuth 2.0 is the selected default direction; service account is kept
/// solely as a deprecated, non-primary marker for legacy config compatibility.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CalendarAuthMode {
    #[default]
    VaultOAuth2,
    ServiceAccountDeprecated,
}

/// Strictly allows only the minimum required Calendar OAuth 2.0 scopes.
/// Rejects broad `https://www.googleapis.com/auth/calendar` admin/ACL access and unrelated scopes.
pub fn is_allowed_calendar_oauth_scope(scope: &str) -> bool {
    matches!(
        scope.trim(),
        GOOGLE_CALENDAR_MIN_FREEBUSY_SCOPE | GOOGLE_CALENDAR_MIN_EVENTS_SCOPE
    )
}

/// Deterministic Google Calendar event ID derived solely from `booking_id`.
/// Uses lowercase prefix + hex UUID characters (subset of `[a-v0-9]`).
pub fn deterministic_calendar_event_id(booking_id: Uuid) -> String {
    format!("tenoriobooking{}", booking_id.simple())
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BusyWindow {
    pub start_at: DateTime<Utc>,
    pub end_at: DateTime<Utc>,
    /// Internal-only opaque event identifier used solely to exclude a booking's own event on retry.
    /// MUST NEVER be exposed to public clients or written to logs.
    #[serde(skip_serializing)]
    pub internal_event_id: Option<String>,
}

impl BusyWindow {
    pub fn overlaps(&self, slot_start_at: DateTime<Utc>, slot_end_at: DateTime<Utc>) -> bool {
        crate::booking::store::slots_overlap(self.start_at, self.end_at, slot_start_at, slot_end_at)
    }
}

#[derive(Clone, PartialEq, Eq)]
pub struct CreateCalendarEventRequest {
    pub booking_id: Uuid,
    pub deterministic_event_id: String,
    pub package_code: PackageCode,
    pub service_kind: String,
    pub slot_city: String,
    pub slot_start_at: DateTime<Utc>,
    pub slot_end_at: DateTime<Utc>,
    pub timezone: String,
}

impl fmt::Debug for CreateCalendarEventRequest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CreateCalendarEventRequest")
            .field("booking_id", &self.booking_id)
            .field("deterministic_event_id", &self.deterministic_event_id)
            .field("package_code", &self.package_code)
            .field("slot_start_at", &self.slot_start_at)
            .field("slot_end_at", &self.slot_end_at)
            .field("timezone", &self.timezone)
            .finish()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CreateCalendarEventResponse {
    pub event_id: String,
    pub created: bool,
}

#[async_trait]
pub trait CalendarProvider: Send + Sync {
    fn provider_name(&self) -> &'static str;

    fn is_enabled(&self) -> bool;

    async fn query_busy_windows(
        &self,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
    ) -> Result<Vec<BusyWindow>, ProviderError>;

    async fn create_confirmed_event(
        &self,
        req: CreateCalendarEventRequest,
    ) -> Result<CreateCalendarEventResponse, ProviderError>;
}

/// Default-OFF Google Calendar v3 adapter targeting agenda `"Fotografias"`.
#[derive(Clone)]
pub struct GoogleCalendarAdapter {
    pub enabled: bool,
    pub api_base_url: String,
    pub calendar_id: Option<String>,
    pub calendar_name: String,
    pub timezone: String,
    auth_mode: CalendarAuthMode,
    service_account_json: Option<String>,
}

impl fmt::Debug for GoogleCalendarAdapter {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GoogleCalendarAdapter")
            .field("enabled", &self.enabled)
            .field("api_base_url", &self.api_base_url)
            .field("calendar_id_set", &self.calendar_id.is_some())
            .field("calendar_name", &self.calendar_name)
            .field("timezone", &self.timezone)
            .field("auth_mode", &self.auth_mode)
            .field(
                "service_account_json_set",
                &self.service_account_json.is_some(),
            )
            .finish()
    }
}

impl GoogleCalendarAdapter {
    pub fn disabled() -> Self {
        Self {
            enabled: false,
            api_base_url: DEFAULT_GOOGLE_CALENDAR_API_BASE_URL.to_string(),
            calendar_id: None,
            calendar_name: DEFAULT_GOOGLE_CALENDAR_NAME.to_string(),
            timezone: DEFAULT_GOOGLE_CALENDAR_TIMEZONE.to_string(),
            auth_mode: CalendarAuthMode::VaultOAuth2,
            service_account_json: None,
        }
    }

    pub fn new(
        enabled: bool,
        api_base_url: String,
        calendar_id: Option<String>,
        calendar_name: String,
        timezone: String,
        service_account_json: Option<String>,
    ) -> Self {
        Self {
            enabled,
            api_base_url,
            calendar_id: calendar_id.filter(|v| !v.trim().is_empty()),
            calendar_name,
            timezone,
            auth_mode: CalendarAuthMode::VaultOAuth2,
            service_account_json: service_account_json.filter(|v| !v.trim().is_empty()),
        }
    }

    pub fn auth_mode(&self) -> CalendarAuthMode {
        self.auth_mode
    }

    pub fn with_auth_mode(mut self, auth_mode: CalendarAuthMode) -> Self {
        self.auth_mode = auth_mode;
        self
    }

    fn require_ready(&self) -> Result<&str, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled("google_calendar".to_string()));
        }
        let cal_id = self.calendar_id.as_deref().ok_or_else(|| {
            ProviderError::Misconfigured("GOOGLE_CALENDAR_ID is unset".to_string())
        })?;
        match self.auth_mode {
            CalendarAuthMode::VaultOAuth2 => Err(ProviderError::Misconfigured(
                "google_calendar vault OAuth2 transport is not yet activated (ADR 0003)"
                    .to_string(),
            )),
            CalendarAuthMode::ServiceAccountDeprecated => {
                if self.service_account_json.is_none() {
                    return Err(ProviderError::Misconfigured(
                        "GOOGLE_CALENDAR_SERVICE_ACCOUNT_JSON is unset".to_string(),
                    ));
                }
                Ok(cal_id)
            }
        }
    }
}

#[async_trait]
impl CalendarProvider for GoogleCalendarAdapter {
    fn provider_name(&self) -> &'static str {
        "google_calendar"
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    async fn query_busy_windows(
        &self,
        _start_at: DateTime<Utc>,
        _end_at: DateTime<Utc>,
    ) -> Result<Vec<BusyWindow>, ProviderError> {
        let _calendar_id = self.require_ready()?;
        // TODO(verify-doc): Confirm exact Google Calendar v3 `POST /freeBusy` request/response
        // timezone & error envelope (`calendars[id].busy` and `calendars[id].errors`) and
        // OAuth2 service-account JWT assertion exchange against `https://oauth2.googleapis.com/token`
        // (scope `https://www.googleapis.com/auth/calendar`) before enabling live calls.
        Err(ProviderError::Misconfigured(
            "GoogleCalendarAdapter live HTTP transport is not yet activated (see TODO(verify-doc))"
                .to_string(),
        ))
    }

    async fn create_confirmed_event(
        &self,
        _req: CreateCalendarEventRequest,
    ) -> Result<CreateCalendarEventResponse, ProviderError> {
        let _calendar_id = self.require_ready()?;
        // TODO(verify-doc): Confirm exact Google Calendar v3 `POST /calendars/{calendarId}/events`
        // deterministic `id` validation rules (`[a-v0-9]{5,1024}`) and `409 Conflict` idempotent
        // duplicate-ID semantics before enabling live calls.
        Err(ProviderError::Misconfigured(
            "GoogleCalendarAdapter live HTTP transport is not yet activated (see TODO(verify-doc))"
                .to_string(),
        ))
    }
}

/// Deterministic in-memory `CalendarProvider` mock for unit & acceptance tests.
/// Supports programmable busy windows, race-condition injection on a specific call count,
/// and idempotent event creation keyed by `booking_id` / `deterministic_event_id`.
#[derive(Default)]
pub struct MockCalendarProvider {
    enabled: bool,
    busy_windows: Mutex<Vec<BusyWindow>>,
    injected_race_windows: Mutex<Option<(usize, Vec<BusyWindow>)>>,
    query_calls: Mutex<usize>,
    created_events: Mutex<HashMap<String, CreateCalendarEventRequest>>,
    event_create_calls: Mutex<usize>,
    known_booking_ids: Mutex<HashSet<Uuid>>,
    fail_next_create: Mutex<bool>,
}

impl MockCalendarProvider {
    pub fn new(enabled: bool) -> Self {
        Self {
            enabled,
            ..Default::default()
        }
    }

    pub fn set_fail_next_create(&self, should_fail: bool) {
        let mut guard = self
            .fail_next_create
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = should_fail;
    }

    pub fn add_busy_window(
        &self,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
        internal_event_id: Option<&str>,
    ) {
        let mut guard = self.busy_windows.lock().unwrap_or_else(|e| e.into_inner());
        guard.push(BusyWindow {
            start_at,
            end_at,
            internal_event_id: internal_event_id.map(str::to_string),
        });
    }

    /// Injects busy windows starting on the N-th (1-indexed) `query_busy_windows` call
    /// to deterministically simulate a concurrent external booking race condition.
    pub fn inject_race_conflict_on_call(&self, call_number: usize, windows: Vec<BusyWindow>) {
        let mut guard = self
            .injected_race_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        *guard = Some((call_number, windows));
    }

    pub fn query_call_count(&self) -> usize {
        *self.query_calls.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn event_create_call_count(&self) -> usize {
        *self
            .event_create_calls
            .lock()
            .unwrap_or_else(|e| e.into_inner())
    }

    pub fn created_event_count(&self) -> usize {
        self.created_events
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .len()
    }
}

#[async_trait]
impl CalendarProvider for MockCalendarProvider {
    fn provider_name(&self) -> &'static str {
        "mock_google_calendar"
    }

    fn is_enabled(&self) -> bool {
        self.enabled
    }

    async fn query_busy_windows(
        &self,
        start_at: DateTime<Utc>,
        end_at: DateTime<Utc>,
    ) -> Result<Vec<BusyWindow>, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled("google_calendar".to_string()));
        }
        let call_num = {
            let mut calls = self.query_calls.lock().unwrap_or_else(|e| e.into_inner());
            *calls += 1;
            *calls
        };
        let mut result: Vec<BusyWindow> = self
            .busy_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .filter(|w| w.overlaps(start_at, end_at))
            .cloned()
            .collect();

        if let Some((trigger_call, injected)) = self
            .injected_race_windows
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
        {
            if call_num >= trigger_call {
                result.extend(
                    injected
                        .into_iter()
                        .filter(|w| w.overlaps(start_at, end_at)),
                );
            }
        }
        Ok(result)
    }

    async fn create_confirmed_event(
        &self,
        req: CreateCalendarEventRequest,
    ) -> Result<CreateCalendarEventResponse, ProviderError> {
        if !self.enabled {
            return Err(ProviderError::Disabled("google_calendar".to_string()));
        }
        {
            let mut calls = self
                .event_create_calls
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            *calls += 1;
        }
        {
            let mut fail_guard = self
                .fail_next_create
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if *fail_guard {
                *fail_guard = false;
                return Err(ProviderError::Upstream(
                    "synthetic calendar event creation failure".to_string(),
                ));
            }
        }
        let mut events = self
            .created_events
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let event_id = req.deterministic_event_id.clone();
        if events.contains_key(&event_id) {
            return Ok(CreateCalendarEventResponse {
                event_id,
                created: false,
            });
        }
        self.known_booking_ids
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(req.booking_id);
        events.insert(event_id.clone(), req);
        Ok(CreateCalendarEventResponse {
            event_id,
            created: true,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn utc(y: i32, m: u32, d: u32, h: u32, min: u32) -> DateTime<Utc> {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0).unwrap()
    }

    fn sample_req(
        booking_id: Uuid,
        start: DateTime<Utc>,
        end: DateTime<Utc>,
    ) -> CreateCalendarEventRequest {
        CreateCalendarEventRequest {
            booking_id,
            deterministic_event_id: deterministic_calendar_event_id(booking_id),
            package_code: PackageCode::Essencial,
            service_kind: "ensaio_externo".to_string(),
            slot_city: "Juazeiro do Norte".to_string(),
            slot_start_at: start,
            slot_end_at: end,
            timezone: DEFAULT_GOOGLE_CALENDAR_TIMEZONE.to_string(),
        }
    }

    #[tokio::test]
    async fn calendar_gate_off_fails_closed() {
        let adapter = GoogleCalendarAdapter::disabled();
        assert!(!adapter.is_enabled());
        assert!(matches!(
            adapter
                .query_busy_windows(utc(2027, 1, 10, 14, 0), utc(2027, 1, 10, 16, 0))
                .await,
            Err(ProviderError::Disabled(_))
        ));
        assert!(matches!(
            adapter
                .create_confirmed_event(sample_req(
                    Uuid::new_v4(),
                    utc(2027, 1, 10, 14, 0),
                    utc(2027, 1, 10, 16, 0),
                ))
                .await,
            Err(ProviderError::Disabled(_))
        ));
    }

    #[tokio::test]
    async fn calendar_free_occupied_overlap_and_privacy() {
        let mock = MockCalendarProvider::new(true);
        mock.add_busy_window(
            utc(2027, 1, 10, 14, 0),
            utc(2027, 1, 10, 16, 0),
            Some("secret-external-event-id"),
        );

        // Free slot before busy window
        let free = mock
            .query_busy_windows(utc(2027, 1, 10, 10, 0), utc(2027, 1, 10, 12, 0))
            .await
            .unwrap();
        assert!(free.is_empty());

        // Exact occupied slot
        let occupied = mock
            .query_busy_windows(utc(2027, 1, 10, 14, 0), utc(2027, 1, 10, 16, 0))
            .await
            .unwrap();
        assert_eq!(occupied.len(), 1);

        // Partial overlap slot
        let overlap = mock
            .query_busy_windows(utc(2027, 1, 10, 15, 0), utc(2027, 1, 10, 17, 0))
            .await
            .unwrap();
        assert_eq!(overlap.len(), 1);

        // Privacy: internal_event_id must NEVER be serialized
        let json = serde_json::to_string(&overlap[0]).unwrap();
        assert!(!json.contains("secret-external-event-id"));
        assert!(!json.contains("internal_event_id"));
    }

    #[tokio::test]
    async fn calendar_race_conflict_detected_on_recheck() {
        let mock = MockCalendarProvider::new(true);
        mock.inject_race_conflict_on_call(
            2,
            vec![BusyWindow {
                start_at: utc(2027, 1, 10, 14, 30),
                end_at: utc(2027, 1, 10, 16, 30),
                internal_event_id: Some("concurrent-external".to_string()),
            }],
        );

        // Initial availability check: slot is free
        let first = mock
            .query_busy_windows(utc(2027, 1, 10, 14, 0), utc(2027, 1, 10, 16, 0))
            .await
            .unwrap();
        assert!(first.is_empty());

        // Immediate pre-confirmation re-check: slot became occupied -> caller must move to manual_review
        let recheck = mock
            .query_busy_windows(utc(2027, 1, 10, 14, 0), utc(2027, 1, 10, 16, 0))
            .await
            .unwrap();
        assert_eq!(recheck.len(), 1);
        assert_eq!(mock.created_event_count(), 0);
    }

    #[tokio::test]
    async fn calendar_idempotent_event_creation_by_booking_id() {
        let mock = MockCalendarProvider::new(true);
        let booking_id = Uuid::new_v4();
        let req = sample_req(booking_id, utc(2027, 1, 12, 14, 0), utc(2027, 1, 12, 16, 0));

        let first = mock.create_confirmed_event(req.clone()).await.unwrap();
        let retry = mock.create_confirmed_event(req).await.unwrap();

        assert!(first.created);
        assert!(!retry.created);
        assert_eq!(first.event_id, retry.event_id);
        assert_eq!(first.event_id, deterministic_calendar_event_id(booking_id));
        assert_eq!(mock.created_event_count(), 1);
        assert_eq!(mock.event_create_call_count(), 2);
    }

    #[test]
    fn calendar_auth_mode_defaults_to_vault_oauth2_and_vault_fields_match() {
        assert_eq!(CalendarAuthMode::default(), CalendarAuthMode::VaultOAuth2);
        let adapter = GoogleCalendarAdapter::disabled();
        assert!(!adapter.is_enabled());
        assert_eq!(adapter.auth_mode(), CalendarAuthMode::VaultOAuth2);
        assert_eq!(
            GOOGLE_CALENDAR_VAULT_OAUTH_FIELDS,
            &["client_id", "client_secret", "refresh_token"]
        );
    }

    #[test]
    fn calendar_oauth_scope_allowlist_enforces_least_privilege() {
        assert!(is_allowed_calendar_oauth_scope(
            GOOGLE_CALENDAR_MIN_FREEBUSY_SCOPE
        ));
        assert!(is_allowed_calendar_oauth_scope(
            GOOGLE_CALENDAR_MIN_EVENTS_SCOPE
        ));
        assert!(!is_allowed_calendar_oauth_scope(
            "https://www.googleapis.com/auth/calendar"
        ));
        assert!(!is_allowed_calendar_oauth_scope(
            "https://www.googleapis.com/auth/calendar.acls"
        ));
        assert!(!is_allowed_calendar_oauth_scope(
            "https://www.googleapis.com/auth/drive"
        ));
        assert!(!is_allowed_calendar_oauth_scope(""));
    }

    #[tokio::test]
    async fn calendar_vault_oauth2_fails_closed_without_network_and_redacts_debug() {
        let synthetic_id = "synthetic-calendar-id-never-logged";
        let synthetic_secret = "synthetic-service-account-never-logged";
        let adapter = GoogleCalendarAdapter::new(
            true,
            DEFAULT_GOOGLE_CALENDAR_API_BASE_URL.to_string(),
            Some(synthetic_id.to_string()),
            DEFAULT_GOOGLE_CALENDAR_NAME.to_string(),
            DEFAULT_GOOGLE_CALENDAR_TIMEZONE.to_string(),
            Some(synthetic_secret.to_string()),
        );

        let dbg = format!("{adapter:?}");
        assert!(!dbg.contains(synthetic_id));
        assert!(!dbg.contains(synthetic_secret));
        assert!(dbg.contains("VaultOAuth2"));

        let err = adapter
            .query_busy_windows(utc(2027, 1, 10, 14, 0), utc(2027, 1, 10, 16, 0))
            .await
            .unwrap_err();
        assert!(matches!(err, ProviderError::Misconfigured(_)));
        assert!(!err.to_string().contains(synthetic_id));
        assert!(!err.to_string().contains(synthetic_secret));

        let legacy = adapter.with_auth_mode(CalendarAuthMode::ServiceAccountDeprecated);
        assert_eq!(
            legacy.auth_mode(),
            CalendarAuthMode::ServiceAccountDeprecated
        );
        let legacy_err = legacy
            .create_confirmed_event(sample_req(
                Uuid::new_v4(),
                utc(2027, 1, 10, 14, 0),
                utc(2027, 1, 10, 16, 0),
            ))
            .await
            .unwrap_err();
        assert!(matches!(legacy_err, ProviderError::Misconfigured(_)));
    }
}
