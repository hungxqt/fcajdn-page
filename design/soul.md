---
status: ratified
---

# Design Soul: AWS First Cloud AI Journey

Declared stance for every UI in `frontend/`. Full spec: `docs/UI_DESIGN/DESIGN.md`.

## Never

- A brand hue, gradient, or decorative color. The interface is monochrome; red is for errors only.
- `status.error-ring` (#fb2c36) as text color. Use `status.error-text`.
- `text.subtle` (#737373) on `surface.muted`. It fails AA (4.35:1); use `text.muted`.
- Radii outside `rounded.xs/sm/md/lg`. No 18px or 24px corners from the retired design.
- Blurry or tinted shadows; depth comes from 1px rings.
- Hidden focus rings, color-only state, or labels like "Click here" / "Submit".
- Raw hex, px or font sizes in components when a token exists.

## Always

- Pill buttons, 6px cards and inputs, Geist type, near-black ink on white and light gray.
- A visible 2px black focus ring on every interactive element.
- Seven states per interactive component: default, hover, focus-visible, active, disabled, loading, error.
- Empty, loading, error and long-content states for every data view.
- WCAG 2.2 AA, checked at 375 / 768 / 1440px.

## Voice

- Concise, confident, specific. Verb + object ("Register for event", "Download ticket").
- Errors say what happened and what to do next. No blame, no filler.
