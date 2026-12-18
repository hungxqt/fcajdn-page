# Frontend agent guide

Read before writing any UI in `frontend/`.

## Design system (mandatory)

1. `docs/UI_DESIGN/DESIGN.md`: the spec. Colors, type, spacing, radii, shadows, component states, accessibility checks, do/don't. Source: awsfcaj.com extraction, owner-approved. It overrides any older style in the repo.
2. `docs/UI_DESIGN/tokens.json`: machine values (DTCG). `design/`: sealed `ui` store (do not hand-edit; change tokens with `ui ds change-token`).
3. `frontend/src/styles/tokens.css`: CSS variables. Use layer 1 (`--color-*`, `--spacing-*`, `--radius-*`, `--shadow-*`, `--font-*`). Layer 2 aliases (`--bg-*`, `--text-*`, `--space-*`...) exist only for legacy CSS; do not use them in new code.
4. `design/soul.md`: Never/Always rules.

## Themes and token workflow

The app has two themes, Light and Ink (DESIGN.md, section "Themes: Light and Ink"), plus System, which follows the OS. Colors and shadows are generated from `tokens.json`:

1. Edit `docs/UI_DESIGN/tokens.json`. A themed token keeps its Light value in `$value` and its Ink value in `$extensions["fcaj.theme"].ink`. Every new color needs an Ink value unless it is deliberately theme-independent (paper, QR and `glass.dark-*`).
2. Run `npm run tokens` in `frontend/`. It rewrites `src/styles/themes.generated.css`, `src/lib/theme/palette.generated.ts` and the generated regions in `src/styles/tailwind.css` and `src/theme/theme-init.js`. Commit them: the build never runs the generator.
3. `npm run tokens:check` (and `src/styles/tokens/generateThemeTokens.test.ts` in `npm test`) fails when an output is stale.

Rules:
- Components use Layer 1 utilities only; they flip with the theme. Never branch on the theme in component code.
- Canvas, QR codes, downloaded images and print read `PAPER` and `QR` from `palette.generated.ts`, never `getComputedStyle`. On-screen documents (QR frames, the certificate sheet, badge previews) carry `theme-paper`; surfaces that are dark by design (presenters, kiosk, camera, hero video, dark home bands) carry `theme-stage`. A scope root sets its own background and text color.
- Check both themes at 375 / 768 / 1440px (`npm run visual` has Light and Ink projects; see `visual/README.md`).

## Stack and direction

- Target stack: Tailwind v4 + shadcn/ui (Radix). Migrate screen by screen; do not add to legacy `global.css`. Layout and component names: DESIGN.md sections Layout and Components (chosen pattern: Schedule & Action-First).
- Glass (`backdrop-blur`) only on floating layers: header, bottom nav, sticky bars, popovers, dialog scrim. Always with a solid fallback. Never on cards, tables, forms, QR.
- Logo: `public/brand/fcaj-danang-logo.svg`.

## Hard rules

- Monochrome. No brand hue. Red only for errors; error text uses `--color-status-error-text`, never `--color-status-error-ring`.
- `--color-text-subtle` only on `--color-surface-base`. On gray surfaces use `--color-text-muted`.
- Buttons and badges are pills (`--radius-lg`); cards, inputs, menus use `--radius-md`.
- Every interactive element: default, hover, focus-visible (2px ring: black in Light, white in Ink), active, disabled, loading, error.
- No new radii, spacing, font sizes or colors. Need one? Add a token to `tokens.json` first.
- WCAG 2.2 AA. Check 375 / 768 / 1440px in Light and Ink.

## Verify

```sh
ui ds a11y --dir ..          # token contrast pairs
ui designmd audit ../docs/UI_DESIGN
ui gate <rendered-page.html> --tokens ../docs/UI_DESIGN/tokens.json
```

Design-OS skills: `design-os` (CLI router) and `design-os-designer` (build, check, hand over). Run `ui guide` for the workflow map.

## Deploy notes

- Set `VITE_PUBLIC_ORIGIN` to the public site origin, for example `https://events.example.com`, during the production build. Vite writes absolute `og:image` and `twitter:image` URLs from it. Local and preview builds fall back to `/brand/fcaj-danang-og.png` when the variable is unset.
