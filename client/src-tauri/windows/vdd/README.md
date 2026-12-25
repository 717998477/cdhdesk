# 虚拟显示器驱动（MttVDD）

随 Windows 安装包带着的虚拟显示器驱动：关屏补屏、多块虚拟屏、无线扩展屏和物理屏幕隔离都靠它，隐私屏保不需要它
（见 `src/host/virtual_display/`）。安装包把这几个文件放进安装目录的 `vdd\`，为所有用户安装时问用户要不要装，
装的时候运行 `airhand.exe --install-vdd`（见 `windows/hooks.nsh`）。

| 文件 | 说明 |
|---|---|
| `MttVDD.inf`、`mttvdd.cat`、`MttVDD.dll` | 驱动本身，原样取自发布包，**一个字节也不能改**（`mttvdd.cat` 是签过名的目录文件，里面有另外两个文件的哈希；`.gitattributes` 让 Git 不改换行符） |
| `LICENSE.txt` | 驱动的许可证（MIT） |

- 项目：Virtual Display Driver（MttVDD），<https://github.com/VirtualDrivers/Virtual-Display-Driver>，MIT 许可
- 版本：26.12.3 发布里的 `VirtualDisplayDriver-x64.Driver.Only.zip`（INF 里的 `DriverVer` 是 12/03/2026,26.12.3.103）。从这版起每块虚拟屏有独立的交换链处理线程（[上游 #482](https://github.com/VirtualDrivers/Virtual-Display-Driver/pull/482)）
- 发布包的 SHA-256：`9238068c6288e05445381e7bfb111d71e1a554d44f5f9293d5156d181c83c066`
- 签名：SignPath Foundation 的代码签名证书（GlobalSign 签发，有效期到 2027-09-08）。不是微软的签名：安装时 Windows 会问
  要不要安装这个发布者的设备软件；Windows 11 ARM64 只认微软签名的驱动，装不上（所以只带了 x64 的）

| 文件 | SHA-256 |
|---|---|
| `MttVDD.inf` | `2cb2bbf71a3174bc37e5e12be245eb8b767b6b3aac0ab2b36da55ccc61f943b9` |
| `mttvdd.cat` | `ee3501e3120210e16cf198b57cac55b23f4ad41a58f597199d99c47d6a5f5ac8` |
| `MttVDD.dll` | `b0e39e6ea01171f1dca7b047d09100400f40883ce6a4fe1b37eb80ac095d7828` |

## 更新

在 PowerShell 里（换成新版本的地址和哈希），核对发布包的 SHA-256 和签名之后再替换：

```powershell
$zip = "$env:TEMP\vdd.zip"
Invoke-WebRequest https://github.com/VirtualDrivers/Virtual-Display-Driver/releases/download/26.12.3/VirtualDisplayDriver-x64.Driver.Only.zip -OutFile $zip
(Get-FileHash $zip).Hash   # 和 GitHub 发布页上的 digest 对一下
Expand-Archive $zip "$env:TEMP\vdd" -Force
Get-AuthenticodeSignature "$env:TEMP\vdd\MttVDD.cat" | Format-List Status, SignerCertificate
signtool verify /pa /c "$env:TEMP\vdd\MttVDD.cat" "$env:TEMP\vdd\MttVDD.dll" "$env:TEMP\vdd\MttVDD.inf"
Copy-Item "$env:TEMP\vdd\MttVDD.inf", "$env:TEMP\vdd\MttVDD.cat", "$env:TEMP\vdd\MttVDD.dll" .
```

新版本的设置文件格式（`vdd_settings.xml`，Airhand 每次启用前自己写，见 `src/host/virtual_display/device.rs`）、
硬件 ID（`Root\MttVDD`）、注册表里设置文件的位置（`HKLM\SOFTWARE\MikeTheTech\VirtualDisplayDriver` 的 `VDDPATH`）
变了的话要跟着改。
