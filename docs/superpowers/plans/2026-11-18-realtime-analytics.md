# Plan: Real-Time Analytics Dashboard (Finding 45)

Implement a real-time analytics dashboard as requested in Finding 45 (`API-186..188`).

## 1. Objectives
- Implement `API-186`: Get overall event statistics (total registered, check-ins, etc.).
- Implement `API-187`: Get real-time participant activity trends.
- Implement `API-188`: Get attendee distribution by status.

## 2. Technical Approach
- Define new API endpoints in `src/controllers/admin_analytics.rs`.
- Implement service methods in `src/services/analytics.rs` for performance.
- Use PostgreSQL window functions and aggregation for efficient data retrieval.
- Add route wiring in `src/controllers/admin_events.rs` or a separate `analytics.rs`.

## 3. Tasks
- [ ] Create `src/services/analytics.rs` for data aggregation logic.
- [ ] Define controller methods for `API-186..188`.
- [ ] Wire routes to `config/routes.rs`.
- [ ] Add tests for the new analytics endpoints.
- [ ] Run `cargo fmt`, `cargo clippy`, and `cargo test`.
