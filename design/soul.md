---
status: ratified
---

# Design Soul: AWS First Cloud AI Journey

Declared stance for every UI in `frontend/`. Full spec: `docs/UI_DESIGN/DESIGN.md`.

## Never

- A brand hue, gradient, color orb, or decorative color. The interface is monochrome; red is for errors only.
- Glass on content surfaces (cards, tables, forms, inputs, QR codes, tickets). Glass is only for floating layers.
- `status.error-ring` (#fb2c36) as text color. Use `status.error-text`.
- `text.subtle` (#737373) on `surface.muted`. It fails AA (4.35:1); use `text.muted`.
- Radii outside `rounded.xs/sm/md/lg`. No 18px or 24px corners from the retired design.
- Decorative shadows; depth comes from 1px rings and, for floating layers only, glass.
- Hidden focus rings, color-only state, or labels like "Click here" / "Submit".
- Raw hex, arbitrary Tailwind values (`p-[13px]`) or font sizes when a token exists.
- A second component for a purpose an existing one already serves.

## Always

- Pill buttons, 6px cards and inputs, Geist type (Geist Mono for dates, codes, numerals), near-black ink on white and light gray.
- A visible 2px black focus ring on every interactive element.
- Seven states per interactive component: default, hover, focus-visible, active, disabled, loading, error.
- Empty, loading, error and long-content states for every data view.
- A solid fallback for every glass layer, and no blur under reduced transparency.
- WCAG 2.2 AA, checked at 375 / 768 / 1440px.

## Voice

- Concise, confident, specific. Verb + object ("Register for event", "Download ticket").
- Errors say what happened and what to do next. No blame, no filler.
