# Community Impact & Organizer Analytics Runbook (`P4-F05`)

## Overview
- **Public Impact Endpoint**: `GET /api/v1/community/impact?window={6m|12m|all}&granularity={monthly|quarterly|yearly}`
  - Served with `Cache-Control: public, max-age=300`, strong quoted SHA-256 `ETag` (`If-None-Match` -> `304 Not Modified`), and `X-Content-Type-Options: nosniff`.
  - Strictly PII-free aggregate metrics only; excludes admin conversion, no-show, approval latency, discovery attribution, draft/cancelled counts, and low-volume (< `min_public_feedback_responses` / < 10 resource accesses / < 2 tag events) indicators.
- **Organizer Overview & CSV**: `GET /api/v1/admin/analytics/overview` and `GET /api/v1/admin/analytics/overview.csv`
  - Accepts `months` (`1..=60`, default `12`), `all_time` (`true|false`), `granularity` (`monthly|quarterly|yearly`), and optional `series_id`.
  - Served with `Cache-Control: no-store`. CSV export uses UTF-8 BOM (`\u{FEFF}`) and neutralizes spreadsheet formula triggers (`=`, `+`, `-`, `@`, `\t`, `\r`).

## Metric & Bug-Fix Definitions
1. **Unbounded Cohort Retention (`lifetime_first_participation`)**: Period buckets evaluate `MIN(period_key)` across all historical `published`/`completed` events before filtering by the selected reporting window, preventing pre-window attendees from appearing as `new_attendees`.
2. **Eligible Activity Denominators**: Only `events.status IN ('published', 'completed')` contribute to activity, participation, speaker, volunteer, and engagement KPIs. `draft_events` and `cancelled_events` are tracked separately for organizers.
3. **Reporting Timezone**: `settings.community_impact.reporting_timezone` defaults to `Asia/Ho_Chi_Minh` (`config/*.yaml`), validated at boot via `chrono_tz::Tz`.
4. **Tracked Conversion & No-Shows**: Uses `tracked_events` (`completed` events with `>= 1` check-in row) matching `participation_tracking.rs`.

## Configuration (`settings.community_impact`)
| Key | Default | Bounds | Purpose |
|---|---|---|---|
| `cache_ttl_seconds` | `600` (prod), `30` (dev/test) | `30..=3600` | Server-side singleflight cache TTL per `(window, granularity)` slot |
| `reporting_timezone` | `Asia/Ho_Chi_Minh` | Valid IANA `Tz` | Period rollup boundary timezone |
| `min_public_feedback_responses` | `5` | `1..=100` | K-anonymity floor before `avg_feedback_rating` becomes public |

## Observability & Troubleshooting
- **Prometheus counter**: `event_platform_community_impact_cache_requests_total{result="hit"|"miss"}` exported via `/metrics`.
- **Rate limit**: `settings.http_rate_limit.public_impact_ip` (`RateLimitScope::PublicImpactIp`).
- **Smoke verification**: Step `10d` in `deploy/smoke.sh` verifies `200`, `Cache-Control: public, max-age=300`, `ETag`, and `304` on `/api/v1/community/impact`.
