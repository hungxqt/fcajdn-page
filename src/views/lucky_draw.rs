//! PII-minimized views for Organizer & Presentation Lucky Draw endpoints (`P1-F03`).
//!
//! Intentionally excludes attendee emails, phone numbers, internal integer user IDs, and raw
//! check-in ticket codes so projector presentation mode cannot accidentally leak PII.

use serde::Serialize;
use ts_rs::TS;
use uuid::Uuid;

use crate::models::event_lucky_draw_winners::LuckyDrawWinnerStatus;

#[derive(Debug, Clone, Serialize, TS)]
pub struct LuckyDrawPrizeView {
    pub id: Uuid,
    pub title: String,
    pub description: Option<String>,
    pub quantity: i32,
    pub display_order: i32,
    pub exclude_staff: bool,
    pub exclude_speakers: bool,
    pub exclude_prior_event_winners: bool,
    #[ts(type = "number")]
    pub active_winner_count: usize,
    #[ts(type = "number")]
    pub remaining_slots: usize,
    #[ts(type = "number")]
    pub eligible_count: usize,
    pub latest_round_number: i32,
    pub archived_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct LuckyDrawWinnerView {
    pub winner_pid: Uuid,
    pub prize_id: Uuid,
    pub prize_title: String,
    pub display_name: String,
    pub ticket_suffix: String,
    pub round_number: i32,
    pub slot_index: i32,
    pub eligible_pool_size: i32,
    pub status: LuckyDrawWinnerStatus,
    pub drawn_at: String,
    pub claimed_at: Option<String>,
    pub forfeited_at: Option<String>,
    pub forfeit_reason: Option<String>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct LuckyDrawOverviewView {
    pub event_id: Uuid,
    pub event_title: String,
    #[ts(type = "'draft' | 'published' | 'cancelled' | 'completed'")]
    pub event_status: String,
    #[ts(type = "number")]
    pub checked_in_count: i64,
    pub last_check_in_at: Option<String>,
    #[ts(type = "number")]
    pub active_staff_count: i64,
    pub prizes: Vec<LuckyDrawPrizeView>,
    pub winners: Vec<LuckyDrawWinnerView>,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct LuckyDrawRoundResultView {
    pub prize: LuckyDrawPrizeView,
    pub winners: Vec<LuckyDrawWinnerView>,
    #[ts(type = "number")]
    pub remaining_slots: usize,
    #[ts(type = "number")]
    pub eligible_count_after: usize,
    pub draw_request_id: Uuid,
    pub idempotent_replay: bool,
}

#[derive(Debug, Clone, Serialize, TS)]
pub struct ForfeitAndRedrawResultView {
    pub forfeited_winner: LuckyDrawWinnerView,
    pub replacement_winner: Option<LuckyDrawWinnerView>,
    pub prize: LuckyDrawPrizeView,
    #[ts(type = "number")]
    pub eligible_count_after: usize,
}
