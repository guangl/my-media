# MyMedia

[![Verify](https://github.com/guangl/my-media/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/guangl/my-media/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/guangl/my-media)](https://github.com/guangl/my-media/releases)
[![Apache 2.0](https://img.shields.io/badge/license-Apache--2.0-2767bc)](LICENSE)

**在自托管媒体库整理电影和剧集，在 Mac 和 iPhone 之间接着看。** MyMedia 是为单人家庭媒体库设计的自托管应用。Rust 服务负责索引和同步，Web 管理页负责建库和纠错，SwiftUI 客户端负责浏览、播放和离线下载。

[项目主页](https://guangl.github.io/my-media/) · [快速开始](#在本机试用) · [容器部署](#容器) · [版本记录](CHANGELOG.md) · [使用帮助](SUPPORT.md) · [参与贡献](CONTRIBUTING.md) · [English](README.en.md)

> [!WARNING]
> 服务端没有登录或配对验证。请保持默认回环绑定，或限制在可信局域网内。HTTPS 可以加密传输，不能替代访问控制。详见[安全政策](SECURITY.md)。

## 独立媒体工具

| 应用 | 本地命令与 ConnectRPC 能力 | 默认端口 |
| --- | --- | --- |
| [mymedia-subtitles](server/subtitles/README.md) · [手册](https://guangl.github.io/mymedia-subtitles/) | [按影片指纹查找候选字幕和渲染 SRT](server/subtitles/src/rpc.rs)，命令行支持校验、平移与 PCM 样本校时 | 8791 |
| [mymedia-organizer](server/organizer/README.md) · [手册](https://guangl.github.io/mymedia-organizer/) | 模板改名、移动、复制、硬链接与版本建议 | 8792 |
| [mymedia-inspector](server/inspector/README.md) · [手册](https://guangl.github.io/mymedia-inspector/) | FFprobe 轨道和 HDR 报告，命令行可直接探测文件 | 8793 |

各服务包含 Cargo 工作区、Dockerfile、Protobuf 契约和测试。订阅查询服务可单独构建。主服务通过内网子服务访问外部来源，负责[字幕翻译和导出](server/app/src/subtitles/process/resolve.rs)。七个服务的接口、数据边界与升级步骤见[服务间通信](docs/服务间通信.md)。[主服务](server/acquisition/README.md)管理订阅、下载、换源和交付，调用[无状态订阅模块](server/subscriptions/README.md)查询作品和匹配资源。[重试次数和字幕输出配置](docs/服务间通信.md#独立调用与重试)可按需开启。三个应用各自执行 `bash ci/verify.sh`，独立检查行、函数、分支和登记场景的 100% 门槛。

其他 Rust 项目可以用 [Git 子模块和 Cargo 路径依赖](docs/服务间通信.md#外部-rust-项目)按需接入六个仓库的八个库。参见[依赖清单](tests/fixtures/rust_modules/Cargo.toml)和[调用示例](tests/fixtures/rust_modules/src/main.rs)。

## 从哪里开始

| 我想… | 从这里开始 |
| --- | --- |
| 在电脑上试用 | 准备一个空的 PostgreSQL 数据库，按[本机试用](#在本机试用)构建 Web 和服务端 |
| 部署服务 | 阅读[部署配置](deploy/compose.yaml)和[服务端管理](docs/服务端管理.md)，为影片目录授予读写权限 |
| 在 Mac 或 iPhone 上播放 | 查看[发布包](https://github.com/guangl/my-media/releases)和[播放说明](#播放与续播)。iPhone 需自行签名 |
| 反馈问题 | [排查常见问题](SUPPORT.md)或[提交报告](https://github.com/guangl/my-media/issues/new/choose) |
| 了解开发计划 | 查看 [v1.1.0 影视自动化与小说订阅](docs/v1.1.0里程碑.md)、[v1.1.0 验收记录](docs/v1.1.0验收.md)、[首版里程碑](docs/开发里程碑.md)及[功能决策](docs/功能决策.md) |

通过浏览器配置、扫描和纠错，在「我的」里[管理观看进度、记录、书签、收藏和片单](docs/服务端管理.md#管理观看记录和片单)。用 Mac 或 iPhone 选择影片和版本并播放。参见[部署和管理](docs/服务端管理.md)。

同一根目录下移动文件时，扫描器以设备、inode、大小、修改时间唯一匹配消失的旧路径，保留条目 ID 和手动修订。拷贝、跨根目录或硬链接歧义不自动归并。更新记录和单版本续播位置随同一事务提交。

## 首版范围

- **单人使用**。在可信局域网内手动填写服务器地址，无账号和配对流程。首版支持 Mac 和 iPhone，界面使用简体中文。暂缓 iPad、Apple TV、公网访问和 iCloud。
- **独立建库**。开放电影、电视剧、番剧和纪录片四类媒体库。重新扫描指定目录，不迁移 Emby 的条目、收藏和观看历史。结构化资料存入 PostgreSQL，图片集中放在应用数据目录，视频旁不新增 NFO 或海报。重新扫描无法找回个人记录。
- **入库与订阅**。片屿从目录接收视频。主服务可直接编排订阅，兼容原有独立服务，供 [Web](web/src/features/subscriptions) 和 [Apple](apple/Sources/MyMediaKit/Subscriptions) 共用，支持番剧日历、电影和按季追剧。电影可按片名、导演或演员订阅，电视剧也可按演员订阅。连接方式、资源来源与旧订阅迁移见[影视订阅](docs/影视订阅.md)。整理顺序、语言和就绪判定见[从订阅到播放](docs/订阅到播放.md)。启用后，能访问片屿的用户都能管理订阅，请仅在可信网络使用。
- **播放与同步**。优先原文件直放，必要时换封装、转换音轨或准备兼容副本。同一剪辑的不同画质共用进度，不同剪辑各自记录。离线可浏览缓存资料，只能播放已下载内容，回到局域网后由服务端合并记录。
- **[在线小说订阅](docs/小说订阅.md)**。v1.1.0 支持在线目录、TXT 和 RSS / Atom，自动补章与追更。Web 可导出 TXT，Mac 和 iPhone 可下载到本机离线读。

### 音乐、漫画和小说

本地音乐、漫画和小说功能默认关闭。在主服务设置 `MYMEDIA_NON_VIDEO=1` 后重启。使用 [Compose](deploy/compose.yaml) 时设置同名变量并重新创建主服务容器。在 Web「媒体库 → 添加媒体库」选择音乐、漫画或小说，选取目录并创建。扫描完成后，可在 Web、Mac 或 iPhone 上打开同一个库，选择文件，从头开始或点目录中的曲目、页面或章节。三种库仅使用本地识别。

| 类型 | 文件与操作 |
| --- | --- |
| 音乐 | 扫描 FLAC、WAV、AIFF、ALAC、APE、DSF、DFF、MP3、M4A、AAC、Ogg 和 Opus。同名单文件 CUE 提供分轨。支持跳转、循环和跨文件播放。Web 勾选多个文件后点「播放所选」。Apple 点「从此文件开始连播」，从当前文件按已加载列表的顺序播放，排到末尾后再播放前面的文件。队列上限为 100 个文件。 |
| 漫画 | CBZ 中的 JPEG、PNG、WebP 和 AVIF 按文件名自然排序。可用方向键或左右滑动翻页、输入页码、切换阅读方向、适宽和缩放。每页最多 32 MiB。 |
| 小说 | TXT 支持按中文标题分卷分章，无标题时按全文读取，上限 64 MiB。EPUB 按书脊顺序提取 XHTML 纯文本，每章最多 4 MiB。图片章节或无法解析的格式会提示错误。支持搜索目录、字号、行距和阅读主题。 |

在另一台设备连接同一个片屿服务，打开同一条目，选择「继续收听」或「继续阅读」。音乐记录曲目和文件内的毫秒位置，漫画记录页码，小说记录章节和章内比例。不同字号和屏幕尺寸会影响文字排版。已打开的播放器不会自动跳转到其他设备的位置。若提示进度冲突，请重新打开条目读取最新记录。Apple 详情也可点「刷新进度」。

进度按条目在服务端共享。当前没有用户账号，同一服务器的使用者共用一份记录，请仅在可信网络使用。临时断网时，Apple 保存待同步的进度并在连接恢复后重试。Web 会在阅读器或播放器恢复联网、重新获得焦点或下次打开条目时检查版本。旧浏览器中已有的进度可在服务端没有记录时继续使用。字号、配色和阅读方向等偏好留在本机。关闭开关后仍可扫描、查看目录，建库、播放、阅读和进度接口关闭，已有进度保留。

音频直接使用浏览器或系统 AVPlayer 解码，未做转码。能够扫描的格式不一定能在当前设备播放。浏览器阻止自动播放时请点播放。配置了 `MYMEDIA_INSPECTOR_URL` 时请同步更新[检测服务](server/inspector/README.md)，旧版会拒绝有损音频。若文件或 CUE 已变化，请重新扫描再从目录打开。

## 架构与开发顺序

网站源文件位于 [site](site)，由 [Pages](.github/workflows/pages.yml) 单独部署。[社区检查](.github/workflows/community.yml) 校验文档、模板和发布条件。Apple 的视图、模型及测试通过 SwiftPM 自动收集，iPhone 工程链接同一个 MyMediaKit。

| Apple 模块 | 源文件 |
| --- | --- |
| Apple 组件库 | [MyMediaUI](apple/Sources/MyMediaUI) 提供[页面配色、卡片、导航和状态](apple/Sources/MyMediaUI/MediaPages.swift)、[通用按钮与尺寸](apple/Sources/MyMediaUI/MediaButtons.swift)、[播放控件和触控反馈](apple/Sources/MyMediaUI/PlayerControls.swift)、海报、徽标、标题与图片缓存。[跨端页面回归](apple/Tests/MyMediaKitTests/PlaybackEntryTests.swift)和[布局与配色回归](apple/Tests/MyMediaKitTests/LibrarySurfaceTests.swift)覆盖主要入口。[iPhone 小组件和实时活动](apple/Phone/Live/Widget.swift)复用播放按钮标签与进度组件，保留原生 App Intent。[系统品牌回归测试](apple/Tests/MyMediaKitTests/MediaIdentityTests.swift)覆盖名称、索引刷新和小组件文字对比度。开发版在设置中提供[组件展示中心](apple/Sources/MyMediaUI/ComponentGallery.swift)。iPhone Release 体验包构建时可传入 `MYMEDIA_COMPONENT_GALLERY=YES`，默认隐藏入口。 |
| 连接与下载 | [欢迎页](apple/Sources/MyMediaKit/Status/WelcomeConnection.swift)、[下载入口与状态](apple/Sources/MyMediaKit/Downloads/DownloadButton.swift)、[下载选择](apple/Sources/MyMediaKit/Downloads/DownloadSelection.swift)、[iPhone 下载列表](apple/Sources/MyMediaKit/Downloads/PhoneDownloadRow.swift) |
| 片库与详情 | [卡片](apple/Sources/MyMediaKit/Library/CatalogCard.swift)、[海报](apple/Sources/MyMediaKit/Library/PosterCover.swift)、[简介](apple/Sources/MyMediaKit/Library/DetailSynopsis.swift)、[选集](apple/Sources/MyMediaKit/Library/EpisodePicker.swift)、[播放状态](apple/Sources/MyMediaKit/Library/DetailPlayback.swift) |
| 首页与片单 | [刷新与重试](apple/Sources/MyMediaKit/Shelf/HomeRefresh.swift)、[离线首页](apple/Sources/MyMediaKit/Shelf/OfflineHome.swift)、[首页卡片](apple/Sources/MyMediaKit/Shelf/HomeCards.swift)、[横幅](apple/Sources/MyMediaKit/Shelf/HomeArtwork.swift)、[海报墙](apple/Sources/MyMediaKit/Shelf/ShelfPosterGrid.swift)、[主题](apple/Sources/MyMediaKit/Shelf/MediaTheme.swift)、[演员](apple/Sources/MyMediaKit/Shelf/CastStrip.swift)、[女优身份与作品跳转](apple/Sources/MyMediaKit/Shelf/Actresses/ActressCredit.swift)、[合集海报](apple/Sources/MyMediaKit/MovieSets/MovieSetView.swift)、[片单编辑](apple/Sources/MyMediaKit/Shelf/PlaylistEditor.swift) |
| 播放和测试 | [Mac 独立窗口与 iPhone 全屏播放](apple/Sources/MyMediaKit/Playback/PlaybackPresentation.swift)、[Mac 指针反馈](apple/Sources/MyMediaUI/PlayerPointer.swift)、[iPhone 投放](apple/Sources/MyMediaKit/Playback/PhoneRouteControl.swift)、[控件测试](apple/Tests/MyMediaKitTests/PlayerControlTests.swift)、[手机播放手势与面板测试](apple/Tests/MyMediaKitTests/PhoneControlTests.swift)、[画布与布局测试](apple/Tests/MyMediaKitTests/PhoneCanvasTests.swift)、[投放手势测试](apple/Tests/MyMediaKitTests/PhonePlaybackTests.swift)、[播放会话](apple/Sources/MyMediaKit/Playback/PlaybackSession.swift)、[直放分段预取](apple/Sources/MediaPlayerCore/DirectBuffer.swift)、[跳转磁盘缓存](apple/Sources/MediaPlayerCore/SeekCache.swift)、[HLS 分片预缓存](apple/Sources/MediaPlayerCore/HLSBuffer.swift)、[图形字幕时间轴](apple/Sources/MyMediaKit/Playback/BitmapCaptions.swift)、[图形字幕解码](apple/Sources/MyMediaKit/Playback/BitmapDecoding.swift)、[进度拖动](apple/Sources/MyMediaKit/Playback/PlayerScrub.swift)、[自动化测试](apple/Tests/MyMediaKitTests) |


| 目录 | 设计与职责 |
|---|---|
| [server](server) | Rust、Tokio、Diesel 和 diesel-async。使用 PostgreSQL，持久化任务与变更事件。使用 FFprobe 检查媒体，FFmpeg 和 libvips 生成缩略图。内嵌 Tantivy 支持库内和跨库中文与拼音搜索 |
| [contracts](contracts) | ConnectRPC 与 Protobuf 统一三端接口，任务进度使用服务端流 |
| [web](web) | Bun、TypeScript、React、Mantine、TanStack Router 和 Query。只提供管理后台 |
| [apple](apple) | SwiftUI 原生客户端，支持[媒体库索引](apple/Sources/MyMediaKit/Library/MirrorSearchIndex.swift)、[播放画面](apple/Sources/MyMediaKit/Playback/PlayerSurface.swift)和[下载与本地播放](apple/Sources/MyMediaKit/Downloads)。iPhone 与 Mac 共用 [MKV 硬解](apple/Sources/MediaPlayerCore/Matroska)、[播放会话和画中画](apple/Sources/MyMediaKit/Playback/Matroska)及 AVPlayer |
| [deploy](deploy) | Docker 部署，Prometheus 与 Grafana 监控。[Valkey 外部候选缓存](server/app/src/infrastructure/cache/candidates)默认关闭，见[本机对照测试](docs/开发里程碑.md#本机-redis-对照) |

### 客户端设计预览

**[全媒体交互原型](docs/apple-media/index.html)** · [iPhone 歌手和专辑](docs/apple-media/iphone-artist-album.png) · [Mac 歌手](docs/apple-media/mac-artist.png) · [Mac 专辑](docs/apple-media/mac-album.png)

用浏览器打开本地 HTML 即可离线体验。默认显示 iPhone 歌手页，点击封面进入专辑，点击曲目进入播放器。桌面宽屏可切换 Mac。也可直接打开 [iPhone 首页](docs/apple-media/index.html#home)、[Mac 首页](docs/apple-media/index.html#mac-home)或 [Mac 音乐播放器](docs/apple-media/index.html#mac-player)。原型使用示例数据演示影视、音乐、小说和漫画，播放与下载均为模拟操作。

#### 影视专项原型

[Apple 双端交互规范](docs/Apple双端交互规范.md) · [共享选集控件](docs/episodes) · [iPhone V3 交互原型](docs/iPhone-V1.html) · [macOS V4 交互原型与验收清单](docs/macOS-V3/README.md) · [iPhone 横屏试播](docs/iPhone-V1.html#player) · [iPhone V3 预览](docs/iPhone-V1-prototype.png)

原型共享[观看规则](docs/episodes/watch.js)、[跳过提示样式](docs/episodes/cue.css)和[分集导航](docs/episodes/picker.js)。另见 iPhone 的[交互脚本](docs/iphone/app.js)与[控件样式](docs/iphone/controls.css)，以及 Mac 的[快捷菜单与播放控制](docs/macOS-V3/interaction.js)。

### 客户端与服务端的分工

服务端根据同一次查询的结果计算跨设备共用的规则。客户端发起请求，负责文案、交互和设备能力判断。以下查询均为只读，文件变更仍须经过预览和确认。

| 查询接口 | 服务端返回 | 客户端处理 |
| --- | --- | --- |
| `GET /api/watch-order/{item}` | 每项的 `plan` 包含关系代码 `relation`、特别篇标识 `special` 和从 0 开始的 `air_rank`、`story_rank` | Apple 切换预设、跳过特别篇或总集篇、拖动排序和生成片单。旧服务端缺少排名时保留原顺序和手动编辑 |
| `GET /manage/duplicates/{library}` | 文件的可选版本标记 `edition` 和组内可选建议 `recommendation`，包含文件 `id` 与理由代码 `reason`。哈希相同、剪辑不同、时长差超过一秒或无法选出唯一最佳版本时不推荐 | Web 显示理由，用户选择要对比的轨道和文件。建议不会自动勾选或删除文件 |
| `GET /manage/background` | 画面核查时返回 `phase=frame_review`、当前帧序号 `progress` 和计划抽帧数 `total`。文件整理的总数取自操作清单 | Web 展示进度并估算剩余时间，`detail` 仅用于显示 |
| `POST /manage/harvest` 的 `previewLibrary` 操作 | [采集预览](server/app/src/metadata/harvest/preview.rs)按库内筛选条件或选中条目的 ID 和版本返回 [作品分组](server/metadata/providers/src/harvest.rs) | Web 展示结果，用户确认后再提交。省略 targets 表示按库筛选，显式空数组会被拒绝 |
| `Catalog` | 媒体时长、分辨率、容器、视频和音频编码、动态范围及刷新失败标识 | [Web 参数格式化](web/src/features/catalog/mediaFacts.ts)、[Apple 媒体信息](apple/Sources/MyMediaKit/Library/ClipMedia.swift)和[目录客户端](apple/Sources/MyMediaKit/Library/CatalogClient.swift) |
| `GetStatus` | 缺少的工具列表 `missingTools` 和兼容旧版的诊断摘要 | Web 按工具列表标记警告 |

写入通过 `ChangeItems` 提交。纯刷新和重新检查可按 ID 顺序附带 `refreshIdentities`。[服务端事务](server/app/src/library/catalog/edit.sql)会核对媒体库、路径、作品标识和季集编号。未传身份时要求版本完全一致，修改字段、解锁或确认移除时禁止放宽版本条件。升级时先更新服务端，再更新依赖这些接口的客户端。

完整功能分工、检查方法和仍可独立拆分的部分见[模块职责审计](docs/模块职责审计.md)。

### 源码导航

[端到端测试用例](docs/V1端到端测试.md)按 V1 编号列出操作、预期结果和实机补验项。[跨模块测试](tests/journeys.py)使用合成视频、真实服务和 Chrome，覆盖建库、纠错、播放、下载、文件移动和重启后的个人记录。可用 `python3 tests/containers.py --browser --suite journeys` 单独复测，依赖见[构建与验证](#构建与验证)。

[v1.1.0 隔离验收](docs/v1.1.0验收.md)提供[跨剪辑样本生成](tests/m4/samples.py)、[字幕和音频对齐检查](tests/m4/alignment.py)及[离线下载器故障演练](tests/m4/downloader.py)的复跑步骤。

[主服务数据库回归](tests/host_regressions.py)使用独立的 PostgreSQL 测试库验证暂停订阅的本地盘点、下载器离线重试、订阅预取、交付凭据、字幕发布、评分更新、头像缓存和人物身份。测试使用本机模拟服务和 FFmpeg 生成的媒体，验证媒体检测失败重试、文件替换、翻译权限撤销和按编号及季号删除关联订阅。运行 `python3 tests/containers.py --suite host_regressions` 可单独检查这些场景。

运行 `python3 tests/test_module_boundaries.py` 检查服务端顶层模块、Web 功能目录及其内部文件之间的循环引用，以及 Apple 各编译目标的依赖方向。完整验证会在启动各端测试前执行这项检查。

[媒体文件版本](server/app/src/media/mod.rs)由扫描、整理和播放共用。播放会话表由播放模块维护。启动时，[main.rs](server/app/src/main.rs) 将播放活跃状态和文件占用查询接入 [resources](server/app/src/infrastructure/resources/mod.rs)。扫描、整理和后台任务使用这两个查询。播放与字幕处理共用[外挂字幕查找](server/app/src/media/sidecars.rs)，只有播放请求包含图形字幕。

- 服务端的 [media](server/app/src/media) 负责文件、轨道、原盘和 [Range 读取](server/app/src/media/range.rs)。扫描、播放和文件管理共用这些实现。[resources](server/app/src/infrastructure/resources) 协调后台进程与播放优先级，[telemetry](server/app/src/infrastructure/telemetry) 记录计数，[metrics](server/app/src/monitoring/metrics) 汇总报告。
- [System](server/app/src/system/mod.rs) 在启动时组装服务。HTTP 和 RPC 处理器按需读取共享状态，后台任务直接接收[数据库](server/app/src/infrastructure/db/database.rs)。[扫描队列](server/app/src/tasks/jobs/worker)负责并发限制和唤醒，[任务订阅](server/app/src/tasks/jobs/mod.rs)负责广播快照和关闭通知。
- [数据库限额](server/app/src/infrastructure/db/limits.rs)在连接就绪后初始化。[搜索任务](server/app/src/tasks/jobs/index.rs)负责重试并传入播放状态。RPC 向[读取缓存](server/app/src/infrastructure/cache/reads)传入目录和片单查询函数。
- 两端默认用蓝色标记主操作、开启的开关和选中项，浅色模式用 `#245BD4`，深色模式用 `#86B5FF`。Web 控件读取 [style.css](web/src/style.css) 的 `--accent`，Apple 控件通过 [MediaPalette](apple/Sources/MyMediaUI/MediaPages.swift) 读取默认色或用户自选色。在 Apple 的“外观与主题”中点“恢复默认蓝”只重置主题色。行内成功提示使用蓝色对勾，绿色保留给在线等状态标记。警告用琥珀色，错误和危险操作用红色。
- Web [组件库](web/src/features/ui)提供[面板和设置行](web/src/features/ui/Panel.tsx)、[分段选择、预览卡片和预设按钮](web/src/features/ui/ChoiceGroup.tsx)、[单选与复选组](web/src/features/ui/OptionGroup.tsx)、[可搜索多选框](web/src/features/ui/MultiChoice.tsx)、[分类导航](web/src/features/ui/SectionLinks.tsx)和[表单主题](web/src/features/ui/theme.tsx)。[控件样式](web/src/features/ui/controls.css)使用 [style.css](web/src/style.css) 里的深浅色变量。运行 `(cd web && bun run dev)` 后打开 [组件展示页](http://localhost:5173/tests/ui.html)，可用本地示例试用单选、复选、半选、搜索多选、输入校验和按钮反馈。[展示页](web/tests/ui.jsx)独立保存外观偏好，正式构建不包含此入口。
- Apple 的 [MyMediaUI](apple/Sources/MyMediaUI) 为 Mac 和 iPhone 提供[分段和预览选择器](apple/Sources/MyMediaUI/MediaChoiceGroup.swift)、[外观预览](apple/Sources/MyMediaUI/MediaAppearancePicker.swift)、[开关](apple/Sources/MyMediaUI/MediaSwitchStyle.swift)、[单选与复选组](apple/Sources/MyMediaUI/MediaOptionGroup.swift)、[搜索多选](apple/Sources/MyMediaUI/MediaMultiChoice.swift)和[数值步进与预设](apple/Sources/MyMediaUI/MediaAmount.swift)。在开发版的“设置 → 组件展示中心”可独立试用。[播放器预览](apple/Sources/MyMediaUI/GalleryPlayer.swift)和 Mac 播放器复用[选集、倍速和定时浮层](apple/Sources/MyMediaUI/PlayerMenus.swift)，菜单贴着触发按钮展开并随控制栏移动。Mac 和 iPhone 的播放菜单共用 [Apple 原生玻璃材质](apple/Sources/MyMediaUI/PlayerControls.swift)，随画面变化。[浮层测试](apple/Tests/MyMediaKitTests/PlayerMenuTests.swift)覆盖窄窗口、上下翻转、整行显示、直接切换和按 Esc 收起。Mac 的[键盘焦点](apple/Sources/MyMediaUI/MediaFocus.swift)跟随圆点、方框、开关或按钮轮廓，行内文字使用下划线。[焦点测试](apple/Tests/MyMediaKitTests/MediaFocusTests.swift)检查描边、剩余时间下划线和 Tab 跳过禁用项。回归测试覆盖[开关状态](apple/Tests/MyMediaKitTests/MediaSwitchTests.swift)、[选项联动](apple/Tests/MyMediaKitTests/MediaOptionTests.swift)、[多选筛选](apple/Tests/MyMediaKitTests/MediaMultiChoiceTests.swift)、[主题与键盘导航](apple/Tests/MyMediaKitTests/MediaChoiceTests.swift)和[数值输入](apple/Tests/MyMediaKitTests/MediaAmountTests.swift)。
- Web 的[共享组件](web/src/features/common)、[媒体库规则](web/src/features/libraries)和[配置表单](web/src/features/configuration)供多个页面复用。[带前后切换按钮的选择器](web/src/features/common/StepSelect.tsx)统一使用表单按钮和下拉框样式。作品字段和季号的解析在 [fields.ts](web/src/features/libraries/fields.ts)。管理接口通过 [management.ts](web/src/api/management.ts) 发起 HTTP 请求，Connect RPC 使用 [client.ts](web/src/api/client.ts)。
- Apple 的 [MyMediaTransport](apple/Sources/MyMediaTransport) 是独立的 SwiftPM target，处理 Connect 请求、流式响应和并发读取合并。[MyMediaAPI](apple/Sources/MyMediaAPI) 包含生成的 Protobuf 类型和 [SystemRPC](apple/Sources/MyMediaAPI/SystemRPC.swift)，通过 Swift 的 package 访问级别供应用与测试使用。[SwiftData 分页](apple/Sources/MyMediaKit/Library/LibraryCard.swift)和[媒体库统计](apple/Sources/MyMediaKit/Library/LibraryCounts.swift)分开编译，分页验收可单独运行。

在 [Web 展示页](web/tests/uiExamples.jsx)和 [Apple 展示中心](apple/Sources/MyMediaUI/GalleryControls.swift)可直接调整示例字幕、按片名和类型组合筛选、切换反馈状态并重试。示例使用本地数据，调整只影响当前预览。

| 控件 | Web | Mac 和 iPhone | 使用场景 |
| --- | --- | --- | --- |
| 文本输入 | [表单主题](web/src/features/ui/theme.tsx)和[控件样式](web/src/features/ui/controls.css) | [mediaField](apple/Sources/MyMediaUI/MediaField.swift) | 普通输入、密码和多行文本共用边框、圆角与焦点样式，保留系统输入法和提交行为。 |
| 搜索框 | [SearchField](web/src/features/ui/SearchField.tsx) | [MediaSearchField](apple/Sources/MyMediaUI/MediaSearchField.swift) | 片库、订阅和下载搜索。清空后保留输入焦点，页面决定何时提交。 |
| 筛选标签 | [FilterChips](web/src/features/ui/FilterChips.tsx) | [MediaFilterChips](apple/Sources/MyMediaUI/MediaFilterChips.swift) | 搜索方式、收藏和观看状态。传单个值做单选，传集合做多选，窄窗口自动换行。 |
| 滑条 | [ValueSlider](web/src/features/ui/ValueSlider.tsx) | [MediaSlider](apple/Sources/MyMediaUI/MediaSlider.swift) | Web [深检 CPU 上限](web/src/features/catalog/DeepChecks.tsx)支持直接输入，Apple [壁纸模糊程度](apple/Sources/MyMediaKit/Appearance/ThemeEditor.swift)保留连续数值。 |
| 步进器 | [NumberStepper](web/src/features/ui/NumberStepper.tsx) | [MediaAmount](apple/Sources/MyMediaUI/MediaAmount.swift) | [缓存设置](web/src/features/configuration/Settings.tsx)与[资料缓存](apple/Sources/MyMediaKit/Library/CachedLibrary.swift)支持增减和精确输入。Web 同时支持受控输入和使用原生表单提交的默认值。 |
| 分页 | [Pager](web/src/features/ui/Pager.tsx) | [MediaPager](apple/Sources/MyMediaUI/MediaPages.swift) | 目录、采集历史、下载和离线片库。首页禁用上一页，末页禁用下一页。 |
| 空状态 | [EmptyState](web/src/features/ui/EmptyState.tsx) | [MediaEmptyState](apple/Sources/MyMediaUI/MediaPages.swift) | 无任务、无匹配结果和空列表。用图标和文字提示，区别于请求失败。 |
| 行内提示 | [Notice](web/src/features/ui/Notice.tsx) | [MediaNotice](apple/Sources/MyMediaUI/MediaNotice.swift) | [设置操作](web/src/features/common/useAction.ts)和连接反馈用图标区分提示、成功、警告与错误，支持重试按钮。 |

Web 的[分页控件](web/src/features/ui/Pager.tsx)用于采集历史、查重结果和文件目录。支持自定义翻页文案，窄容器下将范围提示移到按钮上方。[采集回归](tests/web_views/media.py)覆盖目录选择、历史搜索和分页状态。

[浏览器回归](tests/web_views/setup.py)覆盖示例联动和表单提交，[数值单测](web/tests/features/ui/numericControls.test.ts)检查边界与小数步长。Apple 测试覆盖[文本编辑与提交](apple/Tests/MyMediaKitTests/MediaFieldTests.swift)、[片库筛选与批选](apple/Tests/MyMediaKitTests/LibraryControlTests.swift)、[中文输入与焦点](apple/Tests/MyMediaKitTests/MediaSearchFieldTests.swift)、[筛选换行和键盘操作](apple/Tests/MyMediaKitTests/MediaFilterChipsTests.swift)、[滑条读数和主题色](apple/Tests/MyMediaKitTests/MediaSliderTests.swift)与[窄屏提示](apple/Tests/MyMediaKitTests/MediaNoticeTests.swift)。

Rust 服务从 [main.rs](server/app/src/main.rs) 启动。每个业务模块以目录下的 `mod.rs` 为入口，内部实现按职责分文件，单元测试按源码目录分层放在 [应用测试](server/tests/app)和[共享库测试](server/tests/crates)中，通过 `#[cfg(test)]` 和 `#[path]` 注册，保留原模块的私有访问权限。导入集中在文件顶部，显式列出用到的符号。

如果 `cargo test` 能运行测试，但编辑器在 `mod tests;` 处报 `E0583`，请将 `server/tests` 的绝对路径加入编辑器的 `rust-analyzer.vfs.extraIncludes`，然后重启语言服务。单独打开含有 `core` 或 `providers` 子包的服务时，使用该服务根目录下的 `tests` 路径。

| 修改内容 | 从这里开始 |
|---|---|
| HTTP 路由、RPC 和共享状态 | [http](server/app/src/http)、[rpc](server/app/src/rpc)、[system](server/app/src/system) |
| 建库、路径校验、定时扫描 | [library](server/app/src/library)、[schedule](server/app/src/tasks/schedule) |
| 扫描与入库 | [扫描规则](server/app/src/ingestion/scanner/rules.rs)、[文件迁移与缺失核对](server/app/src/ingestion/scanner/reconciliation.rs)、[目录查询](server/app/src/library/catalog/query.rs)、[批量修改](server/app/src/library/catalog/edit.rs)、[片段编辑](server/app/src/media/segments/edit.rs) |
| 扫描与补全 | 主服务[读取已有记录](server/app/src/ingestion/scanner/evidence.sql)、[查询历史确认](server/app/src/metadata/harvest/confirmations.sql)并[按版本写回](server/app/src/ingestion/scanner/flush.sql)。元数据模块决定[来源、匹配与重扫策略](server/metadata/providers/src/refresh/scan.rs)，整理模块决定[命名和入库条件](server/organizer/core/src/naming.rs)，探测模块决定[重试条件](server/inspector/core/src/report.rs) |
| 分集进度 | [服务端按季投影](server/acquisition/src/snapshot/episodes/mod.rs)、[交付核验](server/app/src/subscriptions/mod.rs)、[Mac 与 iPhone 分集详情](apple/Sources/MyMediaKit/Subscriptions/Episodes/EpisodeList.swift) |
| 字幕与订阅交付 | [主服务交付逻辑](server/acquisition/src/delivery.rs)将核验后的下载交给[整理核心库](server/organizer/core/src/intake.rs)规划路径，再由[本地执行器](server/organizer/core/src/disk/delivery.rs)暂存、发布、替换或回滚。主服务核对回执后按原路径入库，跳过重复整理。[字幕模块](server/subtitles/core/src/eligibility.rs)定义任务条件，[数据库适配器](server/app/src/infrastructure/db/subtitle_filters.rs)通过[条件表达式](server/app/src/infrastructure/db/condition.rs)核对当前租约，[订阅模块](server/subscriptions/core/src/readiness.rs)判断交付状态。子模块不连接 PostgreSQL 或 Valkey |
| 女优身份 | [来源编号与原署名](server/metadata/providers/src/av/credits/identity.rs)、[身份匹配与影片关联](server/app/src/library/actresses/mod.rs)、[关系表](server/migrations/0040_av_actresses.sql) |
| AV 演员头像 | [按 R18 编号核对照片](server/metadata/providers/src/av/r18.rs)、[自动补采与本地缓存](server/app/src/metadata/actresses.rs)、[头像查询](server/app/src/http/people.rs)、[Apple 展示](apple/Sources/MyMediaKit/Shelf/CastStrip.swift) |
| 私有影片艺名 | [艺名与别名核对](server/metadata/providers/src/av/credits/mod.rs)、[公开名录](server/metadata/providers/src/av/credits/directory.rs)、[定期复核与全库更新](server/app/src/metadata/refresh/review.rs)和[按库读取与翻译重试](server/app/src/metadata/refresh/translation.rs) |
| 元数据刷新 | [独立调用](server/metadata/providers/src/refresh/client.rs)、[跨站补全示例](server/metadata/providers/examples/lookup.rs)、[调度与保存](server/app/src/metadata/refresh/mod.rs)、[选择来源](server/metadata/providers/src/selection.rs)、[主服务查询与持久缓存](server/app/src/metadata/storage)、[刷新流程](server/metadata/providers/src/refresh/workflow.rs)、[手动采集](server/metadata/providers/src/harvest/manual.rs)、[订阅预览](server/metadata/providers/src/refresh/preview.rs)、[片库适配](server/app/src/metadata/refresh/host.rs)、[采集调度](server/metadata/providers/src/refresh/collection.rs)、[订阅搜索、详情与入库共用的电影跨源补全](server/metadata/providers/src/refresh/movie.rs)、[详情映射](server/metadata/providers/src/source/detail/mod.rs)、[合并与刷新周期](server/metadata/providers/src/refresh/policy.rs)、[补全与翻译](server/metadata/providers/src/refresh/translation.rs)、[私有影片](server/app/src/metadata/harvest/private.rs) |
| 服务配置 | [环境变量与服务清单](server/app/src/infrastructure/services/managed.rs)、[连接诊断](server/app/src/infrastructure/services/mod.rs)、[来源凭据](server/metadata/providers/src/api.rs)、[元数据连接](server/app/src/infrastructure/services/metadata.rs)、[Valkey](server/app/src/infrastructure/services/valkey.rs)、[下载任务](server/app/src/infrastructure/services/torrents.rs)、[管理接口分组](server/app/src/http/manage) |
| 任务管理、订阅、领取与重试 | [jobs](server/app/src/tasks/jobs)、[jobs/worker](server/app/src/tasks/jobs/worker) |
| 文件遍历、命名识别、探测和监听 | [文件遍历](server/app/src/media/files.rs)、[探测](server/app/src/media/probe.rs)、[文件名与光盘章节识别](server/organizer/core/src/identify.rs)、[监听](server/app/src/ingestion/scanner/monitor.rs)、[挂载保护测试](server/tests/app/ingestion/scanner/tests.rs)和[扫描、任务恢复与慢订阅验收](tests/scan_load.py) |
| 资料来源、候选查询与后台刷新 | [来源校验](server/app/src/library/providers)、[metadata](server/app/src/metadata) 下的 `source/`、`refresh/` |
| 在线小说订阅 | [解析和追更](server/app/src/novels)、[书源访问](server/integrations/src/novels)、[Web 管理](web/src/features/subscriptions/novels)、[Apple 离线书架](apple/Sources/MyMediaKit/Subscriptions/Novels)、[端到端测试](tests/novel_subscriptions.py) |
| 订阅与下载 | [主服务编排](server/app/src/subscriptions/host/mod.rs)、[状态校验与发布](server/acquisition/src/state.rs)、[PostgreSQL 存储和调度锁](server/app/src/subscriptions/host/store/mod.rs)、[迁移与故障回归](tests/acquisition_storage.py)、[下载调度](server/acquisition/src/scheduler.rs)、[故障恢复](server/acquisition/src/recovery.rs)、[查询库](server/subscriptions/src/lib.rs)、[旧协议测试夹具](server/acquisition/tests/unit/compat.rs)、[接口验收](server/acquisition/tests/runtime.rs)、[主服务 AI 决策缓存测试](server/tests/app/metadata/harvest/automatic/tests.rs)、[日剧整季包与分集核验](server/subscriptions/src/season_packs)、[接入元数据服务](docs/元数据服务.md#接入订阅服务)、[部署与使用](docs/影视订阅.md) |
| 独立元数据服务 | [运行与 ConnectRPC 接口](docs/元数据服务.md)、[来源库](server/metadata/providers/src)、[服务入口](server/metadata/src/main.rs)、[可选 Compose 配置](deploy/compose.metadata.yaml)、[联测](tests/metadata_service.py) |
| 订阅预取 | [番号核验](server/metadata/providers/src/av/r18.rs)及[回归测试](server/metadata/tests/unit/providers/av/tests.rs)、[任务编排](server/app/src/tasks/subscription_prefetch)、[共享作品信息和临时候选](server/app/src/library/prefetch) |
| 片库元数据采集 | [候选匹配、语言回退与分集核验](server/metadata/providers/src/source/collector)、[来源请求](server/metadata/providers/src/source/mod.rs)、[自动采集请求合并](server/metadata/providers/src/source/shared)、[手动批次去重与 PostgreSQL 缓存](server/app/src/metadata/reuse)、[刷新与字段锁](server/metadata/providers/src/refresh/policy.rs)、[目录识别](server/metadata/providers/src/folder)、[发行方作品资料](server/metadata/providers/src/av/publishers)、[发行方头像回退](server/metadata/providers/src/av/publishers/portrait.rs)、[完整分集年度刷新](server/migrations/legacy/upgrade.sql#L787)、[番剧分集映射](server/metadata/providers/src/refresh/mapping.rs)、[映射解析](server/metadata/providers/src/mapping)、[自动同步](server/app/src/metadata/mapping_sync)、[映射表](server/migrations/legacy/upgrade.sql#L359)、[入库回归](tests/m2.py) |
| 作品身份与番剧自动识别 | [作品名索引与季度目录](server/migrations/legacy/upgrade.sql#L702)、[Bangumi 归档同步](server/app/src/metadata/mapping_sync/archive.rs)、[番剧映射批量导入](server/app/src/metadata/mapping_sync/stage.rs)、[篇章核对](server/metadata/providers/src/refresh/chapters.rs)、[片库候选数据](server/app/src/metadata/refresh/chapters.sql)、[图片展示](web/src/features/common/artwork.ts) |
| AI 自动匹配与补全 | [自动采集补充](server/app/src/metadata/harvest/automatic.rs)、[元数据服务消歧与补全](server/metadata/providers/src/resolution.rs)、[匹配提示词](server/metadata/providers/src/ai/mod.rs)、[模型客户端](server/metadata/providers/src/ai/model.rs)、[启用方法](docs/服务端管理.md#deepseek-自动匹配和翻译) |
| 子服务连接与集成 | [内网地址校验](server/crates/peers)、[PostgreSQL 连接](server/app/src/infrastructure/db/transport.rs)、[Valkey 地址校验](server/app/src/infrastructure/services/valkey.rs)、[集成适配器](server/integrations)、[订阅查询](server/acquisition/src/discovery.rs)、[元数据传输](server/metadata/providers/src/transfer.rs)、[字幕来源](server/subtitles/core/src/providers/material.rs)、[部署与验证](docs/服务间通信.md) |
| 独立翻译服务 | [源码仓库](https://github.com/guangl/mymedia-translation)、[ConnectRPC 契约](server/translation/src/rpc.proto)、[调用示例](server/translation/README.md)、[请求和响应](server/app/src/infrastructure/translation_client/wire.rs)、[第三方元数据翻译](server/app/src/infrastructure/translation_client/custom.rs)、[测试夹具](tests/translation_rpc.py)、[片屿调用端](server/app/src/infrastructure/translation_client)、[子模块与联测](#翻译服务联测) |
| 采集批次与历史 | [来源选择与消歧](server/metadata/providers/src/harvest.rs)、[语言校验](server/metadata/providers/src/localization/quality.rs)、[采集、翻译、纠错和导出](server/app/src/metadata/harvest)、[管理接口](server/app/src/http/harvest.rs)、[采集组件](web/src/features/harvest)、[独立测试页（仅覆盖率构建）](web/tests/component-test.html)、[数据库升级](server/migrations/legacy/upgrade.sql#L218)、[使用说明](docs/服务端管理.md#采集批次与历史)、[联调测试](tests/harvest.py) |
| 服务维护 | [自动补全](server/migrations/legacy/upgrade.sql#L835)、[字幕检索与回退](server/subtitles/core/src/search)、[任务与原声校验适配](server/app/src/subtitles/process/discover.rs)、[主服务复核档案检索身份](server/app/src/subtitles/host/snapshot.rs)、[OpenSubtitles](server/subtitles/core/src/providers/open.rs)、[射手指纹](server/subtitles/core/src/discovery/shooter.rs)、[档案字幕](server/subtitles/core/src/discovery/archive)、[字幕写入与恢复校验](server/migrations/legacy/upgrade.sql#L892)、[按站点限流](server/subtitles/core/src/providers/rate.rs)、[可选番号字幕源](server/subtitles/core/src/discovery/subtitlecat.rs)、[日语原声校验](server/subtitles/core/src/timing/japanese.rs)、[中文对白校验](server/subtitles/core/src/timing/speech/chinese.rs)、[原声校时](server/subtitles/core/src/timing/review/whisper.rs)、[分段转写与断点恢复](server/app/src/subtitles/process/transcription)、[转写和译文重复检查](server/app/src/subtitles/process/repetition)、[字幕中断恢复联测](tests/subtitles.py)、[字幕告警](server/migrations/legacy/upgrade.sql#L674)、[统一媒体库匹配与通知](server/migrations/legacy/upgrade.sql#L916)、[管理接口](server/app/src/http/maintenance.rs)、[映射与评分](server/app/src/metadata/mapping_sync)、[通知](server/app/src/monitoring/notifications)、[自动整理](server/app/src/ingestion/files/auto.rs)、[字幕归档](server/app/src/ingestion/scanner/imports.rs)、[数据库升级](server/migrations/legacy/upgrade.sql#L387)、[分集原文与复查](server/migrations/legacy/upgrade.sql#L531)、[播放缓存策略](server/migrations/legacy/upgrade.sql#L561)、[联测](tests/maintenance.py) |
| 作品海报 | [来源图片](server/metadata/providers/src/artwork)、[服务端图片缓存](server/app/src/metadata/artwork)、[原图存储](server/app/src/library/poster/mod.rs)、[本地图片查找](server/app/src/library/poster/local.rs)、[派生图与交付](server/app/src/library/poster/delivery.rs)、[分辨率选择](server/metadata/providers/src/refresh/workflow.rs)、[图片读取](server/app/src/metadata/refresh/thumbnail.rs)、[封套测试](server/tests/app/metadata/harvest/tests.rs) |
| 作品列表 | [分组与分页](server/app/src/library/catalog/cards.rs)、[分集核对](server/app/src/library/catalog/inventory/rollup/mod.rs)、[缺集筛选与报告](server/metadata/core/src/inventory.rs)、[媒体库统计](server/app/src/monitoring/metrics/library.rs)、[目录读取表与索引](server/migrations/legacy/upgrade.sql#L274) |
| 媒体库、集表和缺集核对 | [库管理](server/app/src/library/manage.rs)、[分集来源](server/metadata/providers/src/source/guide.rs)、[核对与修正](server/app/src/library/catalog/inventory)、[字幕发现](server/app/src/media/captions.rs) |
| 关联作品与缺集 | [Bangumi 关联](server/metadata/providers/src/source/relations.rs)、[跨库核对](server/app/src/library/catalog/inventory/report.sql)、[观看顺序](server/app/src/library/catalog/watch_order/order.sql)、[映射测试](tests/versions.py) |
| 版本比对 | [指纹取样](server/app/src/ingestion/files/comparison.rs)、[轨道提取](server/app/src/ingestion/files/extraction.rs)、[保留建议](web/src/features/catalog/duplicateQuality.ts)、[建议测试](web/tests/features/catalog/duplicateQuality.test.ts)、[管理页](web/src/features/catalog/Duplicates.tsx)、[结构升级](server/migrations/legacy/upgrade.sql#L171) |
| 本地语音识别 | [容器构建](deploy/Dockerfile)、[复用语言检测的首段编码](deploy/whisper-reuse.patch)、[AVX2 量化矩阵乘法与注意力计算](deploy/whisper/)、[数值一致性测试](tests/whisper.cpp)、[转写与断点恢复](server/app/src/subtitles/process/transcription) |
| 构建与发布 | [检查和交付](.github/workflows/ci.yml)、[更新记录](deploy/release.py)、[标签校验测试](tests/test_release_notes.py) |
| Web 片库管理 | [组合条件](web/src/features/catalog/criteria)、[常用筛选](web/src/features/catalog/savedFilters)、[盘点和 CSV 导出](web/src/features/catalog/inventory)、[筛选回归](tests/web_views/catalog.py)、[导出核对](tests/web_views/inventory.py)、[使用说明](docs/服务端管理.md#片库筛选与盘点) |
| Web 追番与下载 | [我的追番周历](web/src/features/subscriptions/weekly)、[订阅置顶](web/src/features/subscriptions/pins)、[下载筛选和排序](web/src/features/tasks/downloads/filters)、[速率汇总](web/src/features/tasks/downloads/model.ts)、[订阅与下载回归](tests/web_views/acquisition.py)、[周历与组合筛选回归](tests/web_views/subscription_tools.py) |
| Web 渲染与断流 | [Profiler 环境](web/tests/profile.mjs)、[浏览器验收](tests/profile_browser.py)、[万条片库对照](tests/catalog_load.py)、[日志与会话](tests/overview_browser.py) |
| 发布核验 | [版本与更新日志](deploy/release-metadata.py)、[标签测试](tests/release_metadata.py)、[容器验收](tests/release.py) |
| 资料目录与平铺整理 | [资料清单](server/app/src/library/storage)、[命名](server/app/src/ingestion/files/disk/naming.rs)、[关联文件](server/app/src/ingestion/files/disk/companions.rs)、[操作计划](server/app/src/ingestion/files/disk/planning.rs)、[执行前校验](server/organizer/core/src/disk/validation.rs)、[磁盘操作](server/app/src/ingestion/files/disk/mod.rs)、[管理说明](docs/服务端管理.md)、[迁移与撤销测试](tests/file_actions.py) |
| 文件操作与查重 | [文件系统要求与中断处理](docs/M7进展.md)、[混合负载](tests/playback_load.py)、[局域网驱动](tests/playback_lan.py)及[文件保护测试](tests/test_playback_lan.py)、[验收报告](tests/playback_report.py)及[判定测试](tests/test_playback_report.py)、[文件调度与回执保存](server/app/src/ingestion/files)、[模板与关联文件计划](server/organizer/core/src/disk/planning.rs)、[文件实际执行](server/organizer/core/src/disk/mod.rs)、[整理模块独立测试](server/organizer/tests/core/disk/tests.rs)、[查重](server/app/src/ingestion/files/duplicates.rs)、[深检](server/app/src/ingestion/files/deep.rs)、[HTTP 接口](server/app/src/http/files.rs)、[硬链接测试](server/tests/app/ingestion/files/tests.rs)、[中断恢复测试](tests/file_actions.py)、[操作结果核对](web/src/features/catalog/fileOutcome.ts)和[对应测试](web/tests/features/catalog/fileOutcome.test.ts) |
| 媒体库与设置 | [媒体库封面](web/src/features/libraries/LibraryArtwork.tsx)、[扫描计划](web/src/features/configuration/Schedule.tsx)、[后台任务策略与目录事件](server/migrations/legacy/upgrade.sql#L614)、[提交后通知](server/migrations/legacy/upgrade.sql#L817)、[后台唤醒](server/app/src/infrastructure/db/wake.rs)、[Apprise 投递](server/app/src/monitoring/notifications)、[原生表单校验回归](tests/web_views/setup.py)、[只读目录浏览](server/app/src/library/paths.rs)、[目录选择器](web/src/features/libraries/DirectoryPicker.tsx)、[元数据语言](web/src/features/libraries/languages.ts)、[设置页](web/src/features/settings/SettingsPage.tsx)、[设置路由](web/src/routes/settings.tsx)、[浏览器回归](tests/browser.py) |
| 重复文件 | [保留建议](server/organizer/core/src/lib.rs)、[轨道对比与理由文案](web/src/features/catalog/duplicateQuality.ts)、[预览入口](web/src/features/catalog/Duplicates.tsx) |
| 后台任务与监控 | [限额与记录](server/app/src/tasks/background)、[任务页](web/src/features/tasks/BackgroundJobs.tsx)、[订阅下载与未提交原因](web/src/features/tasks/downloads)、[仪表盘](deploy/monitoring/dashboard.json)、[隔离验收](tests/monitoring.py) |
| 角色与配音 | [接口](server/app/src/http/characters.rs)、[资料匹配](server/app/src/metadata/characters)、[Bangumi](server/metadata/providers/src/source/characters.rs)、[角色档案](apple/Sources/MyMediaKit/Shelf/CharacterDirectory.swift) |
| 格式识别与播放策略 | [格式规则](server/crates/media-format-core/src)、[本地 HLS 清单](server/app/src/media/hls)、[会话策略](server/app/src/playback/plan.rs)、[字幕分发](server/app/src/playback/subtitles)、[真实文件测试](tests/local_media.py) |
| Apple 传输与图片 | [MediaTransferCore](apple/Sources/MediaTransferCore)、[MediaArtworkCore](apple/Sources/MediaArtworkCore)、[公共接口测试](apple/Tests/MediaCoreTests/CoreLibraryTests.swift) |
| 轨道与字幕 | [媒体探测结果解析](server/inspector/core/src)、[SRT 处理及时间校准](server/subtitles/core/src) |
| 文件与元数据 | [命名和质量建议](server/organizer/core/src)、[导出字段与命名](server/metadata/core/src/export.rs)、[NFO 与媒体链接](server/metadata/core/src) |
| Apple 播放核心 | [MediaPlayerCore](apple/Sources/MediaPlayerCore)、[独立接口测试](apple/Tests/MediaCoreTests/MediaPlayerCoreTests.swift)、[本地 HLS 播放测试](apple/Tests/MyMediaKitTests/LocalHLSTests.swift) |
| 服务端播放 | [会话登记与回收](server/app/src/playback/mod.rs)、[打开文件](server/app/src/playback/open.rs)、[轨道探测与缓存](server/app/src/playback/inspection.rs)、[音轨与播放模式选择](server/app/src/playback/plan.rs)、[资源分发与预览](server/app/src/playback/delivery.rs)、[HLS 播放列表和分片](server/app/src/playback/hls.rs)、[MKV 索引与重建](server/app/src/playback/matroska) |
| Web 采集 | [入口](web/src/features/harvest/Harvest.tsx)、[草稿与预览](web/src/features/harvest/HarvestDraft.tsx)、[历史](web/src/features/harvest/HarvestHistory.tsx)、[详情与纠正](web/src/features/harvest/HarvestDetail.tsx)、[导出](web/src/features/harvest/useHarvestExport.tsx) |
| Web 队列 | [请求和选择](web/src/features/tasks/useJobQueue.ts)、[失败原因筛选](web/src/features/tasks/failures)、[分组规则与估时](web/src/features/tasks/queue.ts)、[分组列表](web/src/features/tasks/JobGroups.tsx)、[限额和时段](web/src/features/tasks/QueueSettings.tsx) |
| Web 订阅与任务排查 | [概览与分组计数](web/src/features/overview/attention)、[待关注作品与排序](web/src/features/subscriptions/watchlist)、[同名记录](web/src/features/subscriptions/recent)、[运行记录筛选与导出](web/src/features/subscriptions/history)、[下载失败归类](web/src/features/tasks/downloads/triage)、[队列筛选与批量选择](web/src/features/tasks/focus)、[概览跳转回归](tests/overview_browser.py)、[订阅与下载回归](tests/subscriptions_browser.py)、[任务操作回归](tests/browser.py) |
| Web 概览与样式 | [面板组装](web/src/features/overview/Overview.tsx)、[媒体库](web/src/features/overview/LibraryPanel.tsx)、[服务与存储](web/src/features/overview/ServerPanels.tsx)、[最近任务](web/src/features/overview/RecentTasks.tsx)、[按需加载日志](web/src/features/overview/EventLog.tsx)、[组件样式清单](web/src/mantine.css)及[样式检查](web/tests/mantine.test.mjs)、[队列](web/src/features/tasks/queue.css)、[详情](web/src/features/catalog/details.css)、[合集](web/src/features/collections/movieSets.css)、[计划](web/src/features/configuration/schedule.css) |
| 订阅故障恢复 | [处理顺序与换源规则](docs/订阅到播放.md)、[元数据回退](server/metadata/providers/src/refresh/collection.rs)、[字幕候选验收](server/subtitles/core/src/timing/review/mod.rs)、[延迟重试](server/app/src/subtitles/defer.sql)、[备用翻译](server/app/src/infrastructure/translation_client/standby.rs)、[翻译分批与重试](server/translation/core/src/lib.rs)、[订阅标识与升级条件](server/subscriptions/core/src/lib.rs)、[字幕断点恢复](server/app/src/subtitles/process/translation)、[元数据故障测试](tests/metadata_fallback.py)、[字幕替换与播放测试](tests/subtitle_fallback.py) |
| 跨剪辑升级与恢复 | [音频定位与字幕校时](server/acquisition/src/quality/timeline)、[切换事务](server/app/src/subscriptions/host/store/switch.rs)、[v42 迁移](server/migrations/0042_quality_switch.sql)、[换版与离线进度回归](tests/quality_switch.py) |
| 交付中断 | [同一下载的文件核验与回执恢复](server/acquisition/src/delivery/replay/mod.rs)、[重复交付回归](server/acquisition/tests/unit/delivery/tests.rs) |
| 画质升级 | [媒体库绑定与每月调度](server/app/src/subscriptions/quality)、[选版和核验](server/acquisition/src/quality.rs)、[下载凭据与并发写回](server/acquisition/src/quality/transaction.rs)、[下载目录清理](server/acquisition/src/quality/cleanup.rs)、[下载选片](server/acquisition/src/downloads/selection.rs)、[正片识别](server/acquisition/src/delivery/feature.rs)、[字幕和字体保留](server/acquisition/src/quality/subtitles.rs)、[手动按钮](web/src/features/quality)、[任务进度](web/src/features/tasks/downloads)、[使用说明](docs/影视订阅.md#画质升级) |
| 订阅网关与联调 | [删除源文件时核对关联订阅](server/app/src/subscriptions/removal)、[订阅预取与候选缓存](server/app/src/tasks/subscription_prefetch/mod.rs)、[操作白名单和本地调用](server/app/src/http/subscriptions/mod.rs)、[网关测试](server/tests/app/http/subscriptions/tests.rs)、[临时服务](tests/local_server.py)、[跨服务联调](tests/subscriptions_stack.py)、[人物订阅联调](tests/subscriptions_people.py)、[目录交付验收](tests/subscriptions_intake.py)、[就绪核验](tests/subscriptions_readiness.py)、[随片校时](tests/subscription_timing.py)、[Swift 网关测试](apple/Tests/MyMediaKitTests/SubscriptionGatewayTests.swift)、[影视订阅测试](apple/Tests/MyMediaKitTests/MediaSubscriptionTests.swift)、[原生控件回归](apple/Tests/MyMediaKitTests/SubscriptionInteractionTests.swift) |
| Web 订阅 | [页面与操作](web/src/features/subscriptions/Subscriptions.tsx)、[列表](web/src/features/subscriptions/List.tsx)、[类型入口](web/src/features/subscriptions/MediaTypes.tsx)、[影视搜索](web/src/features/subscriptions/VideoSearch.tsx)、[订阅前核对资料](web/src/features/subscriptions/WorkDetails.tsx)、[人物与作品](web/src/features/subscriptions/people/PersonSearch.tsx)、[人物订阅管理](web/src/features/subscriptions/people/People.tsx)、[检索参数](web/src/features/subscriptions/videoDiscovery.ts)、[检索与放送日历](web/src/features/subscriptions/WorkSearch.tsx)、[运行记录](web/src/features/subscriptions/SubscriptionEvents.tsx)、[分组与筛选](web/src/features/subscriptions/model.ts)、[订阅设置](web/src/features/subscriptions/SubscriptionSettings.tsx)、[列表测试](tests/subscriptions_browser.py)、[影视回归](tests/subscriptions_video.py)、[设置回归](tests/subscriptions_settings.py) |
| Apple 音乐与阅读 | [文件目录](apple/Sources/MyMediaKit/Library/LocalIndex.swift)、[打开与进度同步](apple/Sources/MyMediaKit/LocalMedia)、[音乐](apple/Sources/MyMediaKit/Music)、[漫画](apple/Sources/MyMediaKit/Comics)、[小说](apple/Sources/MyMediaKit/Novels)、[同步测试](apple/Tests/MyMediaKitTests/LocalMediaSyncTests.swift)、[iPhone 界面回归](apple/Tests/MyMediaKitTests/PhoneLocalMediaTests.swift) |
| 共享进度 | [服务端接口](server/app/src/http/local_media/progress.rs)、[条件写入](server/app/src/user/local_progress)、[迁移](server/migrations/0044_local_media_progress.sql)、[跨设备回归](tests/local_media_progress.py) |
| Web 音乐与阅读 | [扫描与章节解析](server/app/src/ingestion/scanner/contents)、[原件与分页接口](server/app/src/http/local_media)、[本地媒体请求](web/src/api/localMedia.ts)、[共享入口](web/src/features/catalog/LocalViewer.tsx)、[目录与进度](web/src/features/localMedia)、[音乐](web/src/features/music)、[漫画](web/src/features/comics)、[小说](web/src/features/novels)、[集成测试](tests/local_media.py)、[取流检查](tests/local_media_delivery.py)、[浏览器验收](tests/local_media_browser.py) |
| Web 观看管理 | [路由](web/src/routes/viewing.tsx)、[页面和选片](web/src/features/viewing)、[进度](web/src/features/viewing/continuing)、[记录](web/src/features/viewing/history)、[书签](web/src/features/viewing/bookmarks)、[收藏](web/src/features/viewing/favorites)、[片单](web/src/features/viewing/playlists)、[局域网 UUID](web/src/features/common/id.ts)、[单元测试](web/tests/features/viewing)、[浏览器场景](tests/web_scenarios.py)、[真实服务回归](tests/journeys.py) |
| Web 跨库搜索与清单 | [搜索页](web/src/features/search/LibrarySearch.tsx)、[搜索结果和最近记录](web/src/features/search/model.ts)、[私密目录识别](web/src/features/libraries/privacy.ts)、[作品与文件 CSV 导出](web/src/features/catalog/inventory/)、[浏览器测试](tests/web_views/library_tools.py) |
| Web 运行日志 | [时间范围与翻页](web/src/features/overview/events)、[日志回归](tests/web_views/overview.py) |
| Web 片库 | [页面](web/src/features/catalog/LibraryView.tsx)、[查询与分页](web/src/features/catalog/useLibraryCatalog.ts)、[筛选表单](web/src/features/catalog/CatalogFilters.tsx)、[选择与操作反馈](web/src/features/catalog/useCatalogSelection.ts)、[共用海报](web/src/features/common/Poster.tsx)、[扫描状态](web/src/features/catalog/useLibraryScan.ts)、[表格](web/src/features/catalog/useCatalogTable.ts)、[分页与选择](web/src/features/catalog/catalogRowsState.ts)、[批量修改和重试](web/src/features/catalog/catalogChanges.ts)、[编辑弹窗](web/src/features/catalog/CatalogDialog.tsx)、[详情](web/src/features/catalog/MediaSummary.tsx)、[目录](web/src/features/catalog/Contents.tsx) |
| Apple 订阅 | [页面](apple/Sources/MyMediaKit/Subscriptions/SubscriptionsView.swift)、[服务请求](apple/Sources/MyMediaKit/Subscriptions/SubscriptionService.swift)、[状态与索引](apple/Sources/MyMediaKit/Subscriptions/SubscriptionModel.swift)、[时间计算](apple/Sources/MyMediaKit/Subscriptions/AirSchedule.swift)、[日历](apple/Sources/MyMediaKit/Subscriptions/AirPicker.swift)、[影视搜索](apple/Sources/MyMediaKit/Subscriptions/MediaSubscriptionSearch.swift)、[作品资料与订阅编辑](apple/Sources/MyMediaKit/Subscriptions/SubscriptionDetails.swift)、[添加订阅](apple/Sources/MyMediaKit/Subscriptions/AddSubscription.swift)、[搜索栏与列表](apple/Sources/MyMediaKit/Subscriptions/SubscriptionDesign.swift)、[订阅封面插画](apple/Sources/MyMediaKit/Subscriptions/SubscriptionLandscape.swift)、[人物封面](apple/Sources/MyMediaKit/Subscriptions/People/PersonCover.swift)、[人物检索与管理](apple/Sources/MyMediaKit/Subscriptions/People/)、[人物订阅测试](apple/Tests/MyMediaKitTests/PersonSubscriptionTests.swift)、[身份与检索参数](apple/Sources/MyMediaKit/Subscriptions/MediaSubscriptionQuery.swift)、[番剧搜索](apple/Sources/MyMediaKit/Subscriptions/SubscriptionSearch.swift)、[设置](apple/Sources/MyMediaKit/Subscriptions/SubscriptionSettings.swift) |
| Apple 片库与书架 | [目录快照](apple/Sources/MyMediaKit/Library/LibraryDirectory.swift)、[详情缓存](apple/Sources/MyMediaKit/Library/DetailFields.swift)、[图片下载](apple/Sources/MyMediaKit/Library/MirrorArtwork.swift)、[路由](apple/Sources/MyMediaKit/Shelf/MediaRoute.swift)、[标题索引](apple/Sources/MyMediaKit/Shelf/PosterIndex.swift)、[观看顺序请求](apple/Sources/MyMediaKit/WatchOrder/WatchOrderClient.swift)、[观看顺序选择](apple/Sources/MyMediaKit/WatchOrder/WatchSelection.swift) |
| Apple 找片与选集 | [收藏检索](apple/Sources/MyMediaKit/Shelf/Favorites)、[智能列表](apple/Sources/MyMediaKit/Library/SmartLists)、[分集查找](apple/Sources/MyMediaKit/Library/EpisodeFinder)、[分集索引](apple/Sources/MyMediaKit/Library/EpisodeLoading.swift)、[下载筛选](apple/Sources/MyMediaKit/Downloads/Filters) |
| Apple 片单整理 | [选择分集](apple/Sources/MyMediaKit/Shelf/PlaylistBatch)、[加入播放列表](apple/Sources/MyMediaKit/Shelf/ShelfActions.swift)、[搜索加片](apple/Sources/MyMediaKit/Shelf/PlaylistSearch.swift)、[排序与撤销](apple/Sources/MyMediaKit/Shelf/PlaylistTools) |
| Apple 找片与整理回归 | [收藏](apple/Tests/MyMediaKitTests/FavoriteFilterTests.swift)、[智能列表](apple/Tests/MyMediaKitTests/SmartListTests.swift)、[分集](apple/Tests/MyMediaKitTests/EpisodeFinderTests.swift)、[下载](apple/Tests/MyMediaKitTests/DownloadFilterTests.swift)、[批量选集](apple/Tests/MyMediaKitTests/PlaylistBatchTests.swift)、[片单顺序](apple/Tests/MyMediaKitTests/PlaylistOrderTests.swift) |
| Apple 播放与下载回归 | [窗口](apple/Tests/MyMediaKitTests/PlayerWindowTests.swift)、[播放面板](apple/Tests/MyMediaKitTests/PlaybackOverlayRegressionTests.swift)、[操作反馈](apple/Tests/MyMediaKitTests/PlayerFeedbackTests.swift)、[手机画面](apple/Tests/MyMediaKitTests/PhoneCanvasTests.swift)、[离线附属文件](apple/Tests/MyMediaKitTests/DownloadCompanionTests.swift) |
| Apple 播放同步 | [播放请求](apple/Sources/MyMediaKit/Playback/PlaybackClient.swift)、[时钟校准](apple/Sources/MyMediaKit/Playback/ViewingClock.swift)、[进度队列](apple/Sources/MyMediaKit/Playback/ProgressJournal.swift)、[播放吞吐量](apple/Sources/MyMediaKit/Playback/PlayerOutput.swift)、[测试用主动测速](apple/Tests/MyMediaKitTests/NetworkProbe.swift)、[缓冲策略](apple/Sources/MyMediaKit/Playback/BufferPolicy.swift)、[下载重试](apple/Sources/MyMediaKit/Downloads/DownloadRetry.swift) |
| Apple 播放交互 | [播放操作](apple/Sources/MyMediaKit/Playback/PlayerActions.swift)、[系统媒体键](apple/Sources/MyMediaKit/Playback/MediaKeys.swift)、[会话协商与播放器创建](apple/Sources/MyMediaKit/Playback/PlaybackOpening.swift)、[连播与中断](apple/Sources/MyMediaKit/Playback/PlaybackOverlay.swift)、[字幕导入](apple/Sources/MyMediaKit/Playback/CaptionImport.swift)、[字幕设置](apple/Sources/MyMediaKit/Playback/CaptionSettings.swift)、[拖动](apple/Sources/MyMediaKit/Playback/PlaybackDrag.swift)、[快捷键](apple/Sources/MyMediaKit/Playback/PlaybackCommands.swift)、[手机音量](apple/Sources/MyMediaKit/Playback/PhoneOutputVolume.swift) |
| Apple 播放恢复 | [播放器](apple/Sources/MyMediaKit/Playback/PlayerModel.swift)、[跳转确认](apple/Sources/MyMediaKit/Playback/PendingSeek.swift)、[卡顿判断与重试](apple/Sources/MyMediaKit/Playback/StallRecovery.swift)、[恢复测试](apple/Tests/MyMediaKitTests/StallRecoveryTests.swift) |
| 播放扩展 | [MPLS](server/app/src/media/discs/playlist.rs)、[UDF 布局](server/app/src/media/discs/layout.rs)、[外挂音轨](server/app/src/playback/external_audio.rs)、[Apple 选轨](apple/Sources/MyMediaKit/Playback/ExternalAudio.swift)、[原生字幕](apple/Sources/MyMediaKit/Playback/NativeCaptions.swift)、[字幕任务](apple/Sources/MyMediaKit/Playback/CaptionJobs.swift)、[任务测试](apple/Tests/MyMediaKitTests/CaptionJobTests.swift) |
| 模块规则与读写 | [资料质量和映射](server/metadata/core/src/catalog.rs)、[采集状态](server/metadata/core/src/harvest.rs)、[重复文件](server/organizer/core/src/duplicates.rs)、[字幕接收](server/subtitles/core/src/intake.rs)、[转写](server/subtitles/core/src/transcription.rs)、[查询生成](server/app/src/infrastructure/db/projection.rs)、[查询测试入口](server/app/examples/render_query.rs)、[边界检查](tests/module_policy.py) |
| 同剧共享与多源补缺 | [片库和分集表读取](server/app/src/metadata/refresh/related.rs)、[逐字段补缺](server/metadata/providers/src/refresh/fallback.rs)、[外部编号核对和补充来源](server/metadata/providers/src/source/supplement/)、[离线回归](server/metadata/tests/unit/providers/refresh/workflow.rs) |
| 结构化存储与迁移 | [v38 建库基线](server/migrations/0038_initial.sql)、[Rust 查询结果](server/app/src/infrastructure/db/records.rs)、[元数据组装](server/app/src/infrastructure/db/catalog.rs)、[探测与音轨](server/app/src/infrastructure/db/probe.rs)、[采集快照](server/app/src/metadata/harvest/records.rs)、[查询参数](server/app/src/infrastructure/db/parameters.rs)、[升级至 v32](server/migrations/legacy/upgrade.sql)、[v33 至 v38 升级](server/migrations/legacy/upgrade_33_38.sql)、[迁移入口](server/app/src/infrastructure/db/mod.rs)、[v1 测试库](tests/fixtures/schema_v1.sql)、[结构一致性与数据迁移回归](tests/structured_migration.py)、[升级核对](docs/服务端管理.md#结构版本-28-至-38) |
| 运维与升级 | [诊断报告](server/app/src/monitoring/metrics/report.rs)、[管理页](web/src/features/overview/DiagnosticReport.tsx)、[迁移](server/migrations)、[收藏时序](server/app/src/user/shelf/favorite.sql) |
| 人物档案与同名收藏 | [接口](server/app/src/http/people.rs)、[TMDB 适配](server/metadata/providers/src/source/people.rs)、[本地作品匹配](server/app/src/metadata/people)、[Apple 人物页](apple/Sources/MyMediaKit/Shelf/PersonDirectory.swift)、[客户端测试](apple/Tests/MyMediaKitTests/PersonDirectoryTests.swift)、[接口回归](tests/movie_sets.py) |
| 原盘服务 | [接口与部署](docs/原盘服务.md)、[分段读取](server/app/src/media/discs/layout.rs)、[原生库读取](server/app/src/media/discs/native.rs)、[导航会话](server/app/src/playback/menu.rs)、[独立进程](server/disc)、[DVD 和 BD-J 联调](tests/optical.py) |
| 原盘与播放工具 | [UDF 读取](server/app/src/media/discs/udf.rs)、[主视频识别](server/app/src/media/discs)、[DVD 导航](server/app/src/media/discs/dvd.rs)、[原盘回归](tests/discs.py)、[动态 HDR 回归](tests/dynamic_hdr.py)、[调色](apple/Sources/MyMediaKit/Playback/PictureSettings.swift)、[字幕压缩包](apple/Sources/MyMediaKit/Playback/CaptionArchive.swift)、[轨道偏好](apple/Sources/MyMediaKit/Playback/TrackPreferences.swift) |
| 观看顺序与版本 | [关联查询](server/app/src/library/catalog/watch_order)、[观看顺序规则](server/metadata/core/src/ordering.rs)、[顺序和统计](apple/Sources/MyMediaKit/WatchOrder)、[版本推荐](apple/Sources/MyMediaKit/Versions) |
| 设备偏好和文件 | [服务端偏好](server/app/src/user/appearance)、[外观](apple/Sources/MyMediaKit/Appearance)、[离线已看](apple/Sources/MyMediaKit/Library/OfflineMarks.swift)、[源文件删除](apple/Sources/MyMediaKit/FileActions) |
| 多版本管理 | [分组与推荐](server/app/src/library/catalog/versions)、[局域网带宽估算](apple/Sources/MyMediaKit/Versions/NetworkSample.swift)、[设备条件](web/src/features/versions/VersionConditions.tsx)、[同剪辑对比](web/src/features/versions/VersionComparison.tsx)、[参数差异](web/src/features/versions/comparison.ts)、[技术参数格式](web/src/features/common/mediaFormat.ts)、[浏览器回归](tests/web_views/versions.py)、[集成测试](tests/versions.py) |
| 订阅自动处理 | [文件身份及目标语言迁移](server/migrations/legacy/upgrade.sql#L840)、[就绪判定](server/app/src/subscriptions)、[任务入队](server/app/src/ingestion/scanner/subtitles.sql)、[字幕变更](server/app/src/ingestion/scanner/sidecars.sql)、[电影自动匹配](server/metadata/providers/src/source/wikidata)、[中文剧名到 TVmaze](server/metadata/providers/src/source/wikidata/series)、[季号与条目对应](server/metadata/providers/src/source/wikidata/series/season.rs)、[中文分集简介](server/metadata/providers/src/source/wikipedia/chinese.rs)、[剧情和分集简介](server/metadata/providers/src/source/wikipedia)、[译文复核](server/translation/src/translate/proofread.rs) |
| 字幕语言与校时 | [语言标签](server/subtitles/core/src/language.rs)、[文本语言核对](server/subtitles/core/src/subtitle_text.rs)、[字幕规则](server/subtitles/core/src/captions)、[字幕任务](server/app/src/subtitles/process)、[采样](server/app/src/subtitles/process/timing)、[偏移判定](server/subtitles/core/src/timing)、[随片字幕迁移](server/migrations/legacy/upgrade.sql#L877)、[校时副本归档](server/app/src/ingestion/scanner/timing.rs) |
| 字幕核查与补全 | [任务、校时及服务适配](server/app/src/subtitles)、[画面核查版本](server/migrations/legacy/upgrade.sql#L354)、[管理入口](server/app/src/http/subtitles.rs)、[管理页](web/src/features/subtitles)、[测试](tests/subtitles.py)、[操作说明](docs/服务端管理.md#核实中文字幕) |
| 跳过片段 | [章节识别与策略](server/app/src/media/segments)、[本地标识与缓存](server/app/src/media/segments/community)、[IntroDB 和 TheIntroDB](server/metadata/providers/src/segments)、[全局设置](web/src/features/segments)、[跳过模式默认值](server/migrations/legacy/upgrade.sql#L348)、[集成测试](tests/segments.py) |
| 跨集音视频分析 | [队列](server/app/src/media/segments/analysis.rs)、[入队](server/app/src/media/segments/enqueue.sql)、[领取](server/app/src/tasks/background/claim.sql)、[分析任务](server/app/src/tasks/background/analysis.rs)、[采样](server/app/src/media/segments/fingerprint.rs)、[指纹及对齐](server/crates/media-fingerprint-core/src/lib.rs)、[对齐测试](server/tests/crates/media-fingerprint-core/tests.rs) |
| Apple 影视界面 | [首页与导航](apple/Sources/MyMediaKit/Shelf/MediaShell.swift)、[首页片单与收藏](apple/Sources/MyMediaKit/Shelf/ShelfLinks.swift)、[电影合集菜单](apple/Sources/MyMediaKit/MovieSets/MovieSetMenu.swift)、[iPhone 我的](apple/Sources/MyMediaKit/Shelf/PersonalLibrary.swift)、[观看设置](apple/Sources/MyMediaKit/Appearance/ViewingSettings.swift)、[分集加载](apple/Sources/MyMediaKit/Library/EpisodeLoading.swift)、[界面测试](apple/Tests/MyMediaKitTests/CinemaTests.swift)、[片单同步测试](apple/Tests/MyMediaKitTests/PlaylistSyncTests.swift)、[下载恢复测试](apple/Tests/MyMediaKitTests/DownloadRecoveryTests.swift) |
| 影视浏览与离线 | [媒体库分页](apple/Sources/MyMediaKit/Library/CatalogPages.swift)、[详情](apple/Sources/MyMediaKit/Library/ClipDetail.swift)、[详情头图](apple/Sources/MyMediaKit/Library/DetailHero.swift)、[收藏](apple/Sources/MyMediaKit/Shelf/FavoriteLibrary.swift)、[播放列表](apple/Sources/MyMediaKit/Shelf/PlaylistLibrary.swift)、[浏览测试](apple/Tests/MyMediaKitTests/CatalogPresentationTests.swift)、[请求复用测试](apple/Tests/MyMediaKitTests/RequestReuseTests.swift)、[下载测试](apple/Tests/MyMediaKitTests/DownloadSelectionTests.swift) |
| Apple 续播与片单筛选 | [估算用时和限时筛选](apple/Sources/MyMediaKit/Shelf/Continuing)、[片单队列](apple/Sources/MyMediaKit/Shelf/PlaylistBrowsing)、[片名与集号匹配](apple/Sources/MyMediaKit/Shelf/ClipPresentation.swift)、[续播测试](apple/Tests/MyMediaKitTests/ContinuingShelfTests.swift)、[片单测试](apple/Tests/MyMediaKitTests/PlaylistFilterTests.swift) |
| Apple 下载管理 | [下载状态和分页](apple/Sources/MyMediaKit/Downloads/Browsing)、[下载筛选测试](apple/Tests/MyMediaKitTests/DownloadQueryTests.swift) |
| 影视交互测试 | [首页和收藏](apple/Tests/MyMediaKitTests/ShelfInteractionTests.swift)、[首页刷新与恢复](apple/Tests/MyMediaKitTests/HomeRefreshTests.swift)、[影视库](apple/Tests/MyMediaKitTests/CatalogInteractionTests.swift)、[详情和版本](apple/Tests/MyMediaKitTests/DetailInteractionTests.swift)、[离线队列](apple/Tests/MyMediaKitTests/OfflineInteractionTests.swift)、[播放器](apple/Tests/MyMediaKitTests/PlayerInteractionTests.swift) |
| iPhone 系统集成 | [主屏幕小组件、控制中心、实时活动与灵动岛](apple/Phone/Live/Widget.swift)、[Spotlight 与离线索引](apple/Sources/MyMediaKit/Library/LibraryMirror.swift)、[活动管理](apple/Phone/Live/MediaActivity.swift)、[Siri 与快捷指令](apple/Phone/PhoneIntents.swift)、[客户端操作](apple/Sources/MyMediaKit/Phone/PhoneActions.swift)、[本机简介摘要](apple/Sources/MyMediaKit/Phone/MediaIntelligence.swift) |
| 播放与下载队列 | [选集](apple/Sources/MyMediaKit/Playback/PlaybackQueueView.swift)、[最近播放分片](server/app/src/playback/recent.rs)、[后台播放诊断](server/app/src/playback/live.rs)、[后台分段传输](apple/Sources/MyMediaKit/Downloads/BackgroundTransfer.swift)、[智能下载和存储管理](apple/Sources/MyMediaKit/Downloads/DownloadStorage.swift)、[下载回归](apple/Tests/MyMediaKitTests/DownloadSelectionTests.swift) |
| 影视播放控制 | [播放入口回归](apple/Tests/MyMediaKitTests/PlaybackEntryTests.swift)、[播放会话](apple/Sources/MyMediaKit/Playback/PlayerSession.swift)、[Mac 控件](apple/Sources/MyMediaKit/Playback/MacPlayerControls.swift)、[iPhone 控件](apple/Sources/MyMediaKit/Playback/PhonePlayerControls.swift)、[会话测试](apple/Tests/MyMediaKitTests/PlayerSessionTests.swift) |
| Apple 播放工具 | [跳过策略](apple/Sources/MyMediaKit/Playback/EpisodeSkips.swift)、[跳过测试](apple/Tests/MyMediaKitTests/SkipTests.swift)、[选轨](apple/Sources/MyMediaKit/Playback/TrackSelection.swift)、[在线外挂](apple/Sources/MyMediaKit/Playback/OnlineCaptions.swift) |
| 电影合集 | [来源](server/metadata/providers/src/source/collection.rs)、[归组与排序](server/app/src/library/catalog/collections)、[缺片订阅](server/app/src/subscriptions/collections)、[Web 合集海报](web/src/features/collections/CollectionCards.tsx)、[Apple 合集](apple/Sources/MyMediaKit/MovieSets)、[验证记录](docs/M4合集.md)、[管理页](web/src/features/collections)、[集成测试](tests/movie_sets.py) |
| 删除空间 | [共享区间估算](server/app/src/ingestion/files/space.rs)、[估算与限速测试](server/tests/app/ingestion/files/tests.rs) |
| 全片深检 | [按库共享带宽](server/app/src/media/bandwidth.rs)、[结构升级](server/migrations/legacy/upgrade.sql#L196)、[周期计划](server/app/src/ingestion/files/periodic.rs)、[解码与音画检查](server/app/src/ingestion/files/deep.rs)、[管理页](web/src/features/catalog/DeepChecks.tsx)、[异常筛选与导出](web/src/features/quality/DeepCheckResults.tsx)、[位置显示测试](web/tests/features/catalog/DeepChecks.test.ts)、[集成测试](tests/file_actions.py) |
| 作品与分集 | [作品聚合](server/app/src/library/catalog/series.sql)、[作品浏览](web/src/features/catalog/Works.tsx)、[常用筛选](web/src/features/catalog/savedFilters)、[分集核对](web/src/features/episodes)、[CSV 导出](web/src/features/common/csv.ts)、[分集回归](tests/web_views/episodes.py)、[旧链接跳转](web/src/routes/options.tsx)、[分页与选择验收](tests/catalog_works.py) |
| 管理概览 | [管理接口](server/app/src/http/manage/mod.rs)、[统计](server/app/src/monitoring/metrics/summary.sql)、[运行日志](server/app/src/monitoring/metrics/events.rs)、[版本检查](server/app/src/monitoring/updates)、[版本与兼容性提示](web/src/features/overview/Release.tsx)、[会话](server/app/src/playback/live.rs)、[播放缓存预算](server/migrations/legacy/upgrade.sql#L695)、[播放默认值](server/migrations/legacy/upgrade.sql#L667)、[数据库基线](server/migrations/0038_initial.sql) |
| 离线片库 | [增量查询](server/app/src/library/catalog/changes.rs)、[SwiftData 缓存](apple/Sources/MyMediaKit/Library/LibraryMirror.swift)、[界面回归](apple/Tests/MyMediaKitTests/LibraryViewRegressionTests.swift)、[本地查询](apple/Sources/MyMediaKit/Library/MirrorQueries.swift)、[存储与回放](apple/Sources/MyMediaKit/Library/MirrorStorage.swift)、[查询回归](apple/Tests/MyMediaKitTests/MirrorQueryTests.swift)、[离线浏览](apple/Sources/MyMediaKit/Library/CachedLibrary.swift)、[图片回收](apple/Sources/MyMediaKit/Library/MirrorImage.swift) |
| 首页、收藏与播放列表 | [服务端](server/app/src/user/shelf)、[收藏和片单查询](server/app/src/user/shelf/lists.sql)、[页面缓存](server/app/src/infrastructure/cache/reads)、[写入失效机制](server/migrations/legacy/upgrade.sql#L569)、[首页与目录索引](server/migrations/legacy/upgrade.sql#L598)、[Apple 界面与离线队列](apple/Sources/MyMediaKit/Shelf)、[海报和追番联测](tests/posters.py)、[Mac 图片与智能列表](apple/Tests/MyMediaKitTests/PosterRefreshTests.swift) |
| 入库查询与编辑、外部服务配置 | [catalog](server/app/src/library/catalog)、[services](server/app/src/infrastructure/services) |
| 媒体播放、观看进度与书签 | [playback](server/app/src/playback)、[viewing](server/app/src/user/viewing) |
| 数据库、缓存和监控 | [db](server/app/src/infrastructure/db)、[cache](server/app/src/infrastructure/cache)、[metrics](server/app/src/monitoring/metrics) |

Web 的 [routes](web/src/routes) 负责路由和 URL 参数，[Web 测试](web/tests)按源码目录组织，页面组件和辅助函数放在 [features](web/src/features) 的 `overview/`、`setup/`、`catalog/`、`episodes/`、`collections/`、`viewing/`、`search/`、`quality/`、`versions/` 和 `tasks/`。三端共用的接口定义位于 [contracts](contracts)，生成代码保持在原目录。

Mac 通过 [MacWelcome](apple/Sources/MyMediaKit/Status/MacWelcome.swift) 连接服务器。[MediaShell](apple/Sources/MyMediaKit/Shelf/MediaShell.swift) 管理导航，[CinemaHero](apple/Sources/MyMediaKit/Shelf/CinemaHero.swift) 绘制首页和详情页主图。

Apple 端的 [ConnectionView](apple/Sources/MyMediaKit/Status/ConnectionView.swift) 负责连接界面。[MyMediaKit](apple/Sources/MyMediaKit) 中的 `Library/`、`Status/` 和 `Tasks/` 分别存放媒体库模型、服务状态与客户端、扫描任务模型。播放器位于 `Playback/`。观看历史续播和 A–B 循环使用 [PlaybackOptions](apple/Sources/MyMediaKit/Playback/PlaybackOptions.swift) 中的播放位置和循环区间。

### Mac 本地预览

在 `apple/` 执行 `swift test --disable-automatic-resolution --no-parallel --filter measureMediaNavigationAndWarmLibraryLayout`，可查看 100 次缓存读取、片目去重和 SwiftUI 布局更新的耗时分布及超过 15 ms 的次数。该测试不包括屏幕呈现和网络。要单独测量实际片库请求、海报解码和缓存复用，请将 `MYMEDIA_UI_PROBE` 设为服务地址，`MYMEDIA_UI_QUERY` 设为能搜到海报的片名，改用过滤器 `measureCatalogAndPosterReuse`。可选的 `MYMEDIA_UI_OUTPUT` 指向已有目录，测试会将浅色和深色预览写入其中。详见 [MediaUITests](apple/Tests/MyMediaKitTests/MediaUITests.swift)。

执行 `bash deploy/package-macos.sh /path/to/output` 生成客户端 DMG。Mac 与 iPhone 共用 [Icon Composer 图标](apple/AppIcon.icon)，[Mac 图标编译脚本](deploy/compile-macos-icon.sh) 生成 Finder 小图标和分层资源并验证外观。执行 [package-local-server.sh](deploy/package-local-server.sh) 并传入同一输出目录生成本机服务端 ZIP。解压后使用 [start-local-macos.command](deploy/start-local-macos.command) 启动。环境要求和数据目录见[本机预览](deploy/local-macos.md)。

### 开发顺序

| 阶段 | 验收目标 |
|---|---|
| M1 | 从空库完成部署、配置、建库和扫描，服务中断后能恢复任务 |
| M2 | 自动增量入库、识别与刮削，支持人工纠错及目录离线保护 |
| M3 | 三种播放路径、观看历史和断线补交，跨端双向续播 |
| M4 | 海报墙、搜索、追番、缺集检查、电影合集和自定义片单 |
| M5 | 验证高规格音画、字幕、跳过片头片尾与 A-B 循环 |
| M6 | 离线下载、缓存浏览、重连同步和冲突处理 |
| M7 | 文件整理、完整性检查与经确认的清理 |
| M8 | 运行诊断、版本检查、性能回归与首版验收 |

详见[技术架构](docs/技术架构.md)和[开发里程碑](docs/开发里程碑.md)。

## 在本机试用

准备 PostgreSQL 专用空库及有建表权限的角色。本地扫描需有 ffprobe 和 ffmpeg，缩略图优先使用 vips，也可使用 cwebp 或支持 WebP 的 FFmpeg。使用 Rust stable、Node 24+、Bun 1.4.5，在仓库根目录执行以下命令。示例仅访问新建的测试目录。

```sh
git submodule update --init -- server/metadata server/subtitles server/organizer server/inspector server/subscriptions server/translation
mkdir -p deploy/media/movies
(cd web && bun install --frozen-lockfile && bun run build)
MYMEDIA_MEDIA_ROOT="$(cd deploy/media && pwd -P)" cargo run --locked --manifest-path server/Cargo.toml -p mymedia
```

1. 打开 http://127.0.0.1:8787/setup ，填写 PostgreSQL 连接信息。测试连接只读取版本信息。选择“初始化专用库”后才执行迁移并保存配置。已有配置由服务端管理。
2. 填写媒体库标题，选择媒体类型和元数据语言。点击“选择目录”浏览服务端挂载，勾选 1 至 32 个可读目录。禁止越界、符号链接及同库嵌套目录。
3. 选择“创建并扫描”。在“概览”的“最近任务”中点击库名查看扫描详情，可按状态暂停、继续、取消或重试。
4. 进入“设置”可选择跟随系统、浅色或深色，并修改服务器名称和缓存上限。并发数由服务端根据可用 CPU 自动设置。可查看 PostgreSQL 的配置位置和测试连接。“配置汇总”只列出已配置的外部服务名称。所有外部服务均通过环境变量接入，修改后重启进程或重建容器。
5. 在 Mac 上用 Xcode 27.2，执行 `cd apple && DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift run MyMedia`。iPhone 工程位于 [apple/Phone](apple/Phone)，需在 Xcode 中选定开发团队并完成签名。客户端会记住输入的服务地址并订阅最近扫描状态。Mac 和 iPhone 均可填写域名或 IP，例如 `https://media.example.com`、`http://nas.local:8787` 或 `192.168.1.10:8787`。省略协议时使用 HTTP，非标准端口需显式填写。反向代理可保留路径前缀，如 `https://media.example.com/mymedia`。为支持用户指定的 HTTP 域名，两端打包时放宽了应用级 ATS 限制。HTTP 明文传输仅建议用于可信网络，HTTPS 请使用系统信任的证书。服务端默认无认证，请勿直接暴露到公网。

## Apprise 通知

在集成服务设置 `MYMEDIA_APPRISE_URL` 和 `MYMEDIA_APPRISE_KEY`，分别指定 Apprise API 根地址和已有的配置密钥。可用 `MYMEDIA_APPRISE_TAG` 指定单个标签。通知默认关闭，按需将以下开关设为 `1`。

- `MYMEDIA_APPRISE_SUCCESS` 用于扫描完成或部分完成。
- `MYMEDIA_APPRISE_FAILURE` 用于扫描失败、字幕失败、深检异常和容量告警。
- `MYMEDIA_APPRISE_METADATA_FAILURE` 用于元数据采集失败、未匹配或映射冲突。

`GET /manage/apprise` 只返回配置状态和开关。`POST /manage/apprise` 仅接受 `{"action":"test"}`，会向已配置的渠道发送一条真实测试通知。

## 播放与续播

- 在 Apple 客户端的“连接与扫描”中检测服务地址。从首页选择媒体库、[设置海报墙](apple/Sources/MyMediaKit/Library/PosterSettings.swift)、[保存筛选为智能列表](apple/Sources/MyMediaKit/Library/CatalogFilters.swift)、[跨库搜索](apple/Sources/MyMediaKit/Library/CatalogSearch.swift)、[查看详情和分季选集](apple/Sources/MyMediaKit/Library/ClipInfo.swift)，可播放、继续观看或从头播放。局域网设备需要能访问服务器的地址，手机上的 127.0.0.1 指向手机自身。当前服务没有用户认证，只在可信网络使用。
- 在剧集详情点「查找分集」可直接定位集号或分集标题。「加入播放列表」支持从当前集起添加，也可只选未看完的集。收藏、下载、智能列表和播放列表的操作见[原生客户端找片与整理](docs/Apple双端交互规范.md#原生客户端找片与整理)。
- Mac 的单库页面可按片名拼音、评分、最近观看等排序，按国家或地区、语言、画质和音轨组合筛选。详见[筛选与排序说明](docs/M4进展.md#macos-单库排序和版本筛选)。
- iPhone 和 Mac 使用 AVPlayer、AVKit 和 AVFoundation。SwiftPM 只解析 Apple 的 SwiftProtobuf。网络调用由 [URLSession 客户端](apple/Sources/MyMediaTransport/ConnectTransport.swift)处理，不需要额外安装播放库。ISO 播放可切换可用标题和角度。详见[播放器验证](docs/播放器验证.md)。
- macOS 用 ⌘K 搜索，⌘1、⌘2、⌘3 分别打开首页、收藏和下载。可在 MyMedia 菜单检查更新，版本信息来自已连接的服务器。
- 本地 HLS 支持媒体库中的 UTF-8 `.m3u8` 和 `.m3u` 点播清单。保留相对目录结构，将清单和 TS 或 fMP4 分片一起放入媒体库。扫描时主清单和它引用的分片合为一个条目。多码率主清单选择带宽最高的音视频合一版本。支持单个初始化文件，要求有 `#EXT-X-ENDLIST`。不接受远程链接、跨父目录路径、符号链接、加密、独立音轨组或字节范围清单。此类条目仅支持在线播放，迁移时请整体移动目录后重新扫描。
- 裸流支持 `.m2v`、`.h264`、`.264`、`.h265`、`.265` 和 `.hevc`。没有容器时间轴时按画面包数和帧率估算时长，变帧率素材可能存在偏差。Apple 自动播放时生成兼容副本。
- MKV 在线自动播放时，客户端优先直读有索引的 1080p 及以下 H.264、双声道 AAC 或 HE-AAC 原片，由 VideoToolbox 硬解视频，AVAudioEngine 独立处理倍速声音。支持在 2× 时长按切到 3×，松手恢复。索引、编码或设备不支持时自动回到 AVPlayer，服务端按需换封装或转 AAC。下载、转流校时或遇到系统不支持的视频时，服务端用现有 FFmpeg [生成临时 MP4](server/app/src/playback/apple.rs)。H.264 和 HEVC 的常见配置保留视频轨，其余格式可能转为 H.264。生成整片需要额外空间，单次转换最多 540 秒，关闭会话后清理。旧的 MKV 下载需联网，在下载页选择「更新为兼容副本」。原片不变。
- Mac 支持画中画、离线拖动预览与单轨校时。全屏刷新率匹配默认关闭，开启后仅在显示器有同分辨率兼容模式时切换。
- MKV 缺失或无法使用 Cues 时，扫描器读取簇头和视频关键帧信息，将索引按文件版本写入派生缓存。首次入库可能较慢。清除缓存后需重建，原文件保持不变。
- 集中外挂字幕放在 `MYMEDIA_DATA_DIR/shared/subtitles/active/<媒体文件 ID>/`，例如 `zh-Hans.ass`、`en.srt`。默认监听集中字幕目录，变化后自动扫描所属媒体库。在线播放和离线下载也会保留视频旁及其字幕子目录中的同名外挂。参见[集中存放外挂字幕](docs/服务端管理.md#集中存放外挂字幕)。
- 服务端在播放和下载时按媒体库语言自动选择字幕，中文库同时参考简繁偏好，同等条件优先外挂。可在 Web 管理端的运行设置中关闭字幕或修改片尾操作，新会话生效。离线副本沿用下载时的配置。在线和离线外挂均支持 UTF-8 的 SRT、VTT、ASS 和 SSA。客户端用 [SwiftUI 绘制 ASS/SSA 常见样式](apple/Sources/MyMediaKit/Playback/StyledCaptions.swift)，支持字号、颜色、粗斜体、定位和移动，不完整支持卡拉 OK、矢量绘图和逐字特效。图形字幕支持 SUP 和配对的 IDX/SUB。MKS 由服务端提取支持的字幕轨。Web 管理端可发起中文核实、匹配与翻译任务。影片同目录同名前缀的独立音轨可在播放时切换。AVPlayer 切换音轨时会重新取流并保持进度。内嵌 ASS/SSA 由服务端 FFmpeg 的 subtitles 滤镜使用 libass 渲染，按每秒 8 帧叠加透明图层，保留定位、描边、颜色和运动。容器内置 Noto CJK 字体。本地 FFmpeg 缺少该滤镜时回退到 WebVTT 文字。其他文字字幕按 WebVTT 展示。PGS 和 DVD 位图字幕按每秒两帧叠加，画中画不含应用内字幕层。
- iPhone 从「我的」进入设置，Mac 使用侧栏底部齿轮或 ⌘,。首页「未观看」按作品展示未看完的电影和仍有未看完分集的剧集，每部剧定位到最早未看完的一集。片头片尾规则默认跟随 Web 管理端，也可在播放器中按作品调整。详情页选集后点主按钮播放，播放中可切换上一集、下一集，也可按季直接选集。
- 从作品海报或「最近入库」打开已全部看完的剧集，默认选中第一集可播放的正片，已看记录保留。还有分集没看完时，「最近入库」定位到卡片对应的分集。点分集搜索结果始终打开指定集。详见[各入口的选集规则](docs/Apple双端交互规范.md#入口和返回)。
- 在 iPhone 上点「继续观看」旁的「查看全部」，竖屏每行显示一张横版大卡片，横屏根据可用宽度排列。首页顶部自动轮播时，当前画面与下一张同步向左滑动。
- Mac 单击播放或暂停，双击切换全屏，右键打开快捷菜单，按 ? 查看快捷键。悬停或拖动进度条预览，向上拖离时间轴可精细定位。长按临时加速（默认 2 倍）。播放控制菜单提供倍速和定时关闭，原盘按需显示标题和角度选项。画面左侧可锁定和解锁播放控件。默认播放到 90% 标为已看，可在设置中修改。详情支持按单集、本季、之前各集或整部标记。
- 进度按服务地址暂存在客户端，播放中约每 3 秒更新，暂停和退出播放页也会记录。断线后自动重试。已有会话在数据库重启期间仍能读取原片。普通视频持续卡顿时尝试重建会话并保留当前位置，重试耗尽后可手动重新连接。离开局域网前可[下载到本机](docs/M6进展.md)。

### Mac 和 iPhone 快速选片

- 只剩半小时，可以在「继续观看 → 查看全部」选「30 分钟内」，再按预计用时排序。估算使用本机记住的作品倍速和续播回退秒数，只计算当前电影或单集。
- 在详情页点「查找分集」，输入 `S02E03` 或分集标题。只输入集号时按季列出同号分集。输入后按回车，只有一个结果才会跳转，选集不会开始播放。
- 在播放列表里选「未看」再点「只播未看」，按片单顺序播放筛选出的可播项目。「我的收藏」可以查找作品和演职员，按收藏时间或名称排序。
- 在媒体库「筛选与排序」中点铅笔，修改智能列表名称和条件。下载页可以把状态筛选与搜索组合使用，例如只找本机可播、还没看完的影片。详见[双端筛选规则](docs/Apple双端交互规范.md#查找与筛选)。

### iPhone 播放、下载与系统功能

- 底栏为首页、我的、搜索。从「我的 → 下载」管理本机副本。下载页可优先安排等待中的任务，存储管理按作品列出本机视频大小。清理前会确认，正在播放或下载的副本会保留。连播队列覆盖同一作品的全部本机分集。
- 在「我的 → 设置 → 播放」选择看完后自动下载同季后续 1、2、3 或 5 集。默认关闭。看完自动移除本地副本是独立开关。iPhone 同时传输两项，视频分段由系统后台会话处理，准备附件和开始后续任务仍需应用获得运行时间。强制退出后重新打开应用可从已确认的连续位置继续。
- 搜索结果和番剧列表共用海报网格，默认按名称排列，沿右侧首字母索引滑动可快速跳转。
- 横屏双击画面任意位置暂停或继续播放，连续点按快退、快进按钮累加秒数。横滑时顶部显示目标时间、总时长和变化秒数。双指轻点暂停或继续，捏合调整画面，中央下滑退出。长按加速时轻震一次。左侧上下滑动调屏幕亮度，退出时恢复原亮度，右侧上下滑动调系统音量。连播等待 5 秒，包括已看完的分集。可取消、立即播放或重播。默认最后一集播完返回，可在播放设置改为停留。支持系统画中画。服务端在停滞、持续低缓冲或连续丢帧时自动记录诊断，管理员可在概览查看。
- iPhone 默认使用系统“正在播放”，可通过锁屏、控制中心和耳机控制视频。锁屏时自动暂停，可手动继续。在「设置 → 播放 → 锁屏与灵动岛」可分别开启下载实时活动和额外的播放实时活动。后者默认关闭，开启后锁屏会多显示一张进度卡片。隐藏片名和海报同时适用于系统播放器和实时活动。
- Siri 与快捷指令提供「继续观看」「搜索媒体库」「查看下载」。作品详情的「智能摘要与提问」仅将当前片名、简介和问题交给设备端 Apple 智能模型。模型不可用时可在本机按关键词查找原文。
- 真机签名时给 MyMediaPhone 和 MyMediaLive 选择同一开发团队。应用图标使用 [Icon Composer](apple/AppIcon.icon) 的两层矢量播放键，分别渲染默认、深色、透明和着色外观。通过 App.xcconfig 的 MYMEDIA_BUNDLE_ID 配置主应用标识，扩展自动追加 .live。

## 自动入库与纠错

1. 在元数据服务通过 `MYMEDIA_TMDB_API_KEY` 指定 TMDB API Key 或读取令牌。Web 新建视频库自动按字段补全资料。自动匹配时，媒体库内的目录或文件名可用 `[tmdbid=810693]` 指定 TMDB 编号。路径中有多个不同编号时忽略这些标记。中文库优先采用匹配来源中的中文片名、简介、分集标题和分集简介，各字段独立回退，保留手动锁定的内容。片名、年份可能发送给 TMDB、Bangumi 或 TVmaze。公开资料可免凭据查询，电影未配置 TMDB 时保留本地识别。
2. 在“概览”点击媒体库封面，或打开 /catalog。展开“实时监听与扫描规则”，预览纳入与排除结果后再保存。规则按库生效，每行一项。最小时长和大小默认不限。
3. 在网格和列表间切换，按片名、文件路径、来源 ID 或状态筛选。点击条目可搜索候选、填写来源 ID、调整季集编号或编辑资料。勾选多个文件后用“编辑所选”统一纠正。单条可重刮本集、本季或整部，手改字段自动锁定。
4. 在“待核实缺失”中核对挂载和排除规则，恢复文件后重新扫描。确认缺失只隐藏记录，源视频始终保留。

集成服务按下表中的 `MYMEDIA_QBITTORRENT_*` 环境变量检查下载状态。集成服务提交订阅下载时使用 `QB_URL`、`QB_USER` 和 `QB_PASSWORD`。启用 qBittorrent 后，下载器返回的 content_path 须与服务端看到的路径一致。下载器无法查询时暂缓新增或变更文件并按扫描任务策略重试。没有下载器时，建议下载到库外再原子移入，避免写入长暂停被当成已完成。

## 扫描与故障恢复

- 在媒体库的“扫描计划与命名”中设置北京时间五段 Cron。例如 `0 3 * * *` 表示每天凌晨三点，`30 8 * * MON-FRI` 表示工作日早上八点半。星期使用英文缩写或星号。清空并保存即可停用。服务停机期间错过的多次触发合并为一次。只在空闲时启动的计划会等待其他扫描结束。
- 手动扫描可指定其他库的前置任务，前置成功后才开始。扫描页仅对可操作的任务显示复选框，批量操作只影响按钮标注的相应任务。任务按库去重。速度按本次运行计数估算，剩余时间参考上次完整扫描，首扫没有估计值。
- 暂停、租约过期和自动重试时复用任务 ID 和已完成目录的计数，从未完成目录开头继续。默认至少等待 10、20、40 秒再重试，实际启动还受队列影响。手动重试失败任务时从头计数。
- 设置 `MYMEDIA_AUTO_IMPORT=1` 后，启用以下写入操作。只在允许自动整理的服务器上开启。
  - 沿用旧目录模板的电影库中，已采集的散放番号影片入库满两分钟后，从文件名中提取唯一番号，文件名无番号时再检查父目录。按原文件名创建子目录并移动，识别到番号时移除开头的 `[域名]@` 或 `域名@`，保留清晰度和分段标记。已有跨目录整理规则优先。使用原文件操作检查、日志和撤销机制。
  - 对带有扩展属性 `user.media-subscriptions-root=1` 或普通标记文件 `.media-subscriptions-root` 的普通订阅目录也可单独开启 `MYMEDIA_AUTO_CAPTION_REVIEW=1`。目录事件、补扫和计划扫描发现的新视频按库语言自动补字幕。私密订阅需要额外显式选择 `MYMEDIA_PRIVATE_AUTO_CAPTIONS=1`。按番号向 Subtitle Cat 查询须再开启 `MYMEDIA_PRIVATE_SUBTITLECAT=1`，默认关闭。详见[字幕来源和翻译](docs/服务端管理.md#补全已确认缺失的字幕)。
  - 视频库扫描将匹配唯一、已稳定的外挂字幕原件校验归档至 `data/shared/subtitles/original/<文件 ID>/`。匹配库语言的可用字幕进入 `data/shared/subtitles/active/<文件 ID>/`，其他已辨认的外语字幕只保留归档。语言或归属不明、冲突和下载中的文件保留原位。系统生成的中文字幕按库设置转为简体或繁体。不会改写视频内封轨道。
  - 后台在没有播放时逐步补齐旧影片的轨道缓存，新影片扫描时写入。文件版本变化后重新探测。
- 在 Apple 客户端的作品详情中选择「更多 → 删除源文件」，先核对清单中的完整路径和关联附件。删除「整部作品」时，客户端会用完整分集列表核对清单。如果路径中的 TMDB 编号和详情页的作品分组导致删除范围不一致，客户端会停止操作。此时可用「批量选择版本」按路径逐个勾选，确认后永久删除。
- 在 Web 视频库文件列表勾选文件后，点「文件操作」可预览复制、移动、建立硬链接或永久删除。未勾选时仍可查看近期记录和预览撤销。「本集所有版本」遵循手动拆分和合并结果。删除前请分别核对源文件和附件的完整路径。
- 「整部作品」删除要求作品列表与详情页的分组一致。服务端在预览和执行时都会检查。若提示范围不一致，请核对路径中的 TMDB 编号、剧名和年份，或按路径勾选文件并使用「仅所选版本」。
- 浏览器按媒体库保存待核对的操作编号。若删除回执缺失、编号不符或完成数量不符，请先刷新近期操作，按编号核对记录和磁盘上的原路径。即使记录显示已完成，也不要直接重试。确认后可解除限制，重新预览。操作仍在执行或记录读取失败时不能解除限制。
- 在「设置 → 文件命名」为每个库保存[目录和文件名模板](docs/服务端管理.md#目录模板与附件)。勾选已有文件后可在「文件操作」中选择「按模板原地改名」，核对清单并确认后会改动磁盘文件。自定义模板也用于后续自动整理。
- 所有视频库默认整理监控、补扫和计划扫描发现的新文件。启用在线采集的中文电影、电视剧和番剧库先采集元数据，再用中文作品名整理。使用默认模板时，电影平铺为 `中文片名.扩展名`，电视剧和番剧按 `中文剧名/Season 02/中文剧名 S02E03.扩展名` 存放。作品名保留元数据中的标点，不另加年份或来源编号。首次建库和手动扫描不批量移动已有文件。设置 `MYMEDIA_AUTO_ORGANIZE=0` 可关闭入库整理。手动操作可在「设置 → 文件命名」选择「平铺到库根目录」。保存模板后使用文件操作预览、确认或撤销移动。资料目录独立于自动整理开关，按库和作品生成清单。迁移时同时备份 PostgreSQL、媒体和数据卷。
- 大约每 30 秒检查媒体库目录读写权限。离线期间保留记录，检测到全部目录恢复后自动补扫，已暂停和取消的任务不会被自动恢复。空挂载点如果仍可读，单凭目录检查无法判定掉盘。服务端按每个库的语言补全并翻译元数据。启用方法见 [DeepSeek 服务配置](docs/服务端管理.md#deepseek-自动匹配和翻译)。详见[文件与媒体库管理](docs/服务端管理.md)。

## 运行配置

| 环境变量 | 作用 |
|---|---|
| MYMEDIA_BIND | 默认 127.0.0.1:8787。无密码访问，仅在可信局域网使用 |
| MYMEDIA_WEB_DIR | 默认 web/dist，禁止覆盖数据目录。支持[独立发布 Web](docs/服务端管理.md#单独更新-web)，无需重启主服务 |
| MYMEDIA_DATA_DIR | 默认 data，保存 layout.json、config、libraries、private、shared、indexes、cache、runtime、exports 等 |
| MYMEDIA_CACHE_DIR | 默认数据目录下的 cache。只清理其 mymedia-derived 子目录下的普通文件。容器内需使用独立可写路径 |
| MYMEDIA_METADATA_URL、MYMEDIA_METADATA_TOKEN | 留空停用在线元数据查询。配置[独立元数据服务](docs/元数据服务.md)的根地址和访问令牌，重启生效。 |
| MYMEDIA_TMDB_API_KEY | TMDB API Key 或读取令牌。仅在元数据服务设置。 |
| MYMEDIA_IMDB_SYNC | 默认 1。有 IMDb 编号时每周更新评分与票数。设为 0 关闭。 |
| MYMEDIA_ANIME_SYNC | 默认 1。启动后每 24 小时检查一次 Bangumi 与 TMDB 的公开映射，设为 0 停止联网同步并保留已有数据。 |
| MYMEDIA_BANGUMI_TOKEN | Bangumi 个人访问令牌。仅在元数据服务设置。公开资料无需令牌。 |
| MYMEDIA_DISCOVERY_URL、MYMEDIA_DISCOVERY_TOKEN | 订阅查询服务内网根地址及令牌。 |
| MYMEDIA_SUBTITLES_URL、MYMEDIA_SUBTITLES_TOKEN | 字幕服务内网根地址及访问镜像和外部字幕资料所需的令牌。 |
| MYMEDIA_INTEGRATIONS_URL、MYMEDIA_INTEGRATIONS_TOKEN | 集成服务内网根地址及令牌。下载、通知、版本和自定义翻译的启用开关见[部署和验证](docs/服务间通信.md#部署和验证)。 |
| MYMEDIA_QBITTORRENT_ENABLED | 主服务设为 1 开启下载保护。启用后无法查询下载器时暂停相关文件操作。 |
| MYMEDIA_QBITTORRENT_URL | 集成服务使用的 qBittorrent Web UI 根地址。 |
| MYMEDIA_QBITTORRENT_USERNAME | 集成服务使用的 qBittorrent 用户名。允许免登录访问时，用户名和密码均留空。 |
| MYMEDIA_QBITTORRENT_PASSWORD | 集成服务使用的 qBittorrent 登录密码。 |
| MYMEDIA_VALKEY_MEMORY_BUDGET | 可选，候选缓存检查内存余量时使用的实例预算上限，单位为字节 |
| MYMEDIA_VALKEY_URL | 可选，格式为 `valkey://主机:6379/0`。仅接受内网或回环地址的 `valkey://` 连接，认证信息可写入连接串。手动探测使用 30 秒过期的专用键。设置 `MYMEDIA_CACHE_CANDIDATES=1` 后启用候选缓存 |
| MYMEDIA_DATABASE_URL | 可选 PostgreSQL 连接串，优先于 config/database.conf。建议使用专用数据库和角色。仅连接回环、内网或本地 Unix 套接字，详见[部署限制](docs/服务间通信.md#部署和验证) |
| MYMEDIA_SCAN_TIMEOUT_SECONDS | 每次扫描尝试的总时限，默认 3600 秒，范围 1–86400 秒 |
| MYMEDIA_SCAN_RETRIES | 扫描读取失败或超时后的自动重试上限，默认 3，范围 0–10，0 关闭 |
| MYMEDIA_SCAN_RETRY_SECONDS | 首次重试等待秒数，默认 10，范围 1–3600，随后逐次翻倍，上限 3600 秒 |
| MYMEDIA_SUBSCRIPTIONS_ENABLED | 设为 1 启用主服务的 PostgreSQL 订阅调度，新库默认暂停 |
| MYMEDIA_SUBSCRIPTIONS_STATE | 仅用于[导入旧状态](docs/影视订阅.md#启用和迁移)的绝对路径，导入后可移除 |
| MYMEDIA_NON_VIDEO | 默认关闭。设为 1 后启用[音乐与阅读预览](#音乐漫画和小说)，开放本地库建库、内容访问和进度同步 |
| MYMEDIA_MEDIA_ROOT | 服务端允许访问的媒体根目录，默认 /media |

升级前请备份 PostgreSQL 专用库和应用数据目录，按[数据卷和迁移](docs/服务端管理.md#数据卷和迁移)复制配置、托管字幕与图片。空库依次执行 [v38 建库基线](server/migrations/0038_initial.sql)、[v39 迁移](server/migrations/0039_module_facts.sql)、[v40 女优身份迁移](server/migrations/0040_av_actresses.sql)、[v41 订阅、片单与续作迁移](server/migrations/0041_acquisition.sql)、[v42 跨剪辑换版](server/migrations/0042_quality_switch.sql)、[v43 小说订阅](server/migrations/0043_novel_subscriptions.sql) 和 [v44 音乐与阅读进度](server/migrations/0044_local_media_progress.sql)，记录 `0 → 38 → 39 → 40 → 41 → 42 → 43 → 44`。原 v1 至 v43 库会自动[升级至 v44](docs/服务端管理.md#初始化与访问)，保留个人记录。早于原 v1 基线的开发库须用新空库初始化。重新扫描无法恢复观看记录、收藏和片单。详见[升级与回退](docs/服务端管理.md#初始化与访问)。

派生缓存按文件修改时间从旧到新淘汰，修改容量时立即检查，之后约每分钟检查一次。

向导通过 HTTP 提交配置，连接 PostgreSQL 时使用明文局域网传输。服务端将连接串保存在权限 0600 的文件中。限制数据目录的访问，避免将其纳入静态资源或版本库。若需更换连接，可在重启时显式指定 MYMEDIA_DATABASE_URL。请限制数据库和局域网访问范围。

**升级前请迁移外部服务凭据。** 先将所需地址和密钥填入相应进程的环境变量，详见 [Compose 示例](deploy/compose.yaml)。主服务不再读写 `mymedia.services` 和 `config/apprise.json`，留空也不会恢复旧配置。升级会保留已有记录和文件，请妥善保护其中的历史凭据。

## 构建与验证

```sh
(cd web && bun run generate && bun run build && bun run lint && bun run test)
(cd server && cargo fmt --all --check && cargo clippy --locked --workspace --all-targets -- -D warnings && cargo build --locked && cargo test --locked --workspace)
(cd apple && DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift test --disable-automatic-resolution)
docker-compose -f deploy/compose.yaml config --quiet
```

在 Mac 上验证完整 Release 测试包时，运行以下命令。仅本次构建为 `@testable import` 开启测试支持，保留 Release 优化。测试包会链接并渲染演职人员筛选表单，可检查 SwiftUI 选择器跨模块链接是否正常。

```sh
(cd apple && DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer xcrun swift test --disable-automatic-resolution -c release -Xswiftc -enable-testing)
```

### 独立服务与联测

使用 SHA-256 格式的 Git 仓库。编译片屿和构建主镜像需要元数据模块的 `providers` 和其余五个子模块的 `core`。订阅调度和跨请求状态由主服务管理。翻译可通过 ConnectRPC 调用独立进程。六个子模块各自维护依赖锁和测试。联测和 Compose 构建使用片屿记录的子模块提交，以保持服务端与调用端的契约一致。

```sh
git submodule update --init -- server/metadata server/subtitles server/organizer server/inspector server/subscriptions server/translation
cargo build --locked --manifest-path server/metadata/Cargo.toml
export MYMEDIA_TEST_METADATA_BIN="$PWD/server/metadata/target/debug/mymedia-metadata"
(cd server/subscriptions && cargo test --locked --all-targets)
(cd server/subscriptions && cargo test --locked --test metadata -- --ignored)
```

[元数据手册](https://guangl.github.io/mymedia-metadata/)、[订阅手册](https://guangl.github.io/mymedia-subscriptions/)和[翻译手册](https://guangl.github.io/mymedia-translation/)提供启动与调用示例。三个服务的公开仓库分别是 [mymedia-metadata](https://github.com/guangl/mymedia-metadata)、[mymedia-subscriptions](https://github.com/guangl/mymedia-subscriptions) 和 [mymedia-translation](https://github.com/guangl/mymedia-translation)。已有检出若仍指向本地仓库，先执行 `git submodule sync -- server/metadata server/subscriptions`，再按上面的命令检出锁定版本。

在各服务根目录运行 `bash ci/coverage.sh`。主服务的订阅流程和查询模块在 `server/acquisition` 目录联合验收，运行时验收需要 FFmpeg，完整覆盖率检查还需要 jq 和上面的元数据调试程序。[订阅覆盖率检查](server/acquisition/tests/coverage.rs)逐项核对生产源码、LLVM JSON 和 [Rust 场景](server/acquisition/ci/scenarios.json)，同时验证 `server/acquisition/coverage/subscriptions.lcov`。[元数据服务](server/metadata/README.md#验证)要求 LLVM 原始行、函数、分支、代码区域和泛型实例覆盖率分别达到 100%，并独立核对源码行、函数和分支。验收要求每个服务分别达到 100% 的执行行或语句、分支结果和登记场景覆盖率，Rust 同时核对函数。场景对应各仓库 `ci/scenarios.json` 中登记的用例。新增行为需补充场景和断言。任何一项缺失，验收命令均返回非零。

### 翻译服务联测

片屿用二进制 Protobuf 调用 [TranslationService.Translate](server/translation/src/rpc.proto)。[翻译服务](server/translation/README.md)独立运行，负责初译、校对和输出校验。主服务使用 [services.bin](server/app/services.bin) 生成客户端，编译主服务时无需编译翻译服务。升级时请同步更新调用端、主翻译服务和备用翻译服务。

在仓库根目录完成 Web 和 Rust 构建后，按以下步骤验证。联测需要 Docker、uv 和 FFmpeg，使用临时数据库和本地模拟模型，无需真实密钥。

```sh
git submodule update --init -- server/translation server/subtitles
cargo build --locked --manifest-path server/translation/Cargo.toml --target-dir server/translation/target
cargo build --locked --manifest-path server/subtitles/Cargo.toml --target-dir server/subtitles/target
python3 tests/startup.py
uv run --no-project --with 'psycopg[binary]' --with 'testcontainers>=4,<5' python tests/containers.py --suite deepseek
MYMEDIA_TEST_SUBTITLES_BIN="$PWD/server/subtitles/target/debug/mymedia-subtitles" \
  uv run --no-project --with 'psycopg[binary]' --with 'testcontainers>=4,<5' python tests/containers.py --suite subtitle_fallback
```

[启动检查](tests/startup.py)验证主程序拒绝旧翻译启动参数。[翻译联测](tests/deepseek.py)启动主服务和翻译服务，核对元数据、字幕、上下文、校对及各自的模型配置。默认使用 `server/translation/target/debug/mymedia-translation`，可用 `MYMEDIA_TEST_TRANSLATION_BIN` 指定另一份调试程序。发布版禁用模拟模型。

[字幕联测](tests/subtitle_fallback.py)检查不匹配的片源、故障恢复和私密媒体。指定 `MYMEDIA_TEST_SUBTITLES_BIN` 后，测试还会启动字幕和翻译调试程序，用本机模拟的字幕源和模型验证重试、校对、导出与播放。请使用调试版，发布版无法连接这些模拟端点。

[Linux CI](.github/workflows/ci.yml)检出锁定的子模块版本。[主服务覆盖率脚本](tests/server-coverage.sh)单独构建字幕和翻译程序，运行三进程联测并统计调用端覆盖率。翻译服务的[测试与覆盖率](server/translation/ci/coverage.sh)独立运行。更新契约时，检出全部服务子模块，运行 `python3 tests/service_contracts.py --write` 生成描述文件，再运行 `python3 tests/service_contracts.py` 和上述联测。

### 完整集成测试

使用 Docker、Chrome 和 uv 可复测并自动回收临时数据库。下列命令在仓库根目录执行，第一步需要已构建的 Web 静态资源、片屿和翻译服务调试程序。镜像自检无需外部数据库。

```sh
uv run --no-project --with 'psycopg[binary]' --with valkey --with 'testcontainers>=4,<5' --with playwright python tests/containers.py --browser
docker build -t my-media:m3 -f deploy/Dockerfile .
docker run --rm --network none my-media:m3 --check-images
uv run --no-project --with docker python tests/release.py
```

检查 iPhone 应用包时，在 `apple` 下使用完整 Xcode 工具链。以下命令不申请签名，不安装到设备。

```sh
export DEVELOPER_DIR=/Applications/Xcode.app/Contents/Developer
swiftlint lint --strict
xcrun swift-format lint --strict --recursive Sources/MyMedia Sources/MyMediaKit/{Appearance,Comics,Downloads,FileActions,Library,LocalMedia,MovieSets,Music,Novels,Phone,Playback,Shelf,Status,Subscriptions,Tasks,Versions,WatchOrder} Tests
xcrun xcodebuild -project Phone/MyMedia.xcodeproj -scheme MyMediaPhone -destination 'generic/platform=iOS' -disableAutomaticPackageResolution CODE_SIGNING_ALLOWED=NO build
```

修改 contracts 下的 proto 后，除了在 web 执行 generate，还需按 [Swift 生成配置](contracts/buf.swift.gen.yaml) 重新生成 [MyMediaAPI 协议模型](apple/Sources/MyMediaAPI/Generated)。Rust 构建会读取 system.bin。三端生成结果随仓库提交。

```sh
(cd apple && swift build --product protoc-gen-swift)
(cd contracts && PATH="$PWD/../apple/.build/debug:$PATH" ../web/node_modules/.bin/buf generate --template buf.swift.gen.yaml)
```

[分页回归](tests/catalog_paging.py)默认只检查分页行为和耗时。需要 PostgreSQL 执行计划时，对该测试设置 `MYMEDIA_EXPLAIN_PAGING=1`。

[集成服务](server/integrations/)的覆盖率检查可在仓库根目录运行 `(cd server/integrations && bash ci/coverage.sh)`。脚本使用 [回环测试](tests/service_egress.py) 验证 RPC 鉴权、下载器会话隔离、上游故障和传输大小限制，并分别核对集成服务和[主服务内网请求库](server/crates/peers/)的行、函数、分支、代码区域及泛型实例覆盖率。

集成测试需安装 psycopg 3。Apple 覆盖率还使用两个独立空库 `PEOPLE_TEST_URL` 和 `ORDER_TEST_URL`，分别联测人物与角色、观看顺序。将 MYMEDIA_TEST_DATABASE_URL 设为含主机、端口、用户和数据库名的完整 PostgreSQL URL，必须使用名为 mymedia_test 开头的全新隔离库。先执行 `python3 tests/outbox.py`，再执行 `python3 tests/m1.py` 验证空库并发初始化和旧开发库拒绝逻辑。测试会写入数据库，每次准备新库，禁止指向正式数据。在另一个全新的测试库上执行 `python3 tests/m2.py`，会用 FFmpeg 生成视频并在回环地址模拟来源。另建空库执行 `python3 tests/m3.py` 验证播放与续播，测试需要支持 libx264、libx265 和动态 HDR 帧探测的 FFmpeg。另建空库执行 `python3 tests/local_media.py` 验证四类本地媒体索引、分页和移动。服务运行无需 Python。

设置 MYMEDIA_TEST_URL 和 MYMEDIA_TEST_TASK 为运行中的测试服务地址和真实任务 ID 后执行 swift test，可核对状态、单条任务与服务端流。GET /healthz 返回进程存活状态，GET /metrics 提供 Prometheus 文本指标。

## 播放回归测试

[播放联测](tests/m3.py) 使用独立空库和 FFmpeg 生成的本地视频。设置 `MYMEDIA_SWIFT_PROBE=1` 后，脚本会启动原生播放器并核对 Swift Testing 的 xUnit 报告。关键用例被过滤、跳过、失败或未生成报告都会导致联测失败。完整的 Apple 覆盖率命令还会检查画布和手势用例。

| 场景 | 自动检查 |
| --- | --- |
| 内封字幕 | 48 秒 MKV 的第 0、12、24、36、47 秒窗口和回跳结果逐字比对，包括跨段、多行、重叠、短句和无字幕区间 |
| 连续拖动 | 在前一次跳转结束前再次跳转，核对 AVPlayer 实际时间、暂停状态、字幕轨和对应文本 |
| 音轨切换 | 切换失败保留原会话，恢复后重新获取字幕，核对暂停位置和字幕延迟 |
| 播放输入 | 在 Mac 窗口发送鼠标和方向键事件，检查锁定、松手提交进度、亮度、音量、长按快进和快退 |
| 全屏旋转 | 挂载 SwiftUI 画布，检查窗口反复改变大小时视图身份和画面边界。渲染黑白分区并采样四角，检查旋转方向 |
| 投放按钮 | 对 AVRoutePickerView 的手势协调器模拟按下、移出、移回、松开、取消和失败，检查按压反馈与弹窗状态 |

以下回归用例还检查操作中断后的数据和资源状态。测试只使用独立数据库和临时媒体文件。

| 场景 | 自动检查 |
| --- | --- |
| [扫描与播放并发](tests/m3.py) | 保留一路播放，每轮并发开关四个会话，断开请求后重新读取指定字节。逐轮核对剩余会话，并检查关闭后的旧地址失效 |
| [进度写入失败](tests/operations.py) | 注入数据库异常，核对播放进度整体回滚、原视频可继续读取、并发重试只生效一次 |
| [原盘导航](tests/optical.py) | DVD 菜单焦点、容量上限、会话回收和介质替换。蓝光检查范围读取与信任目录，[图层测试](tests/optical/overlay.c) 检查局部绘制、清除与 PNG 颜色。启用 BD-J 后额外验证交互 |
| [分集映射](tests/m2.py) | 续作跨篇章、播出日偏差、分集缺失与重复、人工指定的篇章冲突 |
| [文件操作](tests/file_actions.py) | 移动并撤销后检查条目身份、观看进度、字幕与音轨。另用 [Chrome](tests/web_views/files.py) 检查重复点击和响应丢失后按原编号核对结果 |
| [播放列表](apple/Tests/MyMediaKitTests/ShelfTests.swift) | 批量移除与远端改名同时发生，断网重启后保留合并结果并清除失效的当前影片 |
| [媒体库分页](apple/Tests/MyMediaKitTests/CatalogTests.swift) | 恢复滚动位置时遇到断网，保留原页面，重试后检查分页顺序、循环游标和缩短的结果集 |

播放联测默认运行 3 轮，Linux 覆盖率作业运行 50 轮。设置 `MYMEDIA_PLAYBACK_ROUNDS=100` 可验证 400 个短会话。达到 50 轮时，若最后三次常驻内存采样的最低值比最初三次的最高值多出 64 MiB，测试失败。这项检查用于发现明显增长，无法排除缓慢泄漏。

iPhone 作业优先运行兼容的 iPhone 模拟器。没有可用模拟器时，先编译模拟器测试包，再用 Mac Catalyst 执行 UIKit 测试。可在 `apple/` 目录运行以下命令。

```sh
xcodebuild -project Phone/MyMedia.xcodeproj -scheme PhonePlaybackTests -destination 'platform=macOS,variant=Mac Catalyst' CODE_SIGN_IDENTITY=- test
```

真机验收时打开竖屏锁定进入全屏，将手机左右旋转再解锁，确认系统菜单和画面方向一致、画面不反复翻转、播放不中断，退出后恢复原方向。拖动跨过正在显示的字幕后切换音轨，确认字幕与对白仍同步。按住投放按钮移出后松手，确认高亮消失且没有弹窗，再正常点按并取消投放。记录设备型号、系统版本和结果。自动测试不覆盖系统方向锁和真实接收设备。

## 行覆盖率

CI 用 [分组调度器](tests/coverage_suites.py) 将容器集成测试分为分页、目录、媒体、媒体库、存储和缓存六组。每组单独启动 PostgreSQL 与 Valkey，组内串行，同一数据库上的 outbox 先于 m1。独立的 PostgreSQL 服务同时按顺序运行 outbox 和 m1，验证另一版本的数据库。全部任务结束后才汇总覆盖率，失败组会显示在 Actions 作业摘要。可用 [分组测试](tests/test_coverage_suites.py) 检查测试列表。默认本地顺序执行，在下方命令前设置 `MYMEDIA_COVERAGE_WORKERS=6` 可复现 CI 的并行方式。

macOS 在检出后开始安装媒体依赖，同时恢复缓存、准备 Rust 测试服务和构建 Swift 测试包。依赖安装和构建均成功后才启动联测。SwiftPM 下载缓存按平台和依赖锁文件隔离，覆盖率测试包按 Xcode 构建版本、架构、源码、测试和构建配置精确匹配。只缓存构建产物，每次重新运行测试并采集覆盖率。播放联测结束后，独立的 Swift 离线测试与后续 Python 播放检查并行。两批 Swift 测试使用互补的筛选条件，各自串行运行，最后与人物、观看顺序测试合并覆盖率。iPhone 检查不生成 IDE 索引。

Linux 和 macOS 分别缓存 pip 下载的依赖包。浏览器测试通过 Playwright 使用 Runner 的 Chrome。Rust 测试服务按平台、编译器、源码、协议、迁移和构建配置精确匹配，Linux 覆盖率版本与 macOS 版本分开缓存。

日常开发在本地运行受影响的测试。推送到 `main` 或提交同仓库 PR 时，[Verify](.github/workflows/ci.yml) 只补充 Linux AMD64 验证。[任务选择脚本](tests/ci_scope.py) 比较推送前后的提交，PR 则比较目标分支基线和待验证的合并提交。无法读取差异时仍检查 Linux 镜像。

| 触发方式 | GitHub 执行的验证 |
| --- | --- |
| 日常推送或同仓库 PR 仅涉及 Apple、Web 或本地测试 | 跳过应用测试和镜像构建。纯 Apple 或 Web 推送不启动 Verify |
| 日常推送或同仓库 PR 涉及服务端、协议、镜像或容器运行测试 | 在 Docker 内构建 Web 和 Linux AMD64 服务端，检查 Compose 并在隔离容器中验证运行和监控 |
| 来自 fork 的代码 PR | 完整检查 Rust、Web、macOS、iPhone、Linux 镜像、两组 Linux 验收和三端覆盖率 |
| 手动运行 Verify | 完整检查，另加 macOS 扩展验收。仅在版本标签上勾选 `publish` 才会发布 |

日常验证不汇总覆盖率。完整检查只接受本轮实测数据，任务失败、意外跳过或缺少报告均会阻止通过。纯文档和网站改动跳过 Verify。[Community](.github/workflows/community.yml) 仅在外部 PR 或手动运行时检查链接、站点和工作流。网站仍由 Pages 独立部署。

全量检查中，服务端集成测试与 Web、Rust、iPhone 和 macOS 并行启动。[依赖准备脚本](tests/ci-deps.sh) 让 PostgreSQL 启动、系统包安装和浏览器检查与 Rust 缓存恢复并行，全部成功后再运行集成测试。浏览器覆盖率使用独立的插桩构建 `coverage/web`，与 Rust 编译并行，全部通过后再启动隔离测试。手动验收时，macOS 的七个场景使用独立数据库，最多三个场景并发。Swift 探针复用本轮覆盖率测试包，按顺序访问 SwiftPM 共享目录。完整检查的镜像构建和生产负载测试下载同一轮 Web 生产包（保留一天）。Linux 验收分为浏览器和媒体两组，各自在独立的 Linux Runner 上构建未插桩的调试版服务并使用独立的 PostgreSQL，与覆盖率测试并行。发布时，macOS 安装包也在独立的 Runner 上并行构建。两组验收和安装包构建都通过才能发布。BuildKit 跨轮复用镜像层，Rust 发布依赖按 Cargo 清单、锁文件和基础镜像缓存，每次提交重新编译项目代码。其他 Rust 作业各自缓存依赖。普通 Docker 构建仍从源码编译 Web。推送标签不会重复执行，正式发布需手动运行。`coverage` 作业要求 Rust、Web 和 Apple 的行覆盖率**各自至少达到 90%**。任一端低于门槛时，检查会列出未达标的端和各自还需覆盖的行数。项目加权总计仅供参考。各端直接比较整数，显示时才四舍五入。缺少任一端的结果或手写源文件没有覆盖数据时，检查失败。

- Rust 使用 cargo-llvm-cov 合并工作区单元测试和 Python 启动的服务进程，统计各 crate 的 `src`，排除各工程的 `tests/` 目录和 `#[cfg(test)]` 测试代码。
- Web 使用同一套 Istanbul 插桩合并 Vitest、Playwright 在 Chrome 中执行的 TS 和 TSX 语句起始行及分支。正式页面和场景测试共用 [组件主题及查询配置](web/src/AppProviders.tsx)。参见 [Vitest 配置](web/vitest.coverage.mjs)、[浏览器测试入口](web/tests/scenarios.jsx)、[场景入口](tests/web_scenarios.py)和[分模块浏览器回归](tests/web_views)。测试构建单独写入 `coverage/web`，发布构建和 Vitest 仍独立检查。
- Apple 使用 Xcode 的 llvm-cov 统计 macOS 上编译的 Swift 应用、共享库和 C 播放桥。iOS 测试单独运行，不计入 macOS 行覆盖率。各端都排除生成代码。

每次生成报告时，CI 摘要会单独列出服务端和 Apple 播放模块的行覆盖率，以及 Web 的 Istanbul 分支覆盖率。三端行覆盖率、两个播放模块的行覆盖率、[九个可复用库](docs/模块职责审计.md#可复用库的接口边界)各自的行覆盖率和 Web 分支覆盖率均需达到 90%。每个分支按源文件、分支编号和分支内路径合并，跨页面和测试组重复执行只计一次。分支数据需要重新生成全部浏览器报告。

从仓库根目录运行。先按上文安装 Web 依赖并完成常规构建。服务端需要 Docker、Chrome、FFmpeg、libvips 工具、Rust llvm-tools 和 cargo-llvm-cov。原盘覆盖测试另需 Clang、LLVM、[导航开发库及制盘工具](docs/原盘服务.md)。Python 环境需要 psycopg 3、testcontainers、valkey 和 playwright。Apple 测试需要完整 Xcode、支持 libx264、libx265 和动态 HDR 帧探测的 FFmpeg 和 psycopg 3。服务端、Apple 播放和人物联调分别使用独立的全新测试库。

```sh
rustup component add llvm-tools-preview
cargo install cargo-llvm-cov --locked --version 0.8.7
MYMEDIA_TEST_DATABASE_URL="$SERVER_TEST_URL" MYMEDIA_TEST_CHROME=1 MYMEDIA_TEST_BDJ=1 bash tests/server-coverage.sh
MYMEDIA_TEST_DATABASE_URL="$APPLE_TEST_URL" MYMEDIA_PEOPLE_TEST_DATABASE_URL="$PEOPLE_TEST_URL" \
  MYMEDIA_ORDER_TEST_DATABASE_URL="$ORDER_TEST_URL" \
  bash tests/apple-coverage.sh
python3 tests/check_coverage.py
```

将 `SERVER_TEST_URL`、`APPLE_TEST_URL`、`PEOPLE_TEST_URL` 和 `ORDER_TEST_URL` 设为上文要求的隔离库地址。与 CI 一致，原盘测试需设置 JDK 17 的 `JAVA_HOME`，并将 `LIBBLURAY_CP` 指向匹配本机 libbluray 的 `libbluray-j2se-*.jar`。最后一条命令读取本次检出目录中 `coverage/` 下的报告，列出各文件和各端覆盖率。修改代码后应重新生成报告。

## 容器

主服务容器默认仅接入内部网络。先按[服务间通信](docs/服务间通信.md)接入数据库，按需配置元数据、字幕、订阅查询和集成服务。将 MYMEDIA_MEDIA_PATH 设为已有媒体目录的绝对路径，默认使用 deploy/media。执行 `docker-compose -f deploy/compose.yaml up --build`。宿主机端口默认绑定回环地址，可用 MYMEDIA_HOST_IP 指定可信局域网地址。容器中使用 /media 下的路径。影片目录默认读写挂载，需允许 UID 65532 读取、写入和进入所选目录。仅用命名卷 mymedia-data 持久化 /var/lib/mymedia 下的应用配置、缓存、元数据和索引。容器根文件系统保持只读。数据库由外部提供。日常 CI 只验证。已发布版本缺少 GHCR 标签时，可从[正式归档恢复镜像](.github/workflows/restore-image.yml)。发布需手动指定已存在的正式版或候选版标签并勾选 publish，见[发布流程](docs/服务端管理.md#构建与发布)。

可选的 `translation` 容器从锁定的 [server/translation](server/translation) 子模块构建。启用方法、服务地址和凭据见[翻译服务配置](docs/服务端管理.md#deepseek-自动匹配和翻译)。

自托管部署需要手动更换镜像。移动和删除源文件依赖文件系统支持排他重命名，启用写权限前请阅读[操作限制](docs/M7进展.md)。

### 补充验收

- 运行 `tests/apple-coverage.sh` 时，除 `MYMEDIA_TEST_DATABASE_URL` 外，可将 `MYMEDIA_PEOPLE_TEST_DATABASE_URL` 和 `MYMEDIA_ORDER_TEST_DATABASE_URL` 分别指向独立的空测试库，追加人物、合集及观看顺序联调。CI 预编译后并行运行三个数据库套件，Swift 测试和各批次覆盖率保存共用一把锁，最后合并四份覆盖率数据。库名均以 `mymedia_test` 开头。
- `tests/release.py` 默认测试本地镜像 `my-media:m3`。可用 `MYMEDIA_TEST_IMAGE` 指定新镜像，`MYMEDIA_PREVIOUS_IMAGE` 指定可用的旧版镜像，在隔离环境建库、记录进度并换用新版。省略旧版时从头到尾使用待测镜像。测试不连接现有实例。
- 完整验证包含万条片库、实时日志及直放混合负载测试。测试步骤见[播放负载与恢复验收](#播放负载与恢复验收)。


### 播放负载与恢复验收

[局域网播放自动验收](docs/局域网播放自动验收.md)提供实机预检、冒烟、等时长对照和离线复核命令。

[三种路径拖动](tests/playback_paths.py)逐段核对原文件、解码时间戳、取消后的 HTTP 输出和子进程回收。[播放混合负载](tests/playback_load.py)使用 PostgreSQL 空库、FFmpeg、psycopg、PyAV 和 psutil，默认运行调试版。以下命令用 Release 构建，每 750 毫秒采样一次，基线 180 秒，混合 30 分钟。需先设置 `MYMEDIA_TEST_DATABASE_URL`，每轮使用不同的空测试库。

```sh
(cd server && cargo build --locked --release -p mymedia)
python3 tests/playback_load.py --release --samples 240 --seconds 180 --mixed-samples 2400 --mixed-seconds 1800 --check-budget
```

启用预算检查后，首帧和拖动 P95 必须同时满足绝对上限 1,500 / 800 毫秒、相对基线增长不超过 20%，且两阶段均不能有超过 250 毫秒的迟到帧。以解码帧时间和墙钟差值统计迟到，记录最慢请求及目标时间。显示输出、音频和真实网络需另测。CI 在共享机器只检查功能和记录数据。[发布条件测试](tests/publish_gate.py)用 PyYAML 读取工作流，模拟依赖作业结果、触发方式和分支或标签。

手动 Verify 在 macOS 上另用[临时 APFS 卷](tests/mount_recovery.py)验证卸载与重挂载。新增[扫描与恢复](tests/scan_load.py)、[三进程离线重连](tests/offline.py)、[海报与片单](tests/posters.py)及[深检与文件整理](tests/m7.py)。Mac 联调使用 [Apple 深检复核页](apple/Sources/MyMediaKit/FileActions/DeepReview.swift)，复核不会写入观看进度。所有文件操作只针对测试生成的媒体。

## 社区与许可

欢迎提交复现步骤、测试、文档和代码。请先阅读[贡献指南](CONTRIBUTING.md)和[行为准则](CODE_OF_CONDUCT.md)。维护者可参考[发布清单](.github/RELEASING.md)。

MyMedia 原创代码采用 [Apache License 2.0](LICENSE)。第三方库、字体、图标及媒体素材各自保留原许可，详见[第三方说明](THIRD_PARTY.md)。
