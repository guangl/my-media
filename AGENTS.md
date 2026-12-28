# Repository Guidelines

Before building the server, run `git submodule update --init --recursive` to check out the pinned media libraries.

## Project Structure

MyMedia is a single Rust service, a React administration UI and one Apple app. V1 focuses on managing and playing local video. Music, novel and comic indexing remains available for development regression tests. Keep local search separate from external resource discovery. Subscriptions, automatic acquisition and upgrades belong to later releases. During the transition, ANI-RSS hands off completed files through the filesystem.

### Adding a module

- Extend the directory that owns the behavior. Give each new feature its own directory on each affected platform. Create directories when implementing the feature. Keep entry points focused on startup, routing and composition.
- Keep media-specific rules with their domain. For example, put album matching in `server/app/src/music/` and novel chapter parsing in `server/app/src/novels/`. Keep shared scanning, storage and scheduling independent of individual media formats. Model a work or chapter separately from its physical files so a replacement can preserve progress and history.
- Reuse the existing ingestion path for new file sources. Keep provider credentials, requests and response mapping inside the owning integration. Expose a small interface for callers and avoid circular dependencies.
- When adding or moving files, update callers, the README source map, affected build targets, CI path lists and coverage collection. Include tests with the change. Verify that the new paths are actually built, linted and measured.

### PostgreSQL data modeling

- Use typed columns for stable business attributes and state. Use child and junction tables with foreign keys, uniqueness constraints and indexes for repeated records and relationships. Preserve ordering and legitimate duplicates explicitly.
- Model values used for filtering, joins, ordering, scheduling, aggregation and integrity checks in the schema. Keep one authoritative representation. Use typed records for snapshots and recovery data. Keep unknown provider keys lossless using typed extension fields. Do not persist JSON or JSONB in tables, arrays or composite types, or serialize documents into text or binary columns. Return named columns and one row per child. Group rows and build nested results in Rust. Prefer ordinary SQL over ROW constructors, unnest and custom composite types for query results. Keep API serialization and deserialization in Rust. Avoid JSON types, functions and operators in application SQL, views and database functions. Only historical migrations may read or convert legacy JSON.
- Add versioned transactional migrations for existing databases. Backfill without changing user edits, playback state, leases, revisions or event history. Verify upgrades with populated fixtures, rollback and retry, and fresh installation. Preserve unknown keys and distinguish absent values, nulls and empty collections.
- Install new databases from `server/migrations/0038_initial.sql`. Keep the pre-baseline upgrade steps in `server/migrations/legacy/` frozen. Add future numbered migrations after the baseline and register them in `server/app/src/infrastructure/db/mod.rs`. When consolidating, preserve installed versions and compare the fresh schema with the upgraded schema.

### Rust

- Keep `server/app/src/main.rs` as the executable entry point. Put each top-level module in `server/app/src/<name>/mod.rs`. Declare it once in its parent. Use private sibling files for individual responsibilities and a nested directory with its own `mod.rs` when a submodule needs several files.
- Follow `metadata/` for provider validation, source access and refresh work, and `scanner/` for traversal, identification, probing and monitoring. Mirror source directories under `server/tests/app/` or `server/tests/crates/<crate>/`. Register each `tests.rs` from its owner with `#[cfg(test)]`, a relative `#[path]` and `mod tests;`. Independent services keep their tests under their own `tests/` directory.
- Keep HTTP routing in `http/`, ConnectRPC handlers in `rpc/` and shared runtime state in `system/`. Delegate business rules to feature modules. Use the narrowest visibility that callers need. Put reusable cross-crate logic in `server/crates/core/` and PostgreSQL migrations in `server/migrations/`.

### Web and Apple

- Web routes in `web/src/routes/` register pages, validate URL parameters and connect navigation to components. Put pages, components, hooks and helpers under `web/src/features/<name>/`, following `catalog/`, `overview/`, `setup/` and `tasks/`. Use `web/src/api/client.ts` for the shared client and `web/src/style.css` for shared styles. The server serves `web/dist/`.
- Keep Apple app composition in `apple/Sources/MyMedia/MyMediaApp.swift`. Group views, models and service clients by feature in `apple/Sources/MyMediaKit/<Feature>/`, following `Library/`, `Playback/`, `Status/` and `Tasks/`. Keep native player bindings in `apple/Sources/PlayerBridge/`. Check SwiftPM and the iPhone target when changing source membership.
- Shared Protobuf definitions live in `contracts/`. Deployment configuration lives in `deploy/` and architecture decisions in `docs/`.

## Imports

- In hand-written Rust, TypeScript and Swift, keep imports together at the top of each file after file documentation, required directives and inner attributes. Keep conditional imports in that section with their guards. Each file declares its own dependencies, including test files.
- In Rust, put `use` and `pub use` before module declarations and implementation code. Import symbols explicitly from their defining modules or public entry points. Avoid glob imports such as `use crate::*;` and `use super::*;`, function-local imports and forwarding unrelated dependencies through the crate root.
- In TypeScript, use named imports and `import type` for type-only dependencies. Preserve the order of side-effect imports such as CSS. In Swift, keep platform guards around the relevant framework imports.
- During review, check import placement and explicit names even when formatters pass. Apply these rules to hand-written code and regenerate generated files from their sources.

## Build and Run Locally

Use stable Rust, Node 24+, and Bun 1.4.5. Run these commands from the repository root to prepare a sample media directory, build the UI, and start the service.

```sh
mkdir -p deploy/media/movies
(cd web && bun install --frozen-lockfile && bun run build)
MYMEDIA_MEDIA_ROOT="$(cd deploy/media && pwd -P)" cargo run --locked --manifest-path server/Cargo.toml -p mymedia
```

Open `http://127.0.0.1:8787/setup` and initialize a dedicated empty PostgreSQL database. Keep the unauthenticated service on loopback. On macOS, launch the client with `(cd apple && swift run MyMedia)`.

## Coding Style and Generated Files

Use four spaces and `snake_case` functions in Rust. Use two spaces and `camelCase` functions in TypeScript and Swift. Name React components and Swift types in `PascalCase`.

After editing Protobuf definitions, run `(cd web && bun run generate)` and follow the Swift generation steps in [README.md](README.md). Commit the generated clients and `contracts/system.bin` together. The Rust build reads this descriptor.

## Testing Guidelines

- In `server/`, run `cargo fmt --all --check`, `cargo clippy --locked --workspace --all-targets -- -D warnings`, and `cargo test --locked --workspace`. Give Rust tests descriptive names like `preserves_interactive_capacity`.
- In `web/`, run `bun run lint` for Oxlint and Oxfmt, then `bun run test` for Vitest. Mirror `src/` under `web/tests/` for `*.test.ts` files. Keep browser fixtures there too.
- In `apple/`, run `swift test --disable-automatic-resolution`. Add Swift Testing `@Test` cases under `Tests/MyMediaKitTests/`.

Keep cross-platform and deployment checks in the repository root’s `tests/` directory. For migration tests, install psycopg 3 and point `MYMEDIA_TEST_DATABASE_URL` at a fresh, disposable database named with the `mymedia_test` prefix. From the root, run `python3 tests/outbox.py` followed by `python3 tests/m1.py` against that same database.

## Commits and Pull Requests

Follow the short, imperative subjects in Git history, such as “Initialize MyMedia repository”. Describe the change, link related issues, and report checks run. Include screenshots for visible UI changes and flag migration or API changes.
