# 第三方组件与素材

[Apache-2.0](LICENSE) 适用于 MyMedia 原创代码。其他项目的源代码、二进制、图标、字体和媒体素材仍受各自许可约束。以下列出核对入口，不能代替具体发行包的依赖清单或许可证文本。

| 范围 | 核对入口 |
| --- | --- |
| Rust 服务 | [Cargo.lock](server/Cargo.lock) 锁定版本，在 server 目录用 `cargo metadata --locked --format-version 1` 查看各包声明 |
| Web 管理页 | [package.json](web/package.json) 与 [bun.lock](web/bun.lock)，包括 React、Mantine 和 Lucide |
| Apple 客户端 | [Package.resolved](apple/Package.resolved)、[MPVKit](https://github.com/mpvkit/MPVKit)、[Connect Swift](https://github.com/connectrpc/connect-swift) 和 [SwiftProtobuf](https://github.com/apple/swift-protobuf) |
| 容器和原盘工具 | [Dockerfile](deploy/Dockerfile) 与[构建脚本](server/disc/build.sh)，包括 FFmpeg、DVD 和 Blu-ray 组件、whisper.cpp 与字体 |
| 设计原型 | [Lucide 图标许可](docs/macOS-V3/Lucide-LICENSE.txt)；外部海报、剧照及示例媒体的权利归各自权利人 |

Mac DMG 不随附 libmpv。iPhone 构建使用 MPVKit，实际链接的组件取决于构建配置。再分发前请按具体产物核对许可证、署名、对应源代码及其他分发要求。提交测试样例时请使用自行生成或有权再分发的文件。
