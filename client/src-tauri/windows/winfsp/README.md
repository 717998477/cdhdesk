# WinFsp

把对方的盘挂成本机的盘符（`src/mount/windows.rs`）靠 [WinFsp](https://winfsp.dev/)：Windows 上的用户态文件系统框架，
带一个内核驱动和 launcher 服务。`winfsp` crate 负责调用它，但驱动和 launcher 服务必须由 WinFsp 自己的安装包装上。

- 版本：2.2.26323（GPL-3.0 + FLOSS 例外；自用、不分发）
- `winfsp.msi` 由 `client/scripts/fetch-winfsp.mjs` 在打包前下载到这里，`npm run tauri build` 会自动运行它
- `hooks.nsh`：为所有用户安装（安装程序已经提升了权限）时安静地装一次；已经装过（哪怕是别的版本）就不动它；
  仅为我安装、又没有管理员权限时装不了，跳过，用户第一次挂盘时会看到提示，可以到 winfsp.dev 下载安装

更新版本：改 `client/scripts/fetch-winfsp.mjs` 里的 `VERSION`、`URL`、`SHA256` 三处（用 `curl -L <URL> | sha256sum` 算），
删掉这里的 `winfsp.msi` 和 `winfsp.nsh`，重新打包。
