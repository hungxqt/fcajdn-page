# Plan: Personalized "Event Recap" Generator (Finding 46, API-189..191)

## Overview
Implement a personalized "Event Recap" system that generates a summary of a user's participation in an event.

## APIs
- `API-189`: `GET /api/v1/me/events/:event_id/recap`
- `API-190`: `GET /api/v1/admin/events/:event_id/recaps` (admin overview)
- `API-191`: `POST /api/v1/admin/events/:event_id/recaps/dispatch` (manual dispatch)

## Implementation Plan
1.  **Model**: Define `EventRecap` model (or extend existing).
2.  **Service**: Implement logic to:
    - Verify participation.
    - Aggregate data (sessions, feedback, participation status).
    - Generate summary (could be simple structured data for now).
3.  **Controller**:
    - `API-189` (User): Retrieve recap for a specific event.
    - `API-190` (Admin): List recaps.
    - `API-191` (Admin): Trigger recap email/dispatch.
4.  **Database**: Add necessary indices or tables if needed.
5.  **Tests**: Add integration tests.

## Rules
- Fat model, slim controller.
- Use Loco generator.
