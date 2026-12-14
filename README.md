# MyMedia

MyMedia 的目标是在家庭局域网内替代 Emby Server 和 Infuse。NAS 负责建库、识别和同步，浏览器负责管理，Mac 和 iPhone 负责浏览与播放。典型使用流程是新番下载完成后自动入库，在 Mac 上看半集，随后在 iPhone 上从同一位置继续。

**当前进度为 M1。** 本机已能配置 PostgreSQL、创建多目录媒体库、只读统计视频、订阅任务和处理扫描失败。尚未识别作品、抓取元数据或播放视频。首次可用的播放与续播安排在 M3。

## 首版范围

- **单人使用**。在可信局域网内手动填写服务器地址，无账号和配对流程。首版只验收 MacBook Air（M4，24 GB）和 iPhone Air，界面使用简体中文。暂缓 iPad、Apple TV、公网访问和 iCloud。
- **独立建库**。支持电影、电视剧、番剧和纪录片。重新扫描指定目录，不迁移 Emby 的条目、收藏和观看历史。结构化资料存入 PostgreSQL，图片集中放在应用数据目录，视频旁不新增 NFO 或海报。重新扫描无法找回个人记录。
- **入库与追番**。将 collect-metadata 的能力重写为服务端内置模块。ANI-RSS 继续负责订阅和下载通知，qBittorrent 负责下载，Sublarr 用于字幕补全。MyMedia 判断实际入库、缺集和可播放状态。日常运行不依赖独立脚本。
- **播放与同步**。优先原文件直放，必要时只换封装或转换音轨，服务端不转码视频。同一剪辑的不同画质共用进度，不同剪辑各自记录。离线可浏览缓存资料，只能播放已下载内容，回到局域网后由 NAS 合并记录。

## 架构与开发顺序

| 目录 | 设计与职责 |
|---|---|
| [server](server) | Rust、Tokio、Diesel 和 diesel-async。复用 Mac mini 上的 PostgreSQL，持久化任务与变更事件。计划使用 Tantivy 搜索、libvips 处理图片 |
| [contracts](contracts) | ConnectRPC 与 Protobuf 统一三端接口，任务进度使用服务端流 |
| [web](web) | Bun、TypeScript、React、Mantine、TanStack Router 和 Query。只提供管理后台 |
| [apple](apple) | SwiftUI 原生客户端。计划使用 SwiftData 做本地缓存，libmpv 负责播放 |
| [deploy](deploy) | NAS Docker 部署，Prometheus 与 Grafana 监控。Redis 为可选缓存，默认关闭 |

| 阶段 | 验收目标 |
|---|---|
| M1 · 开发中 | 从空库完成部署、配置、建库和扫描，服务中断后能恢复任务 |
| M2 | 自动增量入库、识别与刮削，支持人工纠错及目录离线保护 |
| M3 | 在两台目标设备上播放同一集并跨设备续播 |
| M4 | 海报墙、搜索、追番、缺集检查、电影合集和自定义片单 |
| M5 | 验证高规格音画、字幕、跳过片头片尾、书签与截图 |
| M6 | 离线下载、缓存浏览、重连同步和冲突处理 |
| M7 | 文件整理、完整性检查与经确认的清理 |
| M8 | 运行诊断、版本检查、性能回归与首版验收 |

详见 [58 项功能决策](docs/功能决策.md)、[技术架构](docs/技术架构.md)、[性能评审](docs/架构评审.md)、[分阶段验收清单](docs/开发里程碑.md)和 [M1 验证记录](docs/M1进展.md)。

## 在本机试用

准备 PostgreSQL 专用空库及有建表权限的角色。使用 Rust stable、Node 24+、Bun 1.4.5，在仓库根目录执行以下命令。示例仅访问新建的测试目录。

```sh
mkdir -p deploy/media/movies
(cd web && bun install --frozen-lockfile && bun run build)
MYMEDIA_MEDIA_ROOT="$(cd deploy/media && pwd -P)" cargo run --locked --manifest-path server/Cargo.toml -p mymedia
```

