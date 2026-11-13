# Phase 1 verification notes

Entries follow the plan format (section 5). Each workstream appends only its own sections.

## Toolchain — Rust 1.95.0 on x86_64-pc-windows-msvc (ws-A)
Status: Resolved
Evidence:
- `rustup show active-toolchain` -> `1.95.0-x86_64-pc-windows-msvc (overridden by '...\web-source\rust-toolchain.toml')`
- `rustc -vV` -> `rustc 1.95.0 (59807616e 2026-04-14)`, `host: x86_64-pc-windows-msvc`
- `cargo build`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace` all pass with this toolchain (linker `rust-lld` via `.cargo/config.toml`).
- loco-rs 1.3.1 MSRV is 1.94, so 1.95.0 is compatible.
Conclusion: The plan said to try the gnu host first. `channel = "1.95.0"` makes rustup install a new toolchain for the host triple it resolves by default, which on this machine is msvc (the "default" `stable-x86_64-pc-windows-gnu` toolchain is only the fallback for `stable`). The msvc build worked on the first attempt, so gnu was not tried for the application. `rust-toolchain.toml` records the msvc host in a comment; the channel itself has no triple so the Linux CI runner still works.
Other observation: `cargo install` of crates with C dependencies (`cargo-audit`, `cargo-deny`, the default `sea-orm-cli` with SQLite) fails to link with MSVC `link.exe` (exit 1120) because MSYS2 `gcc`/`cmake` on PATH compile the C parts. They were installed with `cargo +stable-x86_64-pc-windows-gnu install ...` from `%TEMP%` (outside the repo, so `rust-toolchain.toml` does not apply), and `sea-orm-cli` with `--no-default-features --features codegen,sqlx-postgres,runtime-tokio-rustls` (no SQLite).
Design-doc impact: none (environment detail, kept in README and `rust-toolchain.toml`).

## V2 — `loco new` wizard, template and Cargo pin (ws-A)
Status: Resolved with discrepancy
Evidence:
- `cargo install loco --version 1.3.1 --locked` -> `Installed package loco v1.3.1`; `loco --version` -> `loco 1.3.1`.
- Command (no prompts, nothing asked interactively):
  `loco new --path $env:TEMP\loco-gen-phase1 --name event_platform --db postgres --bg queue-postgres --assets none --os windows`
  Output: `Loco app generated successfully`, `database: You've selected postgres`, `workers: You've selected queue`.
- Source (installed crate `loco-1.3.1/src/wizard.rs`, `pub fn start`; upstream https://github.com/loco-rs/loco/blob/v1.3.1/loco-new/src/wizard.rs): when `--db`, `--bg` and `--assets` are all given, `start` returns `Selections { db, background, asset }` immediately, before the "What would you like to build?" template prompt. `Template::RestApi` itself is "chosen db + chosen bg + `AssetsOption::None`", so these flags produce exactly the "Rest API (with DB and user auth)" selections.
- The generator always writes into `<--path>/<--name>` and cannot target a non-empty directory, so the output was generated in a temp directory and copied into the repo root (`docs/` and `.agents/` untouched).
- Generated `Cargo.toml` (before pinning): `loco-rs = { version = "1.3", default-features = false }` under `[workspace.dependencies]`, `sea-orm = "2.0"`, `validator = "0.20"`, `edition = "2021"`, `ts-rs = "12"`.
- After pinning: `loco-rs = { version = "=1.3.1", default-features = false }`. `cargo tree -i loco-rs --depth 0` -> `loco-rs v1.3.1`; `Cargo.lock` resolves `sea-orm v2.0.4`, `tera v2.4.0` (used by loco-rs).
Conclusion: Passing all three of `--db postgres --bg queue-postgres --assets none` bypasses the wizard, so scaffolding is non-interactive and reproducible. Discrepancy against the plan: the generated manifest has the requirement `"1.3"`, not `"1.3.1"`; the exact pin `=1.3.1` was added by this workstream. Note for workstream C: loco-rs 1.3.1 uses `tera` 2.x, not 1.x, so the `tera` dependency for mail templates must be `2`.
Design-doc impact: section 0 (F-facts on scaffolding, if any) and 18.3 V2 status -> Resolved, with the note on the `"1.3"` requirement.

## V8 — `get_env` inside a YAML list element (ws-A)
Status: Resolved
Evidence: `config/production.yaml` has `allow_origins: ["<%= get_env(name="FRONTEND_ORIGIN") %>"]`. With `LOCO_ENV=production`, all required variables set to dummy values (`FRONTEND_ORIGIN=https://app.example.test`) and `PORT=5160`, `cargo run -- start` boots (`environment: production`, `listening on http://0.0.0.0:5160`). `OPTIONS /api/v1/auth/login` with `Origin: https://app.example.test` -> 200 with `Access-Control-Allow-Origin: https://app.example.test`, `Access-Control-Allow-Methods: GET,POST,PUT,PATCH,DELETE,OPTIONS`, `Access-Control-Allow-Headers: authorization,content-type,x-request-id`, `Access-Control-Max-Age: 600`.
Missing variable behaviour: with every required production variable unset, `LOCO_ENV=production cargo loco doctor` exits 1 with `environment variable \`HOST\` not found and no \`default\` was given` (Tera rendering error, first missing variable in file order).
Conclusion: Template rendering inside a list element works. A missing required variable stops the boot and names the variable.
Design-doc impact: 13.4 "Verify" first bullet -> Resolved.

