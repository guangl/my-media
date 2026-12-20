# 使用帮助

| 现象 | 优先检查 |
| --- | --- |
| 第一次启动找不到媒体 | 在 [setup](http://127.0.0.1:8787/setup) 初始化专用空库。容器内使用 /media 路径，确认挂载和 UID 65532 的读取权限 |
| Mac 能连，iPhone 连不上 | iPhone 上的 localhost 指向手机。检查局域网访问权限、服务器绑定和防火墙。使用局域网 IP 或域名并写明非标准端口 |
| 域名连接失败 | 写全协议和路径前缀，确认设备能解析域名。HTTPS 证书须匹配域名且受设备信任，反向代理需传递 API 和媒体请求 |
| 影片无法播放 | 检查播放信息、容器、视频编码和音轨。Mac 和 iPhone 使用 AVPlayer。需要准备兼容副本时请检查服务端临时空间和 FFmpeg |
| 更新后记录丢失 | 先检查连接的数据库和应用数据卷，暂停写入，保留备份。重新扫描无法恢复个人记录 |

进一步阅读[服务端管理](docs/服务端管理.md)、[播放说明](README.md#播放与续播)和[更新记录](CHANGELOG.md)。

仍有问题时，请[搜索已有 Issue](https://github.com/guangl/my-media/issues)，再[提交问题](https://github.com/guangl/my-media/issues/new/choose)。请提供版本、操作系统、步骤和脱敏日志。安全问题请[私下报告](SECURITY.md)。
