# MyMedia

面向个人局域网的媒体库和原生 Apple 客户端。当前处于 **M1 开发中**，可在独立测试库中完成配置、建库、只读扫描与任务订阅。扫描统计视频文件数量。作品识别、元数据采集与播放尚未接入。

[功能范围](docs/功能决策.md) · [技术架构](docs/技术架构.md) · [M1–M8](docs/开发里程碑.md) · [M1 验证记录](docs/M1进展.md)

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
| MYMEDIA_MEDIA_ROOT | 服务端允许访问的媒体根目录，默认 /media |

向导通过 HTTP 提交配置，连接 PostgreSQL 时使用明文局域网传输。服务端将连接串保存在权限 0600 的文件中。限制数据目录的访问，避免将其纳入静态资源或版本库。若需更换连接，可在重启时显式指定 MYMEDIA_DATABASE_URL。缓存上限目前只保存设置。Redis 未启用。

## 构建与验证

```sh
(cd web && bun run generate && bun run build && bun run lint && bun run test)
(cd server && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo build --locked && cargo test --locked --workspace)
(cd apple && swift test --disable-automatic-resolution)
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