1. 打开 http://127.0.0.1:8787/setup ，填写 PostgreSQL 连接信息。测试连接只读取版本信息。选择“初始化专用库”后才执行迁移并保存配置。已有配置由服务端管理。
2. 选择媒体类型、名称和语言，填写服务端看到的绝对路径，例如页面所示媒体根目录下的 movies 子目录。每行一个路径，禁止越界、符号链接及同库嵌套目录。
3. 选择“创建并扫描”。在 /tasks 查看任务，点击库名进入详情。中断后按原任务 ID 重新计数，暂停、继续、取消与失败重试都通过服务端处理。任务页展示最近 100 条。
4. 在 Mac 上使用 Xcode 27.2，执行 `cd apple && swift run MyMedia`，输入服务地址。客户端会记住地址并订阅最近扫描状态。

| 环境变量 | 作用 |
|---|---|
| MYMEDIA_BIND | 默认 127.0.0.1:8787。无密码访问，仅在可信局域网使用 |
| MYMEDIA_WEB_DIR | 默认 web/dist，禁止覆盖数据目录 |
| MYMEDIA_DATA_DIR | 默认 data，保存 database.conf、cache、metadata、images |
| MYMEDIA_DATABASE_URL | 可选 PostgreSQL 连接串，优先于 database.conf。建议使用专用数据库和角色 |
| MYMEDIA_SCAN_RETRIES | 扫描读取失败或超时后的自动重试上限，默认 3，范围 0–10，0 关闭 |
| MYMEDIA_SCAN_RETRY_SECONDS | 首次重试等待秒数，默认 10，范围 1–3600，随后逐次翻倍，上限 3600 秒 |
| MYMEDIA_MEDIA_ROOT | 服务端允许访问的媒体根目录，默认 /media |

服务连接已有 v2 专用库时会自动升级到 v3。空库和仅有发件箱的 v1 库仍需向导确认。自动重试沿用原任务 ID，默认至少等待 10、20、40 秒，实际执行还受调度轮询和其他任务影响。在等待期间可以暂停或取消，次数用尽后可手动重试。恢复时重新统计整个库。长时间离线后持续探测目录仍待实现。

向导通过 HTTP 提交配置，连接 PostgreSQL 时使用明文局域网传输。服务端将连接串保存在权限 0600 的文件中。限制数据目录的访问，避免将其纳入静态资源或版本库。若需更换连接，可在重启时显式指定 MYMEDIA_DATABASE_URL。缓存上限目前只保存设置。Redis 未启用。

## 构建与验证

```sh
(cd web && bun run generate && bun run build && bun run lint && bun run test)
(cd server && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo build --locked && cargo test --locked --workspace)
(cd apple && DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift test --disable-automatic-resolution)
docker-compose -f deploy/compose.yaml config --quiet
```

修改 contracts 下的 proto 后，除了在 web 执行 generate，还需生成 Swift 客户端。Rust 构建会读取 system.bin。三端生成结果随仓库提交。

```sh
(cd apple && swift build --product protoc-gen-connect-swift && swift build --product protoc-gen-swift)
(cd contracts && PATH="$PWD/../apple/.build/debug:$PATH" ../web/node_modules/.bin/buf generate --template buf.swift.gen.yaml)
```

集成测试需安装 psycopg 3。将 MYMEDIA_TEST_DATABASE_URL 设为含主机、端口、用户和数据库名的完整 PostgreSQL URL，必须使用名为 mymedia_test 开头的全新隔离库。先执行 `python3 tests/outbox.py`，再执行 `python3 tests/m1.py` 验证升级。只运行后者可验证空库初始化。测试会写入数据库，每次准备新库，禁止指向正式数据。服务运行无需 Python。

设置 MYMEDIA_TEST_URL 和 MYMEDIA_TEST_TASK 为运行中的测试服务地址和真实任务 ID 后执行 swift test，可核对状态、单条任务与服务端流。GET /healthz 返回进程存活状态，GET /metrics 提供 Prometheus 文本指标。

## 容器

将 MYMEDIA_MEDIA_PATH 设为已有媒体目录的绝对路径，默认使用 deploy/media。执行 `docker-compose -f deploy/compose.yaml up --build`。宿主机端口默认绑定回环地址，可用 MYMEDIA_HOST_IP 指定可信局域网地址。容器中使用 /media 下的路径。媒体卷只读，应用数据使用独立命名卷。容器以 UID 65532 运行，需有目录读取权限。数据库由外部提供。CI 只验证，不发布镜像。
