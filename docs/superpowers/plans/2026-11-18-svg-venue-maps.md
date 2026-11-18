# Plan: Finding 43 - Interactive SVG Venue Maps (API-180..182)

## Objective
Implement interactive SVG venue maps for events. This feature will allow users to view event venue layouts and interact with specific zones/areas if applicable.

## API Contracts (API-180..182)

- **API-180**: `GET /api/events/:event_id/venue-map`
    - Returns `SVG` content or URL to S3.
- **API-181**: `GET /api/events/:event_id/venue-map/zones`
    - Returns JSON mapping of interactive SVG elements.
- **API-182**: `POST /api/events/:event_id/venue-map/interaction`
    - Handles clicks/interactions.

## Technical Approach (Loco Framework)
1. **Model**:
    - Extend `Event` model or create a new `VenueMap` model if needed (check database schema).
    - Store SVG data or reference to storage (S3).
2. **Controller/Service**:
    - Implement handlers for `API-180`, `API-181`, `API-182`.
    - `API-180` to return SVG content or a URL.
    - `API-181` to return metadata about SVG interactive elements.
3. **Frontend**:
    - Integrate with React frontend to render SVG and attach event handlers.

## Roadmap
1. [ ] Analyze database schema for venue mapping storage.
2. [ ] Define API contracts (`API-180`, `API-181`, `API-182`).
3. [ ] Implement Backend (Model/Service/Controller).
4. [ ] Implement Frontend (SVG Rendering/Interactivity).
5. [ ] Integration Testing.

## Questions
- What is the storage mechanism for venue maps (database vs. S3)?
- Are interactive zones static or dynamic?
