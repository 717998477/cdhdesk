# usbipd-win

“USB 设备重定向”把本机的 USB 设备共享给远程电脑（或反过来）时，导出设备的一端靠
[usbipd-win](https://github.com/dorssel/usbipd-win)；接收设备的一端用 usbip-win2 的 `usbip.exe`
（`client/scripts/fetch-usbip-win2.mjs`）。Airhand 会调用 `usbipd list/bind`，再在会话里转发 USB/IP 字节流。

- 版本：5.3.0（GPL-2.0，自用、不分发）
- `usbipd.msi` 由 `client/scripts/fetch-usbipd-win.mjs` 在打包前下载到这里，`npm run tauri build` 自动运行
- `hooks.nsh`：为所有用户安装（安装程序已提升权限）时装一次；已经装过（文件存在）就不动它；
  仅为我安装、又没有管理员权限时跳过，使用 USB 重定向时会提示需要管理员权限

更新版本：改 `client/scripts/fetch-usbipd-win.mjs` 里的 `VERSION`、`URL`、`SHA256`，删掉这里的
`usbipd.msi` 和 `usbipd.nsh`，重新打包。
