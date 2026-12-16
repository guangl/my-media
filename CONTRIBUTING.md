# 参与 MyMedia

欢迎用中文或英文提交改进。第一次参与可以从补充设备兼容性、复现问题、修正文档或增加回归测试开始。请遵守[行为准则](CODE_OF_CONDUCT.md)。

## 提交之前

1. 搜索[已有问题](https://github.com/guangl/my-media/issues)。使用问题请先看[排查指南](SUPPORT.md)，安全问题请走[私密通道](SECURITY.md)。
2. 涉及数据迁移、公共 API 或新增媒体类型时，建议先在 Issue 中说明场景和兼容性影响。首版范围见[功能决策](docs/功能决策.md)。
3. Fork 仓库，从最新 main 创建主题分支。按 [README](README.md#在本机试用)启动。开发和测试只使用自己有权分享的合成样例及隔离数据库。

## 修改与验证

按功能放置文件，保持启动入口精简。先读 [AGENTS.md](AGENTS.md)。修改 contracts 后依照 [生成说明](README.md#构建与验证)更新描述符和客户端，一起提交。选择受影响的检查，在仓库根目录执行。

```sh
(cd server && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo test --locked --workspace)
(cd web && bun install --frozen-lockfile && bun run lint && bun run test && bun run build)
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
(cd apple && swiftlint lint --strict && xcrun swift test --disable-automatic-resolution)
```

Apple 改动还需运行 [Swift 格式检查和 iPhone 构建](README.md#构建与验证)。数据库测试必须使用全新的 mymedia_test 前缀空库。Rust、Web、Apple 的行覆盖率各自至少 90%。网站可用 `python3 -m http.server 8000 --bind 127.0.0.1 --directory site` 预览。

## 发起 Pull Request

- 每个 PR 聚焦一个改动。提交标题使用简短动词短语，例如 `Preserve playback progress after a file move`。
- 填写问题、修复方法和实际运行的检查。界面变更加截图，说明系统和设备。迁移与 API 改动说明兼容性、备份和回退步骤。
- 检查差异，移除个人媒体、凭据、地址、播放令牌、日志及构建产物。确认有权按 [Apache-2.0](LICENSE) 贡献代码，新增依赖请补充[第三方说明](THIRD_PARTY.md)。
- 根据评审意见更新同一分支。发布由维护者在验证通过后单独执行。
