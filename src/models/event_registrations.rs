//! Backward-compatibility facade redirecting to `event_participations` (design 6.5, M1).

pub use super::event_participations::{
    effective_status, effective_status_for_participation, event_participations, ActiveModel,
    Column, Entity, Model, ParticipationType, RegistrationStatus, SpeakerParticipationStatus,
};
