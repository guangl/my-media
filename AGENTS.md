# Repository Guidelines

## Project Structure

- `server/app/src/` contains the Rust service, database access, scan jobs, and metrics. Shared logic lives in `server/crates/core/` and PostgreSQL migrations in `server/migrations/`.
- `web/src/` contains the React and TypeScript UI. Add pages under `routes/` and shared styles in `style.css`. The server serves built assets from `web/dist/`.
- `apple/Sources/` holds the Swift client and shared library. `contracts/` defines the Protobuf API shared by all three targets.
- `deploy/` contains Docker configuration. See `docs/` for architecture and milestone decisions.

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
- In `web/`, run `bun run lint` for Oxlint and Oxfmt, then `bun run test` for Vitest. Colocate tests as `*.test.ts`.
- In `apple/`, run `swift test --disable-automatic-resolution`. Add Swift Testing `@Test` cases under `Tests/MyMediaKitTests/`.

For migration tests, install psycopg 3 and point `MYMEDIA_TEST_DATABASE_URL` at a fresh, disposable database named with the `mymedia_test` prefix. From the root, run `python3 tests/outbox.py` followed by `python3 tests/m1.py` against that same database.

## Commits and Pull Requests

Follow the short, imperative subjects in Git history, such as “Initialize MyMedia repository”. Describe the change, link related issues, and report checks run. Include screenshots for visible UI changes and flag migration or API changes.
