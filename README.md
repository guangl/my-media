# MyMedia

面向个人局域网的媒体库与 Apple 播放客户端。当前为 **M1 初始化**。服务状态、数据库探测、前台请求预留、同步事件发布和本地分页已有可验证的实现。建库向导、扫描采集、任务执行器、媒体传输与播放器仍待开发。

[功能范围](docs/功能决策.md) · [架构](docs/技术架构.md) · [M1–M8](docs/开发里程碑.md) · [性能评审](docs/架构评审.md)

## 本地启动

在仓库根目录使用 Rust stable、Node 24+ 和 Bun 1.4.5。首次构建 Web 后，Rust 同时提供管理页面和 RPC 接口。

```sh
(cd web && bun install --frozen-lockfile && bun run build)
cargo run --locked --manifest-path server/Cargo.toml -p mymedia
```

打开 http://127.0.0.1:8787 。默认仅监听回环地址，无密码。手动设置 MYMEDIA_BIND 时仅绑定可信局域网地址。MYMEDIA_WEB_DIR 默认指向工作目录下的 web/dist。开发时可另开终端在 web 运行 `bun run dev`，代理默认端口 8787。

可选环境变量 MYMEDIA_DATABASE_URL 接受 PostgreSQL 连接串。未配置时页面显示待配置。当前只执行 SELECT 1，不会自动迁移或写入媒体数据。GET /healthz 用于进程存活检查。数据库状态从 mymedia.v1.SystemService/GetStatus 获取。

使用 Xcode 27.2 在 macOS 执行 `cd apple && swift run MyMedia`。输入服务地址并检测连接。Swift 包共用 SwiftUI 入口，当前通过 URLSession 调用 Connect 一元 JSON 接口。M1 需补齐生成式 Swift 客户端、iOS 应用签名和真机联调。iOS 编译基线暂取 27.2，iPhone Air 验收版本见架构 006。SwiftData 分页原型仅在测试中运行。

## 验证

```sh
(cd web && bun run generate && bun run build && bun run lint && bun run test)
(cd server && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo test --locked --workspace)
(cd apple && swift test)
docker compose -f deploy/compose.yaml config --quiet
```

修改 contracts 后提交重新生成的 system.bin 和 TypeScript 文件。Rust 在构建时读取描述集。Apple 联调测试需设置 MYMEDIA_TEST_URL 和预期状态 MYMEDIA_EXPECT_DATABASE，后者默认 connected。

同步测试需安装 psycopg 3，并设置 MYMEDIA_TEST_DATABASE_URL 指向全新、名称以 mymedia_test 开头的隔离空库，再执行 `python3 tests/outbox.py`。该测试会创建 schema 并提交数据，每次使用新库。运行时不依赖 Python。事件序号由发布事务分配，后续消费者只读取已经发布的事件。

## 容器

`docker compose -f deploy/compose.yaml up --build` 构建单一镜像，宿主机默认只暴露回环端口。可用 MYMEDIA_HOST_IP 指定局域网地址。当前容器不挂载媒体目录，不操作现有 NAS 服务。CI 仅验证构建和测试，无发布步骤。
