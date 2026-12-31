# 片屿主服务的订阅与下载流程

这个 Rust 包由片屿主服务直接链接。主服务独占 PostgreSQL 调度锁和下载会话。[查询](src/discovery.rs)调用无状态订阅服务，[下载与通知](src/gateways.rs)经内网集成服务执行。单独的 Cargo 工作区用于测试和离线迁移。生产构建没有独立调度程序或订阅 RPC 端口。

- [主服务入口](../app/src/subscriptions/host/mod.rs)负责调度线程、生命周期、元数据准备、媒体库查询和通知扫描器。
- [状态控制器](src/state.rs)校验旧数据，在[主服务存储](../app/src/subscriptions/host/store/mod.rs)完成 PostgreSQL 事务后发布新快照。订阅、个人 RSS、在途下载、重试和历史都由主服务持久化。[命令](src/commands.rs)处理订阅变更。[番剧](src/anime.rs)管理周历缓存、刷新时间和自动续订。
- [服务调用](src/gateways.rs)选择本轮可用的元数据和翻译能力，验证服务地址，附加令牌并处理 RPC 响应。
- [调度](src/scheduler.rs)判断缺集、暂停、库存和并发名额，向[订阅模块](../subscriptions/src/lib.rs)查询候选。[下载管理](src/downloads.rs)提交任务，[恢复](src/recovery.rs)负责换源、备用任务和重启对账。
- [交付](src/delivery.rs)核实下载来源和授权目录，[清理](src/quality/cleanup.rs)判断文件归属。[整理核心库](../organizer/core/src/disk/delivery.rs)执行暂存、发布、升级替换、回滚和清理。主服务保存回执后通知扫描器。
- [回执索引](src/state.rs)按已提交的状态版本延迟构建。扫描与自动整理直接核对相对路径、文件号、大小和修改时间。写入尚未完成时保留对应版本的待整理记录，下轮核实后再决定是否移动。

## 部署与迁移

升级前停止旧调度器，备份并挂载完整状态目录，按[影视订阅](../../docs/影视订阅.md#启用和迁移)更新主服务配置。

[请求入口](../app/src/subscriptions/mod.rs)把同步工作交给阻塞线程池。状态快照和普通命令分别最多并发 4 和 8 个，等候名额超过 50 毫秒返回 503。请求超时后已开始的操作仍可完成，重试前先确认状态。下载器探测在后台执行，每轮结束后等待 10 秒。状态查询直接返回最近一次结果，首次探测完成前为 null。

从 ANI-RSS 迁移时先停止主服务，确认数据库已升级到 v41，并使用主服务的数据库配置。在本目录运行 `cargo run --locked --example cutover -- PATH` 预检。核对备份和目录映射后加 `--apply` 停用旧服务并写入 PostgreSQL，完成后启动片屿。

## 验证

先在主仓库初始化子模块并构建 `server/metadata`，再从本目录执行 `bash ci/coverage.sh`。测试包含主服务获取流程、查询库、独立查询接口、[旧协议测试夹具](tests/unit/compat.rs)、迁移和模拟下载交付。两侧共用一份场景清单和完整的行、函数、分支覆盖率检查。
