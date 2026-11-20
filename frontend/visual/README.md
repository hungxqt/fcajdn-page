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

Stability: the page clock is fixed, animations are off, and server-computed ages/timestamps are masked (the ticket QR is stable once issued and is not masked) (`routes.ts`: `AGE_TEXT_MASKS`, `GLOBAL_MASKS`). Login tokens are cached in `visual/.cache` (git-ignored) and reused while more than 2 h remain.
