# MyMedia

Before building the server, run `git submodule update --init --recursive` to check out the pinned media libraries.

[简体中文](README.md) · [Releases](https://github.com/guangl/my-media/releases) · [Changelog](CHANGELOG.md) · [Contributing](CONTRIBUTING.md)

MyMedia is a self-hosted video library for one person on a trusted home network. Index movies and series on a NAS, fix matches in the web admin, and resume playback on Mac or iPhone. The current interface is in Simplified Chinese.

**Keep the server private.** There is no login or pairing. Use loopback for development. HTTPS alone does not control access. See [Security](SECURITY.md).

Use [Git submodules and Cargo path dependencies](docs/服务间通信.md#外部-rust-项目) to reuse individual libraries. See the [Cargo manifest](tests/fixtures/rust_modules/Cargo.toml) and [Rust example](tests/fixtures/rust_modules/src/main.rs).

## Run locally

Prepare an empty, dedicated PostgreSQL database, FFmpeg with ffprobe, stable Rust, Node 24+ and Bun 1.4.5. From the repository root run

```sh
mkdir -p deploy/media/movies
(cd web && bun install --frozen-lockfile && bun run build)
MYMEDIA_MEDIA_ROOT="$(cd deploy/media && pwd -P)" cargo run --locked --manifest-path server/Cargo.toml -p mymedia
```

Open [setup](http://127.0.0.1:8787/setup), initialize the database and add the movies directory. For containers see [Compose](deploy/compose.yaml). The database runs separately. Back up PostgreSQL and the application data directory before upgrading.

On macOS with Xcode 27.2, run `cd apple && DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift run MyMedia`. The [iPhone project](apple/Phone) requires your own signing team. Connect using a trusted server URL such as `https://media.example.com`. Omitting the scheme selects HTTP. The server can remux video or convert audio. It does not transcode video.

## Browsing on Mac and iPhone

Once you’ve watched every episode, opening the series from its poster or 最近入库 (Recently Added) selects the first playable regular episode and keeps your watch history. For an unfinished series, Recently Added opens the episode shown on the card. Episode search results always open the episode you selected.

On iPhone, tap 查看全部 (View All) beside 继续观看 (Continue Watching) for wide cards, one per row in portrait. The home carousel slides the current and next cards to the left together, including when it loops back to the first card.

## Community

[Get help](SUPPORT.md) · [Report a bug](https://github.com/guangl/my-media/issues/new/choose) · [Code of conduct](CODE_OF_CONDUCT.md)

Original project code is licensed under [Apache-2.0](LICENSE). See [third-party notices](THIRD_PARTY.md) for other components.