## V9 — `secure_headers` together with CORS (ws-A)
Status: Resolved (re-check the login route once workstream B adds it)
Evidence:
- Development, `OPTIONS /_ping` with `Origin: http://localhost:3000`, `Access-Control-Request-Method: GET`: 200, `Access-Control-Allow-Origin: http://localhost:3000`, `Access-Control-Allow-Methods/Headers/Max-Age` as configured, plus the `github` preset headers: `Content-Security-Policy`, `Strict-Transport-Security: max-age=631138519`, `X-Content-Type-Options: nosniff`, `X-Frame-Options: sameorigin`, `X-XSS-Protection: 0`, `X-Request-ID`.
- `GET /_ping` with an Origin header: `Access-Control-Allow-Origin: http://localhost:3000`, `Access-Control-Expose-Headers: x-request-id,retry-after,location`, and the same secure headers.
- Production preflight: see V8 (CORS headers present).
Conclusion: Both middlewares are active together. Observed difference: in development, `OPTIONS /api/v1/auth/login` currently returns the 404 HTML fallback without CORS headers because the route does not exist yet (Loco's development fallback answers before CORS). The production config produced the CORS preflight response even for a missing route. Browser preflights to existing routes work in development, as the `/_ping` test shows; workstream B/integration should repeat the preflight on `/api/v1/auth/login`.
Design-doc impact: none; optional note under the middleware configuration that a key-present middleware needs `enable: true` (already stated in 13.4).

## Infrastructure decisions and deviations (ws-A)
- Docker Desktop on this host cannot bind-mount `C:\cmd-folder\...` ("path is not shared from the host"). `docker/postgres/init/01-create-databases.sql` from the plan was replaced by an inline Compose `configs:` entry (`content:`) mounted at `/docker-entrypoint-initdb.d/01-create-databases.sql`. Verified: `\l` lists `event_platform_development`, `event_platform_test`, `event_platform_test_queue`.
- Mailpit image pinned to `axllent/mailpit:v1.33.1` (latest release tag at the time; `docker pull` succeeded). `/api/v1/info` returned version `v1.33.1`.
- PostgreSQL 17.12 on host port 55432.
- `cargo loco doctor` reports `postgres queue: failed (relation "pg_loco_queue" does not exist)` until the first server boot creates the table; after one `start --server-and-worker` it is clean (SeaORM CLI, DB connection, queue, dependencies all ✅). The `sea-orm-cli` check needs the CLI installed.
- `config/test.yaml` sets `database.max_connections: 25`, `connect_timeout: 5000`, `acquire_timeout: 10000` (the starter's 500 ms connect timeout is too tight for 25-way concurrency tests).
- `cargo audit`: `libsqlite3-sys 0.37.0` (RUSTSEC-2026-0459) appears only as a `Cargo.lock` entry (optional sqlx-sqlite dependency); `cargo tree -i libsqlite3-sys` prints "nothing to print", so it is not compiled. It is ignored in `.cargo/audit.toml`. `unsafe-libyaml` (RUSTSEC-2024-0449, unmaintained notice) is transitive via loco-gen 1.3.1 and is reported as an allowed warning; it is listed in `deny.toml` `[advisories] ignore` with the reason.
- The generated `AGENTS.md` and `.claude/` are kept as generated. `AGENTS.md` suggests "fat model, slim controller"; the design (section 5) puts business logic in `services/`, which is the rule for this project.
