# 发布清单

1. 从干净的 main 核对最新 Verify。同步 Rust workspace、Web 和 Apple 版本，将 CHANGELOG 未发布内容整理到对应版本，检查升级说明、第三方声明和回退路径。
2. 以 v0.1.0 为例，执行 `python3 deploy/release.py v0.1.0` 和 `python3 deploy/release-metadata.py v0.1.0 "$(git rev-parse HEAD)"`。核对目标提交和远端已有标签。已发布的版本使用新版本号修复。
3. 对目标提交创建带注释的版本标签（正式版或 `v1.0.0-rc.1` 格式的候选版）并推送。在 Actions → Verify → Run workflow 选择该标签并勾选 publish。可用 `gh workflow run ci.yml --ref v0.1.0 -f publish=true`。仅推送标签不会发布。
4. 核对所有检查、覆盖率和发布任务。确认 GitHub Release 已公开、候选版标记为预发布，DMG 和镜像归档的 SHA-256 摘要齐全、GHCR 版本镜像的 revision 与标签提交相同。不要用本机重建的包替换 CI 已验证的产物。
5. 中途失败先核对草稿、镜像和日志，避免重复创建。发布不会更新 NAS 或安装手机应用。升级及回退参见[服务端管理](../docs/服务端管理.md)。
