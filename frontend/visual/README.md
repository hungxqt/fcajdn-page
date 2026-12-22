# Visual harness

Playwright screenshots of every renderable route at 375, 768 and 1440 px for three roles (guest, `dev.user`, `dev.admin`), in both themes, plus a pixel diff. Local use only.

## Projects

| Project | Viewport | Theme |
|---|---|---|
| `w375`, `w768`, `w1440` | 375x812, 768x1024, 1440x900 | Light: `pages.shot.ts` stores `fcaj:theme=light` before the page loads, so the OS scheme does not matter |
| `w375-ink`, `w768-ink`, `w1440-ink` | same | Ink: `fcaj:theme=ink` is stored and the browser reports a dark OS (`colorScheme: 'dark'`) |

`npm run visual` runs all six. Pick some with `--project`, for example `npm run visual -- --project=w375 --project=w768 --project=w1440` for a Light-only run against an older build that has no Ink theme. Compare Light against Light and Ink against Ink: `visual:diff` takes one project folder on each side.

## Environment variables

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `VISUAL_PASSWORD` | yes | none | Password of the local `dev.user@example.com` and `dev.admin@example.com` accounts. Setup stops with an error when it is missing. |
| `BASE_URL` | no | `http://localhost:5173` | App under test. |
| `API_URL` | no | `http://localhost:5150` | Backend used for login and for finding record ids. Must be a loopback host (`localhost`, `127.0.0.1`, `::1`); anything else is refused. |
| `VISUAL_OUT` | no | `visual/out` | Folder for screenshots (`<VISUAL_OUT>/<project>/<role>__<route>.png`). |
| `DIFF_THRESHOLD` | no | `0.1` | pixelmatch colour threshold for `visual:diff`. |

## Run

```powershell
cd frontend
npx playwright install chromium          # once
$env:VISUAL_PASSWORD = '<local dev password>'
$env:VISUAL_OUT = 'C:\path\to\new'
npm run visual
npm run visual:diff -- C:\path\to\baseline C:\path\to\new   # exit 1 if any shot differs
```

## Serving the app

`pages.shot.ts` freezes animations with `page.addStyleTag`, which the backend's CSP blocks, so shoot a Vite dev server rather than the backend-served build. Vite proxies `/api`, `/theme-init.js` and the other backend paths to `VITE_DEV_PROXY_TARGET` (default `http://localhost:5150`). To use a backend on another port:

```powershell
cd frontend
$env:VITE_DEV_PROXY_TARGET = 'http://localhost:5161'
npx vite --port 5183 --strictPort
# in another shell
$env:BASE_URL = 'http://localhost:5183'; $env:API_URL = 'http://localhost:5161'
npm run visual
```

The backend must allow the Vite origin in `CORS_ALLOW_ORIGINS` (for example `http://localhost:5183`).

## Seed data

Every shot needs the same data on both sides of a diff. Before the first run, the database needs:

- `dev.user@example.com` (verified) and `dev.admin@example.com` (verified, then promoted with `cargo run -- task create_admin email:dev.admin@example.com`), both with `VISUAL_PASSWORD`;
- published in-person, online and hybrid events and one draft event;
- a pending registration for `dev.user` on the in-person event, and an approved registration with a ticket on the online event;
- a speaker submission by `dev.user`;
- a series with a slug, and a topic in the topic bank;
- for the presenter routes, an open poll and a lucky-draw prize on the online event;
- for the leaderboard routes, the "Community leaderboard" switch on, several members with a public profile and the leaderboard opt-in who have points (for example after `contributions_backfill dry_run:false`), no contribution rows in January 2001, and exactly two opted-in members with rows in February 2001 (two `special_contribution` awards recorded through the admin API, which needs an admin with `contributions.manage`). `member-contributions` shoots the all-time Top 1 and is skipped while the board answers 404.

`global-setup.ts` finds these ids through the API. A route whose id is missing is reported as skipped (`no seed record for <path>`), so check the skip count after a run. Routes needing an emailed token, an issued certificate or a kiosk session are not shot (see `SKIPPED` in `routes.ts`).

## Stability

The page clock is fixed and animations are off.

Server-computed ages and timestamps still change every minute. They are not covered with an overlay, because an overlay changes size with the text. Instead the rules in `REDACTIONS` (`routes.ts`) rewrite them in the page to fixed text (`00 min`, `00/00/0000, 00:00`) before the screenshot. Other text, for example the `30 min` duration badge, is untouched.

Each rule has:

- `routes`: regex for the page pathname where it applies.
- `selector`: the element that owns the text (a row, or the text node's element).
- `label`: for rows, the whole label text (anchored regex) that must match before the value is rewritten.
- `target`: the value node inside the row.
- `max`: most nodes the rule may change on one page.

`pages.shot.ts` prints one line per rule and shot (`redact <project> <role> <slug> <path> <rule> matched=N changed=N`). It fails the shot when a rule matches a node on a route outside its `routes`, or changes more than `max` nodes. Rows that hold plain counts are not rewritten.

When a later phase renames an element or label that a rule uses, the age text reappears and the diff shows it: update the rule. A new age element needs a new rule.

`[data-visual-mask]` is an opt-in overlay selector; no page uses it now. Login tokens are cached in `visual/.cache` (git-ignored) and reused while more than 2 h remain.
