# Plan Finding 53: Web Components UI Library (API-210..212)

This plan outlines the implementation of a Web Components UI Library following the provided modern web best practices.

## Overview
We will build a set of reusable, framework-agnostic UI components using standard Web Components primitives: Custom Elements, Shadow DOM, and HTML Templates.

## Key Principles & Guidelines
Following `modern-web-guidance`:
- **Native over Custom**: Use native elements (e.g., `<button>`, `<details>`) whenever possible. Only use custom elements when encapsulated behavior or a custom JS-backed API is required.
- **Accessibility**: Use `ElementInternals` for ARIA state and roles to maintain semantic integrity within the Shadow DOM boundary.
- **Styling**: Theme using CSS custom properties (`var(--...)`) for decoupling, and expose `::part` for constrained, design-system-safe styling.
- **Encapsulation**: Attach shadow roots with `mode: 'open'`.

## Implementation Strategy

### 1. Architectural Foundation
- **Kebab-case tags**: All components must use hyphenated names (e.g., `ui-button`).
- **Semantic Markup**: All templates must use native HTML semantics inside the shadow root.
- **Encapsulation**: Use `attachShadow({ mode: 'open' })`.

### 2. Component Design (API-210..212)
We will focus on three initial component patterns:

| ID | Component | Focus |
| :--- | :--- | :--- |
| **API-210** | `ui-card` | Layout & Styling, Container Queries |
| **API-211** | `ui-toggle` | State Management & ARIA (ElementInternals) |
| **API-212** | `ui-form-control` | Form Association |

### 3. Development Workflow
1.  **Generate**: Use `cargo loco generate` where applicable for surrounding app wiring (if any).
2.  **Modernize**: Implement components using `ElementInternals` and custom properties.
3.  **Verify**: Cross-check with `accessible-web-components` and `styling-web-components` guides.

## Tasks
- [ ] Implement `ui-card` with Container Query support (API-210)
- [ ] Implement `ui-toggle` with `ElementInternals` (API-211)
- [ ] Implement `ui-form-control` (Form-Associated Custom Element) (API-212)
- [ ] Verify accessibility compliance for all components
- [ ] Document theming API (`::part` and custom properties)
