# 第三方组件与来源

本项目原创代码采用 [Apache License 2.0](LICENSE)，署名见 [NOTICE](NOTICE)。[Cargo.lock](Cargo.lock) 记录 Rust 依赖的确切版本。在仓库根目录运行以下命令查看各包的许可声明和许可文件位置。

```sh
cargo metadata --locked --format-version 1 | jq -r '.packages[] | [.name, .version, .license, .license_file] | @tsv'
```

[容器](Dockerfile)包含 FFmpeg、Tesseract 和简体中文识别数据。分发时请核对所用发行版的软件包与许可文件。下载器和外部索引由用户另行接入。[番剧名称对照表](src/titles.json)用于标题回退，外部目录信息、媒体和字幕的权利仍归各自权利人。

依赖清单不包含全部系统组件。再分发前请按目标平台和实际构建产物核对许可证、署名及对应源码要求。
