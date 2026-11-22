# Visual harness

Playwright screenshots of every renderable route at 375, 768 and 1440 px for three roles (guest, `dev.user`, `dev.admin`), plus a pixel diff. Local use only.

## Environment variables

| Variable | Required | Default | Meaning |
|---|---|---|---|
| `VISUAL_PASSWORD` | yes | none | Password of the local `dev.user@example.com` and `dev.admin@example.com` accounts. Setup stops with an error when it is missing. |
| `BASE_URL` | no | `http://localhost:5173` | App under test. |
| `API_URL` | no | `http://localhost:5150` | Backend used for login and for finding record ids. Must be a loopback host (`localhost`, `127.0.0.1`, `::1`); anything else is refused. |
| `VISUAL_OUT` | no | `visual/out` | Folder for screenshots (`<VISUAL_OUT>/<w375\|w768\|w1440>/<role>__<route>.png`). |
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

The data must match the baseline: seeded events, dev.user pending registration on the in-person event, an approved registration with a ticket, and a speaker submission. Routes needing an emailed token are not shot (see `SKIPPED` in `routes.ts`).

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
