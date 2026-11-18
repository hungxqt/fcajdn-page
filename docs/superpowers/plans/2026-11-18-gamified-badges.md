# Plan: Gamified Achievement Badges (API-173..176)

## Overview
Implement a gamification system to award achievement badges to users based on their activity (e.g., submitting speaker proposals, participating in events).

## API Endpoints
- `API-173`: `POST /api/v1/admin/badges` - Create a new badge
- `API-174`: `GET /api/v1/badges` - List all badges
- `API-175`: `POST /api/v1/admin/users/:user_id/badges` - Assign a badge to a user
- `API-176`: `GET /api/v1/me/badges` - Get badges for the current user

## Implementation Steps

### 1. Data Model
- `badges` table: `id`, `name`, `description`, `icon_url`, `criteria`, `created_at`
- `user_badges` table: `id`, `user_id`, `badge_id`, `awarded_at`

### 2. Migration
- Create migrations for `badges` and `user_badges` tables.

### 3. Backend Implementation
- Implement models in `src/models/badges.rs` and `src/models/user_badges.rs`.
- Implement controllers for Admin and User badge routes.
- Implement services for badge assignment.

### 4. Testing
- Add E2E tests for the new APIs.
- Add unit tests for badge logic.

## Estimated Timeline
- Implementation: 1 day
- Testing: 0.5 day
