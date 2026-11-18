# Live Presence & Typing Plan (API-201..203)

## 1. Objective
Implement a real-time live presence and typing indicator system to enhance collaboration and user engagement in the Loco application.

## 2. Requirements (API-201..203)
*   **API-201: Presence Tracking**
    *   Track active users in real-time.
    *   Store and manage connection state (online/offline).
    *   Handle connection/disconnection events.
*   **API-202: Typing Indicators**
    *   Detect and broadcast typing events.
    *   Throttled/debounced event broadcasting to avoid performance issues.
    *   Display indicators to other users in the same context (e.g., chat, room).
*   **API-203: Real-time Synchronization**
    *   Use WebSockets or a robust real-time communication channel.
    *   Efficient broadcasting of state updates to connected clients.
    *   Ensure low latency and minimal bandwidth consumption.

## 3. Implementation Strategy
*   **Backend**: Utilize Loco's built-in WebSocket support (if available) or integrate a suitable real-time library (e.g., `axum` websockets if Loco exposes it). Store ephemeral presence state in Redis.
*   **Frontend**: Create custom hooks (`usePresence`, `useTypingIndicator`) to manage real-time state. Use lightweight DOM updates or React state for rendering indicators.
*   **Event Handling**: Implement debouncing/throttling for typing events.

## 4. Deliverables
*   `src/models/presence.rs` (if necessary)
*   `src/controllers/realtime.rs` (WebSocket handler)
*   `frontend/src/hooks/usePresence.js`
*   `frontend/src/hooks/useTyping.js`
*   `frontend/src/components/PresenceIndicator.js`
*   `frontend/src/components/TypingIndicator.js`
*   Integration tests for real-time events.

## 5. Timeline & Milestones
*   [ ] Design WebSocket protocol for presence/typing (API-201, 202) - *1 day*
*   [ ] Implement backend real-time handlers (API-201, 203) - *2 days*
*   [ ] Develop frontend hooks and indicators (API-202) - *2 days*
*   [ ] Performance optimization and testing (API-203) - *1 day*
