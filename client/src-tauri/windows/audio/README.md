# 虚拟声卡驱动（Scream）

没有声卡的机器（虚拟机、无头服务器最常见）上用来给被控端一块"能出声的"输出设备：Airhand 采集的是
默认输出设备的环回（见 `src/host/audio/wasapi.rs`），没有任何输出设备时环回打不开，控制端就听不到声音。

| 文件 | 说明 |
|---|---|
| `Scream.inf`、`Scream.sys`、`scream.cat` | 驱动本身，原样取自发布包，**一个字节也不能改**（`scream.cat` 是签过名的目录文件；`.gitattributes` 让 Git 不改换行符） |
| `devcon-x64.exe` | 微软的 `devcon`（WDK 里的设备安装工具），用来装这个不挂在总线上的（root 枚举）设备驱动 |
| `LICENSE.txt` | 驱动的许可证（MIT） |

- 项目：Scream（Virtual Audio Device），<https://github.com/duncanthrax/scream>，MIT 许可
- 版本：4.0 发布里的 `Install/driver/x64/`（`DriverVer` 是 09/17/2022,10.8.53.619）+ `Install/helpers/devcon-x64.exe`
- 发布包的 SHA-256：`fa33e25f9a46c61e4e0cd83362c51c3d2a45c6fe4091aad7507e240e40f1a520`
- 签名：Sectigo 的代码签名证书（时间戳在有效期内）。不是微软的签名：安装时 Windows 会问要不要安装这个发布者的设备软件
- 装法是 `devcon install Scream.inf *Scream`（发布包里的 `Install-x64.bat` 就是这样），见 `src/host/audio/virtual.rs`

| 文件 | SHA-256 |
|---|---|
| `Scream.inf` | `541c9ad90617c1bad01d0cade37778ce4ba657679328f0c5696ac35c6c9deea6` |
| `Scream.sys` | `2a904d9b09162beac9e975330f29712e009a710828e8cb6c63a6c2eff9152ce1` |
| `scream.cat` | `7154ae3ac1a65b1bcf400f1eedb3074c4c018b44a66e3230fc3943b02ceb0737` |
| `devcon-x64.exe` | `97cff42f8c0fe4fbdf991273159516bf78090625a933c3983ebd6f62284e329a` |
