# 片屿主服务的订阅与下载流程

这个 Rust 包由主仓库维护，主服务直接链接。单独的 Cargo 工作区保留原有的兼容程序和集成测试。主服务构建关闭 `compat`，不会启动其他 RPC 端口或调度线程。

- [主服务入口](../app/src/subscriptions/host/mod.rs)负责调度线程、生命周期、元数据准备、媒体库查询和通知扫描器。
- [状态存储](src/state.rs)独占原状态文件和锁，原子替换后才发布新快照。[命令](src/commands.rs)处理订阅变更。[番剧](src/anime.rs)管理周历缓存、刷新时间和自动续订。
- [服务调用](src/gateways.rs)选择本轮可用的元数据和翻译能力，验证服务地址，附加令牌并处理 RPC 响应。
- [调度](src/scheduler.rs)判断缺集、暂停、库存和并发名额，向[订阅模块](../subscriptions/src/lib.rs)查询候选。[下载管理](src/downloads.rs)提交任务，[恢复](src/recovery.rs)负责换源、备用任务和重启对账。
- [交付](src/delivery.rs)核实源文件并调用整理核心库，保存回执后再通知扫描器。[清理](src/quality/cleanup.rs)核实归属。

## 兼容部署

已配置远程调度器的实例可继续使用该实例。旧的有状态命令行程序、预览和 RPC 位于 [compat.rs](src/compat.rs)。在本目录执行 `cargo build --locked --bin mymedia-subscriptions` 可构建该程序。沿用旧版的 `STATE`、`TOKEN`、下载器及目录配置。迁移时停旧实例，备份状态目录并保持原有挂载路径，避免同时调度。详见[影视订阅](../../docs/影视订阅.md#启用和迁移)。

## 验证

先在主仓库初始化子模块并构建 `server/metadata`，再从本目录执行 `bash ci/coverage.sh`。测试包含主服务获取流程、查询库、独立查询接口、兼容程序、迁移和模拟下载交付。两侧共用一份场景清单和完整的行、函数、分支覆盖率检查。
