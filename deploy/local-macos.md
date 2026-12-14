# MyMedia 本机预览

适用于 Apple 芯片 Mac。服务端需要 PostgreSQL 的 initdb、pg_ctl、createdb、psql，另需 FFmpeg、FFprobe 和 libvips 的 vips 命令。客户端需要 macOS 27.2 或以上。可选 Homebrew 的 libmpv 供 Mac 播放器使用。

1. 把服务端 ZIP 解压到可长期写入的本机目录。保留 MyMedia-Server 文件夹。将测试电影放入其中的 media/movies 子目录。
2. 双击 start-local-macos.command。首次启动会在 runtime 中创建独立的 PostgreSQL 实例和空片库。数据库仅通过当前用户的专用 Unix 套接字连接。服务端只监听本机 127.0.0.1 的 8787 端口。
3. 在浏览器打开 [管理页](http://127.0.0.1:8787/setup)。以终端显示的媒体根目录为准，添加该目录下的 movies 子目录，选择本地来源，创建并扫描。
4. 从客户端 DMG 打开 MyMedia，首次连接使用预填的本机地址。已连接过其他服务器时，可从侧栏底部切换。媒体库支持按库浏览，按 ⌘K 开始搜索。
5. 使用期间保持服务端终端运行。按 Control-C 会停止当前服务和专用数据库，数据留在原目录。下次在相同文件夹启动即可。

如果媒体已挂载到本机，可在终端中指定媒体根目录，只需要为已有片库添加它的下级目录。

```bash
MYMEDIA_MEDIA_ROOT="/Volumes/Media" ./start-local-macos.command
```

本机预览不读取 NAS 服务端配置，也不替换现有数据库。runtime 内含片库、配置和观看记录，请勿删除、公开或用空目录覆盖。数据库主版本升级前需要备份并迁移数据。更换服务程序时保留原有 runtime 和 media 目录。客户端为本地签名的开发预览，尚未公证。
