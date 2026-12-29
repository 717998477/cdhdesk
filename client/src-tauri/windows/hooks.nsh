; Airhand 安装包的附加步骤：Tauri NSIS 模板的钩子（tauri.conf.json → bundle.windows.nsis.installerHooks）。
;
; 两种安装方式（tauri.conf.json 的 installMode 是 both，用 NSIS 的 MultiUser.nsh，结果在 $MultiUser.InstallMode）：
; * 为所有用户安装（AllUsers）：需要管理员权限，只能装在 Program Files 里（.onVerifyInstDir）。被控端作为系统服务运行，
;   锁屏、登录界面和 UAC 确认框也能控制（src/winsvc/mod.rs）；
; * 仅为我安装（CurrentUser）：不需要管理员权限，默认装到 %LOCALAPPDATA%\Programs，不能装在 Program Files、Windows 里。
;   没有系统服务，被控端在托盘进程里运行（src/winsvc/user.rs）。
;
; 选择安装方式（AirhandChooseMode）：
; * 已经装过：按原来的方式升级，不再询问（要换安装方式先卸载）。为所有用户装过、这次却没有管理员权限时，
;   说明一下，以管理员身份重新运行安装程序（普通账户要输入管理员密码）；
; * 没装过：管理员账户（MultiUser 让安装程序一启动就提升了权限）在安装方式页面上选，默认为所有用户安装；
;   普通账户看不到那个页面（MultiUser 直接按仅为我安装），先问一句：要为所有用户安装就以管理员身份重新运行。
; 卸载程序按自己所在的位置找出属于哪一份安装（un.AirhandBindUninstall），不信 MultiUser 按注册表猜的
; （普通账户卸载为所有用户安装的那份时它会猜成仅为我安装）；为所有用户安装的那份需要管理员权限，没有就以管理员身份重新运行。
;
; airhand.exe 的命令行（src/winsvc/mod.rs）：
; * 安装：复制完文件后运行 `--install`（注册系统服务，config.toml 里开启开机自动启动时才启动服务）或 `--install-user`
;   （记下安装位置，按 config.toml 设置登录时自动启动）；config.toml 不存在时新建；
; * 升级：复制文件之前运行旧版本的 `--stop`：停下这一份 Airhand（它的服务、托盘），否则 airhand.exe 正在使用，无法覆盖。
;   升级前本会话里开着托盘的话（它等着的命名事件 Local\Airhand.Quit 在），装好后以登录的用户的身份重新打开：
;   远程帮别人升级时，连接随之恢复；
; * 卸载：运行 `--uninstall`：删除这一份注册的服务、启动项、安装位置记录，让它的托盘退出。
; 卸载（不是升级）时还删除安装目录里程序运行时生成的文件（config.toml）、安装程序和 Tauri 记下的注册表项和应用数据目录
; （不管有没有勾选"删除应用程序数据"）、防火墙里为 airhand.exe 添加的规则、任务管理器"启动应用"里对它的启用 / 禁用记录
; （删掉 Run 项时系统不删它，留着的话重新安装后 Run 项还被"已禁用"挡着，见 src/winsvc/mod.rs 的 STARTUP_APPROVED_KEY）。
; 第一次安装（不是升级）时也删一次这条记录：以前的版本卸载时没删。升级时保留，那是用户在任务管理器里的选择。
;
; 升级时如果选择"先卸载旧版本"，旧版本的卸载程序由新的安装程序启动：安装程序启动时设置环境变量 AIRHAND_UPGRADE，
; 卸载程序继承了它，就保留 config.toml（控制码、服务器设置、控制台的"我的设备"）。直接卸载时没有这个变量，配置文件一起删除。
; 重新运行同一个版本的安装程序、在里面选"卸载 Airhand"是真的卸载：安装程序还把自己的版本放进 AIRHAND_INSTALLER_VERSION，
; 卸载程序看到和自己的版本一样，就照样全部删除。被动安装（/P）遇到同一个版本时会自动先卸载再装，那是重装，不传版本、保留配置。
; 这两个变量只给旧版本的卸载程序用（"已安装旧版本"页面上，复制文件之前），开始复制文件时（PREINSTALL）就清掉：
; 没有提升权限时 RunAsUser 直接 ShellExecute，之后由安装程序打开的 Airhand 会继承它们，它再启动卸载程序的话
; （仅为我安装的那份给为所有用户安装的那份让开时，见 src/winsvc/user.rs 的 step_aside），卸载就被当成了升级。
; airhand.exe 启动时也会去掉它们（src/winsvc/mod.rs 的 forget_installer_env）。
; 删除配置文件时服务已经停了（PREUNINSTALL），服务里"配置文件被删掉就重新生成"的检查不会再把它写回来。
;
; 虚拟显示器驱动（MttVDD，随包带在安装目录的 vdd\ 里，见 windows/vdd/README.md 和 src/host/virtual_display/）：
; 关屏补屏、无线扩展屏和物理屏幕隔离都靠它。只在为所有用户安装时有用（被控端是 SYSTEM，才能启用、停用它）：
; * 安装：Airhand 装过它（注册表里有记录）就升级；没装过、也没问过就问一次（不管答什么都记下问过了，升级时不再问）。
;   静默、被动安装不问、不装。装的时候 Windows 可能弹出"要安装这个设备软件吗"（驱动不是微软签名的），
;   所以用 ExecWait 在前台运行 `--install-vdd`（nsExec 会把窗口藏起来），在启动服务之前；
; * 卸载：确认页之前多一页（un.AirhandVddPage），勾选"同时删除虚拟显示器驱动"（默认不勾）。
;   Airhand 装的才问；静默、被动卸载和升级（AIRHAND_UPGRADE）时不问、留着。不管删不删，`--uninstall` 都先把它停用、
;   防窥撤下的显示器放回去。模板自己的确认页上加不了勾选框（它的 un.ConfirmShow 画了"删除应用程序数据"），
;   这个文件又在模板声明页面之前引入，所以这一页排在确认页前面。
;
; 虚拟 USB 设备的驱动 usbip-win2（它自己的安装程序，打包前由 scripts/fetch-usbip-win2.mjs 下载到 windows/usbip/，见那里的 README.md）：
; 控制端的键鼠、手柄和麦克风共用它；没装时键鼠走 SendInput。两种安装方式都能用（装好之后不要管理员权限）：
; * 这台电脑没装、是 x64 的 Windows 10 1903 以上：交互安装时问一次（不记住答案：当时没装的话，重新运行安装程序还会问，
;   这就是以后再装的办法）。静默、被动安装（自动更新）不问不装，命令行里有 /USBIP 就不问直接装；
; * 装的时候解压到临时目录，很安静地运行它（只装驱动和命令行工具，不重启）。它要管理员权限：安装程序没有提升权限时
;   （普通账户仅为我安装）它自己弹出 UAC 确认。在启动服务、托盘之前装，被控端一开始就看得到；
; * 已经装了（不管是谁装的、哪个版本）不动它；卸载 Airhand 时也不动：它是单独的程序，在“设置 → 应用”里卸载；
; * 打包时没有它的安装程序（本机构建时下载不了）：安装包不带它，也不问。
;
; 这个文件在模板的大部分定义之前引入：模板的 ${UNINSTKEY} 这些还没定义、语言还没加载，$MultiUser.InstallMode 也还没声明。
; 所以这里的函数用不了它们（插在安装、卸载步骤里的 NSIS_HOOK_* 宏展开得晚，可以用），LangString 直接用语言 ID
; （2052 简体中文、1033 英语，和 tauri.conf.json 的 languages 对应）。

; 和模板的 UNINSTKEY 一样（${PRODUCTNAME} 是 Airhand）
!define AIRHAND_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\Airhand"
!define AIRHAND_RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"
; 和 src/winsvc/user.rs 一样：仅为当前用户安装时记下安装位置的地方。不分大小写的话它也是模板的 ${MANUKEY}，只删自己的值
!define AIRHAND_USERKEY "Software\Airhand"
; 和 src/winsvc/mod.rs 的 STARTUP_APPROVED_KEY 一样：任务管理器"启动应用"里对 Run 项的启用 / 禁用记录，值名和 Run 里的一样。
; HKLM 的 Run 项记在 HKLM 下，HKCU 的记在 HKCU 下，所以和 Run 项一样按 SHCTX 删
!define AIRHAND_STARTUPKEY "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"
; 和 src/host/virtual_display/device.rs 的 RECORD 一样：Airhand 装的虚拟显示器驱动（Instance）、问过用户了（Asked，只有安装包用）
!define AIRHAND_VDDKEY "Software\Airhand\VirtualDisplay"

!include nsDialogs.nsh
!include WinVer.nsh

; usbip-win2 的安装程序（见文件开头）：下载好了才带上。usbip-win2.nsh 里是它的版本 AIRHAND_USBIP_VERSION
!if /FileExists "${__FILEDIR__}\usbip\usbip-win2-setup.exe"
  !if /FileExists "${__FILEDIR__}\usbip\usbip-win2.nsh"
    !include "${__FILEDIR__}\usbip\usbip-win2.nsh"
    !define AIRHAND_USBIP_SETUP "${__FILEDIR__}\usbip\usbip-win2-setup.exe"
  !endif
!endif
; WinFsp（把对方的盘挂成本机的盘符要的组件，见 src-tauri/windows/winfsp/README.md）：下载好了才带上
!if /FileExists "${__FILEDIR__}\winfsp\winfsp.msi"
  !if /FileExists "${__FILEDIR__}\winfsp\winfsp.nsh"
    !include "${__FILEDIR__}\winfsp\winfsp.nsh"
    !define AIRHAND_WINFSP_MSI "${__FILEDIR__}\winfsp\winfsp.msi"
  !endif
!endif
; WinFsp 的卸载信息（它的 MSI 写的）：有就是装了
!define AIRHAND_WINFSP_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\WinFsp"

; usbipd-win（USB 设备重定向导出设备的一端，见 src-tauri/windows/usbipd/README.md）：下载好了才带上
!if /FileExists "${__FILEDIR__}\usbipd\usbipd.msi"
  !if /FileExists "${__FILEDIR__}\usbipd\usbipd.nsh"
    !include "${__FILEDIR__}\usbipd\usbipd.nsh"
    !define AIRHAND_USBIPD_MSI "${__FILEDIR__}\usbipd\usbipd.msi"
  !endif
!endif

; usbip-win2 的卸载信息（它的 Inno Setup 安装程序的 AppId）：有就是装了
!define AIRHAND_USBIP_UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\{199505b0-b93d-4521-a8c7-897818e0205a}_is1"

; 1：有管理员权限（安装 / 卸载程序已经提升了权限）
Var AirhandAdmin
; 已经装过的那一份（卸载时：卸载程序所属的那一份）：AllUsers / CurrentUser / 空
Var AirhandExisting
; 1：升级前本会话里开着托盘，装好后重新打开
Var AirhandRelaunch

; 安装方式页面（MultiUser.nsh）上的说明：写清楚两种方式的区别
LangString AirhandModeTop 2052 "为所有用户安装：Airhand 作为系统服务运行，锁屏、登录界面和 UAC 确认框也能被远程控制，开机后不用登录就能连上。$\r$\n$\r$\n仅为我安装：不需要管理员权限，但上面这些都不行，以管理员身份运行的窗口也只能看、不能操作。"
LangString AirhandModeTop 1033 "For all users: Airhand runs as a system service, so the lock screen, the sign-in screen and UAC prompts can be controlled too, even before anyone signs in.$\r$\n$\r$\nJust for me: no administrator rights needed, but none of the above, and windows running as administrator can only be viewed."
LangString AirhandModeAllUsers 2052 "为所有用户安装（推荐）"
LangString AirhandModeAllUsers 1033 "Install for all users (recommended)"
LangString AirhandModeCurrentUser 2052 "仅为我安装"
LangString AirhandModeCurrentUser 1033 "Install just for me"
!define MULTIUSER_INSTALLMODEPAGE_TEXT_TOP "$(AirhandModeTop)"
!define MULTIUSER_INSTALLMODEPAGE_TEXT_ALLUSERS "$(AirhandModeAllUsers)"
!define MULTIUSER_INSTALLMODEPAGE_TEXT_CURRENTUSER "$(AirhandModeCurrentUser)"
!define MULTIUSER_PAGE_CUSTOMFUNCTION_PRE AirhandModePagePre

; 普通账户、没装过：问要不要为所有用户安装
LangString AirhandAskAllUsers 2052 "要为所有用户安装 Airhand 吗？$\r$\n$\r$\n为所有用户安装（推荐）：Airhand 作为系统服务运行，锁屏、登录界面和 UAC 确认框也能被远程控制。需要输入管理员密码。$\r$\n$\r$\n仅为你安装：不需要管理员权限，但上面这些都不行，以管理员身份运行的窗口也只能看、不能操作。$\r$\n$\r$\n选“是”为所有用户安装，选“否”仅为你安装。"
LangString AirhandAskAllUsers 1033 "Install Airhand for all users?$\r$\n$\r$\nFor all users (recommended): Airhand runs as a system service, so the lock screen, the sign-in screen and UAC prompts can be controlled too. Needs an administrator password.$\r$\n$\r$\nJust for you: no administrator rights needed, but none of the above, and windows running as administrator can only be viewed.$\r$\n$\r$\nChoose Yes to install for all users, No to install just for you."
; 普通账户、为所有用户装过
LangString AirhandUpgradeNeedsAdmin 2052 "这台电脑已经为所有用户安装了 Airhand，升级或重新安装需要管理员权限。$\r$\n$\r$\n点“确定”后按提示输入管理员密码。"
LangString AirhandUpgradeNeedsAdmin 1033 "Airhand is installed for all users on this computer, so upgrading or reinstalling it needs administrator rights.$\r$\n$\r$\nClick OK, then enter an administrator password when asked."
LangString AirhandNoAdmin 2052 "没有获得管理员权限，安装程序将退出。"
LangString AirhandNoAdmin 1033 "Didn't get administrator rights, Setup will exit."
LangString AirhandUninstallNeedsAdmin 2052 "卸载为所有用户安装的 Airhand 需要管理员权限。"
LangString AirhandUninstallNeedsAdmin 1033 "Uninstalling Airhand installed for all users needs administrator rights."
LangString AirhandUserFailed 2052 "无法完成 Airhand 的安装（$0），Airhand 不能运行。"
LangString AirhandUserFailed 1033 "Can't finish installing Airhand ($0), it won't run."
LangString AirhandServiceFailed 2052 "无法安装 Airhand 系统服务（$0），本机将不能被远程控制。"
LangString AirhandServiceFailed 1033 "Can't install the Airhand system service ($0), this computer can't be controlled remotely."

; 虚拟显示器驱动（见文件开头）
LangString AirhandAskVdd 2052 "要安装虚拟显示器驱动吗？$\r$\n$\r$\n装上之后：$\r$\n• 可以把手机、平板等用作这台电脑的无线扩展屏；$\r$\n• 这台电脑的显示器关了电源（或者没接显示器）也能被远程控制；$\r$\n• 防窥时可选物理屏幕隔离，连锁屏和 UAC 提示也能隐藏。隐私屏保不需要这个驱动。$\r$\n$\r$\n驱动来自开源项目 Virtual Display Driver（MIT 许可），平时停用着，不显示任何东西。Windows 可能会问是否安装发布者为$\"SignPath Foundation$\"的设备软件，请选择安装。$\r$\n$\r$\n以后也可以以管理员身份运行 airhand.exe --install-vdd 安装；卸载 Airhand 时可以选择一起删除。"
LangString AirhandAskVdd 1033 "Install the virtual display driver?$\r$\n$\r$\nWith it:$\r$\n• a phone or tablet can act as a wireless second display for this computer;$\r$\n• this computer can be controlled remotely even when its monitor is switched off (or there's no monitor);$\r$\n• you can choose physical display isolation to hide even the lock screen and UAC prompts. The privacy screen doesn't need this driver.$\r$\n$\r$\nThe driver comes from the open-source Virtual Display Driver project (MIT license) and stays disabled, showing nothing, until it's needed. Windows may ask whether to install device software from $\"SignPath Foundation$\": choose Install.$\r$\n$\r$\nYou can also install it later by running airhand.exe --install-vdd as administrator, and remove it when uninstalling Airhand."
LangString AirhandVddFailed 2052 "没能安装虚拟显示器驱动：显示器关了电源时不能远程控制，也不能使用无线扩展屏和物理屏幕隔离。$\r$\n$\r$\n以后可以以管理员身份运行 airhand.exe --install-vdd 重试。"
LangString AirhandVddFailed 1033 "Couldn't install the virtual display driver: wireless second display, remote control with the monitor off and physical display isolation aren't available.$\r$\n$\r$\nYou can retry later by running airhand.exe --install-vdd as administrator."
LangString AirhandVddForeign 2052 "这台电脑已经装有别的程序（例如 Sunshine）在用的 Virtual Display Driver。Airhand 不改动它，所以不能使用物理屏幕隔离，显示器关了电源时也不能远程控制。"
LangString AirhandVddForeign 1033 "Another program (Sunshine, for example) already uses a Virtual Display Driver on this computer. Airhand leaves it alone, so physical display isolation isn't available and this computer can't be controlled while its monitor is off."
LangString AirhandVddReboot 2052 "虚拟显示器驱动已更新。安装完成后请重新启动一次 Windows，重启后驱动才能正常创建虚拟屏。"
LangString AirhandVddReboot 1033 "The virtual display driver was updated. Restart Windows once after installation finishes so the driver can create virtual displays."
LangString AirhandVddPageTitle 2052 "虚拟显示器驱动"
LangString AirhandVddPageTitle 1033 "Virtual display driver"
LangString AirhandVddPageSubtitle 2052 "选择是否一起删除"
LangString AirhandVddPageSubtitle 1033 "Choose whether to remove it too"
LangString AirhandVddPageText 2052 "安装 Airhand 时装了虚拟显示器驱动（Virtual Display Driver），无线扩展屏、显示器关了电源时的远程控制和物理屏幕隔离用的就是它。$\r$\n$\r$\n它平时停用着，不显示任何东西。留着的话，以后重新安装 Airhand 时不用再装；也可以之后在设备管理器的$\"显示适配器$\"里卸载它。"
LangString AirhandVddPageText 1033 "The virtual display driver (Virtual Display Driver) was installed with Airhand: wireless second display, remote control while the monitor is off and physical display isolation use it.$\r$\n$\r$\nIt stays disabled and shows nothing. If you keep it, reinstalling Airhand later won't need to install it again; you can also uninstall it later under $\"Display adapters$\" in Device Manager."
LangString AirhandVddRemove 2052 "同时删除虚拟显示器驱动"
LangString AirhandVddRemove 1033 "Also remove the virtual display driver"

; 虚拟 USB 设备的驱动 usbip-win2（见文件开头）
LangString AirhandAskUsbip 2052 "要安装虚拟 USB 设备驱动 usbip-win2 吗？$\r$\n$\r$\n装上后，Windows 会把远程键鼠识别为 USB 键盘和鼠标。不装也能用普通的远程键鼠输入。$\r$\n$\r$\n这台电脑要接收远程手柄、麦克风和摄像头，或把远程画面输出给本机 OBS 等软件，需要这个驱动。$\r$\n$\r$\nusbip-win2 是免费的开源 USB/IP 驱动（BSD 许可，有微软的签名），随安装包带着，作为单独的程序装上，以后可以在$\"设置 → 应用$\"里卸载。安装时这台电脑的 USB 设备（键盘、鼠标等）会断开一两秒再恢复；usbip-win2 建议装好后重新启动一次电脑。$\r$\n$\r$\n现在不装的话，以后重新运行 Airhand 的安装程序会再问。"
LangString AirhandAskUsbip 1033 "Install the virtual USB device driver usbip-win2?$\r$\n$\r$\nWith it, Windows sees the remote keyboard and mouse as USB devices. Ordinary remote keyboard and mouse input also works without it.$\r$\n$\r$\nThis computer needs the driver to receive remote gamepads, microphones and cameras, or to make the remote screen available to local apps such as OBS.$\r$\n$\r$\nusbip-win2 is a free, open-source USB/IP driver (BSD license, signed by Microsoft). It's shipped with this installer and installed as a separate program, which you can remove under Settings → Apps. While it installs, this computer's USB devices (keyboard, mouse…) disconnect for a second or two; usbip-win2 recommends restarting the computer afterwards.$\r$\n$\r$\nIf you skip it now, running the Airhand installer again asks again."
LangString AirhandUsbipNeedsAdmin 2052 "安装它需要管理员权限：Windows 会请你确认（普通账户要输入管理员密码）。"
LangString AirhandUsbipNeedsAdmin 1033 "Installing it needs administrator rights: Windows will ask you to confirm (other accounts need an administrator password)."
LangString AirhandUsbipFailed 2052 "没能安装 usbip-win2（$0），这台电脑暂时不能使用虚拟 USB 手柄、麦克风和摄像头。$\r$\n$\r$\n以后可以重新运行 Airhand 的安装程序再装，或者从 github.com/vadimgrn/usbip-win2/releases 下载安装。"
LangString AirhandWinFspFailed 2052 "没能安装 WinFsp（$0），这台电脑暂时不能把对方的盘挂成盘符；以后可以重新运行 Airhand 的安装程序，或者从 winfsp.dev 下载安装。"
LangString AirhandWinFspFailed 1033 "Couldn't install WinFsp ($0), so this computer can't mount the other side's disks as drive letters for now; run the Airhand installer again later, or install it from winfsp.dev."
LangString AirhandUsbipdFailed 2052 "没能安装 usbipd-win（$0），这台电脑暂时不能共享 USB 设备给远程电脑。$\r$\n$\r$\n以后可以重新运行 Airhand 的安装程序再装，或者从 github.com/dorssel/usbipd-win 下载安装。"
LangString AirhandUsbipdFailed 1033 "Couldn't install usbipd-win ($0), so this computer can't share USB devices with a remote computer for now.$\r$\n$\r$\nYou can run the Airhand installer again later, or install it from github.com/dorssel/usbipd-win."
LangString AirhandUsbipFailed 1033 "Couldn't install usbip-win2 ($0). Virtual USB gamepads, microphones and cameras are unavailable for now.$\r$\n$\r$\nYou can run the Airhand installer again later, or install it from github.com/vadimgrn/usbip-win2/releases."

; 选择安装目录的页面：说明两种方式各能装在哪里（不符合时"下一步"不能点，见 .onVerifyInstDir）
LangString AirhandDirTop 2052 "为所有用户安装时只能装在 Program Files 里：Airhand 作为系统服务运行，别的位置普通用户可能改得了它的程序。仅为我安装时不能装在 Program Files 或 Windows 文件夹里：设置要保存在程序旁边。"
LangString AirhandDirTop 1033 "For all users, Airhand must be in Program Files: it runs as a system service, and elsewhere ordinary users might be able to change it. Just for you, it can't be in Program Files or the Windows folder: its settings are saved next to it."
!define MUI_DIRECTORYPAGE_TEXT_TOP "$(AirhandDirTop)"

; 安装了 26.x 虚拟屏驱动后，Win10 需要重启一次才能把 PnP 版本缓存刷新掉；安装完成时提醒用户
!macro AirhandVddRebootNotice
  Push $0
  ReadRegStr $0 HKLM "${AIRHAND_VDDKEY}" "DriverRealVersion"
  ${If} $0 != ""
    ${IfNot} ${Silent}
    ${AndIf} $PassiveMode <> 1
      MessageBox MB_OK|MB_ICONINFORMATION "$(AirhandVddReboot)"
    ${EndIf}
  ${EndIf}
  Pop $0
!macroend

; ───────────────────────────── 安装程序 ─────────────────────────────

; 安装程序的界面初始化时（在安装方式页面、"已安装旧版本"页面之前）调用
!define MUI_CUSTOMFUNCTION_GUIINIT AirhandGuiInit
Function AirhandGuiInit
  System::Call 'kernel32::SetEnvironmentVariableW(w "AIRHAND_UPGRADE", w "1")'
  Push $0
  ClearErrors
  ${GetOptions} $CMDLINE "/P" $0
  ${If} ${Errors}
    Call AirhandShareVersion
    Call AirhandChooseMode
  ${Else}
    ; 被动安装（/P）：不问用户，需要管理员权限而没有时失败
    Call AirhandBindInstall
    ${If} $AirhandExisting == "AllUsers"
    ${AndIf} $AirhandAdmin != 1
      SetErrorLevel 740 ; ERROR_ELEVATION_REQUIRED
      Quit
    ${EndIf}
  ${EndIf}
  Call AirhandCheckRunning
  Pop $0
FunctionEnd

; 有没有管理员权限（和 MultiUser.nsh 的判断一样）
!macro AIRHAND_CHECK_ADMIN UN
Function ${UN}AirhandCheckAdmin
  Push $0
  UserInfo::GetAccountType
  Pop $0
  StrCpy $AirhandAdmin 0
  ${If} $0 == "Admin"
  ${OrIf} $0 == "Power"
    StrCpy $AirhandAdmin 1
  ${EndIf}
  Pop $0
FunctionEnd
!macroend
!insertmacro AIRHAND_CHECK_ADMIN ""
!insertmacro AIRHAND_CHECK_ADMIN "un."

; 找已经装过的那一份，按它的方式安装（升级）。为所有用户装过而没有管理员权限时不切换，由调用的地方处理
Function AirhandBindInstall
  Push $0
  Call AirhandCheckAdmin
  StrCpy $AirhandExisting ""
  ReadRegStr $0 HKLM "${AIRHAND_UNINSTKEY}" "UninstallString"
  ${If} $0 != ""
    StrCpy $AirhandExisting "AllUsers"
    ${If} $AirhandAdmin == 1
      Call MultiUser.InstallMode.AllUsers
    ${EndIf}
  ${Else}
    ReadRegStr $0 HKCU "${AIRHAND_UNINSTKEY}" "UninstallString"
    ${If} $0 != ""
      StrCpy $AirhandExisting "CurrentUser"
      Call MultiUser.InstallMode.CurrentUser
    ${EndIf}
  ${EndIf}
  Pop $0
FunctionEnd

; 交互安装时选择安装方式（见文件开头）
Function AirhandChooseMode
  Call AirhandBindInstall
  ${If} $AirhandExisting == "AllUsers"
    ${If} $AirhandAdmin != 1
      MessageBox MB_OKCANCEL|MB_ICONINFORMATION "$(AirhandUpgradeNeedsAdmin)" IDOK airhand_upgrade_elevate
      Quit
      airhand_upgrade_elevate:
      Call AirhandRelaunchElevated
    ${EndIf}
  ${ElseIf} $AirhandExisting == ""
  ${AndIf} $AirhandAdmin != 1
    MessageBox MB_YESNOCANCEL|MB_ICONQUESTION "$(AirhandAskAllUsers)" IDYES airhand_all_users IDNO airhand_just_me
    Quit
    airhand_all_users:
    Call AirhandRelaunchElevated
    airhand_just_me:
  ${EndIf}
FunctionEnd

; 以管理员身份重新运行安装程序（普通账户要输入管理员密码），为所有用户安装；这个安装程序随即退出
Function AirhandRelaunchElevated
  ${GetParameters} $0
  ClearErrors
  ExecShell "runas" "$EXEPATH" "$0 /AllUsers"
  ${If} ${Errors}
    MessageBox MB_ICONEXCLAMATION "$(AirhandNoAdmin)"
  ${EndIf}
  Quit
FunctionEnd

; 安装方式页面：已经装过（按原来的方式升级），或者命令行里指定了方式（例如以管理员身份重新运行时）就不再询问
Function AirhandModePagePre
  ${If} $AirhandExisting != ""
    Abort
  ${EndIf}
  Push $0
  ClearErrors
  ${GetOptions} $CMDLINE "/AllUsers" $0
  ${IfNot} ${Errors}
    Pop $0
    Abort
  ${EndIf}
  ClearErrors
  ${GetOptions} $CMDLINE "/CurrentUser" $0
  ${IfNot} ${Errors}
    Pop $0
    Abort
  ${EndIf}
  Pop $0
FunctionEnd

; $INSTDIR 在 DIR 里面（不是 DIR 本身）的话 RESULT 为 1，否则为 0（不分大小写）
!macro AIRHAND_UNDER RESULT DIR
  Push $R0
  Push $R1
  StrLen $R0 "${DIR}\"
  StrCpy $R1 $INSTDIR $R0
  StrCpy ${RESULT} 0
  ${IfThen} $R1 == "${DIR}\" ${|} StrCpy ${RESULT} 1 ${|}
  Pop $R1
  Pop $R0
!macroend
; 安装目录合不合适，结果在 $0（1：合适）：
; * 为所有用户安装：只能在 Program Files 里。服务以 SYSTEM 身份运行这里的程序，别的位置（例如 D:\ 下新建的文件夹）
;   普通用户可能改得了它，等于把 SYSTEM 权限送给了他们；
; * 仅为我安装：不能在 Program Files、Windows 里。托盘要在程序旁边写 config.toml，那里没有写权限。
; 这里用不了 $MultiUser.InstallMode（见文件开头）：为所有用户安装时 MultiUser 把 shell 变量切换成所有用户的，
; $APPDATA 就和环境变量 APPDATA 不一样了
Function AirhandCheckInstDir
  Push $1
  ReadEnvStr $1 APPDATA
  ${If} $1 != $APPDATA
    StrCpy $0 0
    !insertmacro AIRHAND_UNDER $1 $PROGRAMFILES64
    ${IfThen} $1 == 1 ${|} StrCpy $0 1 ${|}
    !insertmacro AIRHAND_UNDER $1 $PROGRAMFILES32
    ${IfThen} $1 == 1 ${|} StrCpy $0 1 ${|}
  ${Else}
    StrCpy $0 1
    !insertmacro AIRHAND_UNDER $1 $PROGRAMFILES64
    ${IfThen} $1 == 1 ${|} StrCpy $0 0 ${|}
    !insertmacro AIRHAND_UNDER $1 $PROGRAMFILES32
    ${IfThen} $1 == 1 ${|} StrCpy $0 0 ${|}
    !insertmacro AIRHAND_UNDER $1 $WINDIR
    ${IfThen} $1 == 1 ${|} StrCpy $0 0 ${|}
  ${EndIf}
  Pop $1
FunctionEnd


; 选择安装目录的页面上每改一次目录就检查一次，不合适时"下一步"不能点
Function .onVerifyInstDir
  Push $0
  Call AirhandCheckInstDir
  ${If} $0 != 1
    Pop $0
    Abort
  ${EndIf}
  Pop $0
FunctionEnd

; 本会话里有没有开着的托盘：它等着命名事件 Local\Airhand.Quit（见 src/winsvc/mod.rs 的 watch_quit）。
; 按已有的安装选好了方式之后再看：一台电脑上只有一份 Airhand 在运行，开着的就是要升级的这一份
Function AirhandCheckRunning
  Push $0
  System::Call 'kernel32::OpenEventW(i 0x00100000, i 0, w "Local\Airhand.Quit") p .r0'
  ${If} $0 P<> 0
    StrCpy $AirhandRelaunch 1
    System::Call 'kernel32::CloseHandle(p r0)'
  ${EndIf}
  Pop $0
FunctionEnd

; 把本安装程序的版本放进环境变量 AIRHAND_INSTALLER_VERSION。版本取自安装程序版本信息里的 ProductVersion
; （Tauri 模板里写的就是 ${VERSION}）：这个文件比模板里的 !define VERSION 更早被引入，这里用不了 ${VERSION}，只能运行时读。
; 读不到时不设置，卸载程序就按升级处理（保留配置），和以前一样
Function AirhandShareVersion
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  StrCpy $4 ""
  System::Call 'version::GetFileVersionInfoSizeW(w "$EXEPATH", p 0) i .r0'
  ${If} $0 > 0
    System::Alloc $0
    Pop $1
    System::Call 'version::GetFileVersionInfoW(w "$EXEPATH", i 0, i r0, p r1) i .r2'
    ${If} $2 <> 0
      ; 版本信息里的语言和代码页（NSIS 只写一组）
      System::Call 'version::VerQueryValueW(p r1, w "\VarFileInfo\Translation", *p .r2, *i .r3) i .r0'
      ${If} $0 <> 0
      ${AndIf} $3 >= 4
        System::Call '*$2(&i2 .r0, &i2 .r3)'
        IntFmt $0 "%04x" $0
        IntFmt $3 "%04x" $3
        System::Call 'version::VerQueryValueW(p r1, w "\StringFileInfo\$0$3\ProductVersion", *p .r2, *i .r3) i .r0'
        ${If} $0 <> 0
        ${AndIf} $3 > 0
          System::Call '*$2(&w$3 .r4)'
        ${EndIf}
      ${EndIf}
    ${EndIf}
    System::Free $1
  ${EndIf}
  ${If} $4 != ""
    System::Call 'kernel32::SetEnvironmentVariableW(w "AIRHAND_INSTALLER_VERSION", w r4)'
  ${EndIf}
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
FunctionEnd

!ifdef AIRHAND_USBIP_VERSION
; 要不要提 usbip-win2（见文件开头），结果在 $0（1：这台电脑装得了、还没装）。它的安装程序只认 x64 的 Windows 10 1903
; （build 18362）以上；装没装看它的卸载信息（64 位安装程序写在 64 位的注册表里，32 位的也看一眼）
Function AirhandUsbipMissing
  Push $1
  StrCpy $0 0
  ${If} ${IsNativeAMD64}
  ${AndIf} ${AtLeastBuild} 18362
    SetRegView 64
    ReadRegStr $1 HKLM "${AIRHAND_USBIP_UNINSTKEY}" "UninstallString"
    SetRegView 32
    ${If} $1 == ""
      ReadRegStr $1 HKLM "${AIRHAND_USBIP_UNINSTKEY}" "UninstallString"
    ${EndIf}
    SetRegView default
    ${If} $1 == ""
      StrCpy $0 1
    ${EndIf}
  ${EndIf}
  Pop $1
FunctionEnd
!endif

!ifdef AIRHAND_WINFSP_VERSION
; 这台电脑装没装 WinFsp（见文件开头），结果在 $0（1：还没装）
Function AirhandWinFspMissing
  Push $1
  StrCpy $0 0
  SetRegView 64
  ReadRegStr $1 HKLM "${AIRHAND_WINFSP_UNINSTKEY}" "UninstallString"
  SetRegView 32
  ${If} $1 == ""
    ReadRegStr $1 HKLM "${AIRHAND_WINFSP_UNINSTKEY}" "UninstallString"
  ${EndIf}
  SetRegView default
  ${If} $1 == ""
    StrCpy $0 1
  ${EndIf}
  Pop $1
FunctionEnd
!endif

!ifdef AIRHAND_WINFSP_VERSION
; 装 WinFsp（见文件开头）：装过、没有管理员权限就算了
Function AirhandInstallWinFsp
  Call AirhandWinFspMissing
  ${If} $0 != 1
    Return
  ${EndIf}
  ${If} $AirhandAdmin != 1
    Return
  ${EndIf}
  DetailPrint "Installing WinFsp ${AIRHAND_WINFSP_VERSION} (needed for mounting the other side's disks)"
  InitPluginsDir
  File "/oname=$PLUGINSDIR\winfsp.msi" "${AIRHAND_WINFSP_MSI}"
  ClearErrors
  ExecWait '"$SYSDIR\msiexec.exe" /i "$PLUGINSDIR\winfsp.msi" /qn /norestart' $0
  ${If} ${Errors}
    StrCpy $0 "can't run msiexec"
  ${EndIf}
  Delete "$PLUGINSDIR\winfsp.msi"
  ${If} $0 == "0"
    DetailPrint "WinFsp is installed"
    Return
  ${EndIf}
  ${If} $0 == "3010"
    DetailPrint "WinFsp is installed (restart to finish)"
    Return
  ${EndIf}
  DetailPrint "WinFsp couldn't be installed ($0)"
  MessageBox MB_ICONEXCLAMATION "$(AirhandWinFspFailed)" /SD IDOK
FunctionEnd
!endif

!ifdef AIRHAND_USBIPD_VERSION
; 这台电脑装没装 usbipd-win（64 位 Program Files 下的 usbipd.exe）：结果在 $0（1：还没装）
Function AirhandUsbipdMissing
  Push $1
  StrCpy $0 0
  ${If} ${IsNativeAMD64}
    StrCpy $1 "$PROGRAMFILES64\usbipd-win\usbipd.exe"
    ${IfNot} ${FileExists} "$1"
      StrCpy $0 1
    ${EndIf}
  ${EndIf}
  Pop $1
FunctionEnd
!endif

!ifdef AIRHAND_USBIPD_VERSION
; 装 usbipd-win：装过、没有管理员权限就算了
Function AirhandInstallUsbipd
  Call AirhandUsbipdMissing
  ${If} $0 != 1
    Return
  ${EndIf}
  ${If} $AirhandAdmin != 1
    Return
  ${EndIf}
  DetailPrint "Installing usbipd-win ${AIRHAND_USBIPD_VERSION} (needed for USB device forwarding)"
  InitPluginsDir
  File "/oname=$PLUGINSDIR\usbipd-win.msi" "${AIRHAND_USBIPD_MSI}"
  ClearErrors
  ExecWait '"$SYSDIR\msiexec.exe" /i "$PLUGINSDIR\usbipd-win.msi" /qn /norestart' $0
  ${If} ${Errors}
    StrCpy $0 "can't run msiexec"
  ${EndIf}
  Delete "$PLUGINSDIR\usbipd-win.msi"
  ${If} $0 == "0"
    DetailPrint "usbipd-win is installed"
    Return
  ${EndIf}
  ${If} $0 == "3010"
    DetailPrint "usbipd-win is installed (restart to finish)"
    Return
  ${EndIf}
  DetailPrint "usbipd-win couldn't be installed ($0)"
  MessageBox MB_ICONEXCLAMATION "$(AirhandUsbipdFailed)" /SD IDOK
FunctionEnd
!endif

; 静默安装在复制文件之前失败：模板已经用 SetOutPath 建好了安装目录，空着的话删掉，然后退出
Function AirhandQuitBeforeInstall
  SetOutPath $TEMP
  RMDir $INSTDIR
  Quit
FunctionEnd
!macro NSIS_HOOK_PREINSTALL
  ; 旧版本的卸载程序已经运行完了：清掉只给它用的环境变量，之后打开的 Airhand 不再继承（见文件开头）
  System::Call 'kernel32::SetEnvironmentVariableW(w "AIRHAND_UPGRADE", p 0)'
  System::Call 'kernel32::SetEnvironmentVariableW(w "AIRHAND_INSTALLER_VERSION", p 0)'
  ; 静默安装（/S）没有界面初始化：在这里按已有的安装选择方式、检查安装目录。不能问用户，需要管理员权限而没有、
  ; 或者目录不合适（/D= 指定的）时失败
  ${If} ${Silent}
    Call AirhandBindInstall
    ${If} $AirhandExisting == "AllUsers"
    ${AndIf} $AirhandAdmin != 1
      SetErrorLevel 740 ; ERROR_ELEVATION_REQUIRED
      Call AirhandQuitBeforeInstall
    ${EndIf}
    Call AirhandCheckInstDir
    ${If} $0 != 1
      SetErrorLevel 267 ; ERROR_DIRECTORY
      Call AirhandQuitBeforeInstall
    ${EndIf}
    SetOutPath $INSTDIR
    Call AirhandCheckRunning
  ${EndIf}
  ${If} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    DetailPrint "Stopping Airhand…"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --stop'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 第一次安装：删掉以前卸载时留下的任务管理器"已禁用"记录，不然登录时启动的 Run 项还被它挡着（见文件开头）
  ${If} $AirhandExisting == ""
    DeleteRegValue SHCTX "${AIRHAND_STARTUPKEY}" "Airhand"
  ${EndIf}
  ; 先把 Airhand 服务/托盘重新启动，再处理可能弹确认框或重置显示适配器的驱动安装。
  ; 升级时 PREINSTALL 已经停掉了旧版本；如果这里先装驱动，Windows 的“要安装这个设备软件吗”
  ; 确认框和重启提示会在 Airhand 恢复之前挡住安装，远程连接就再也连不回来（只能另找远程救场）。
  ${If} $MultiUser.InstallMode == "CurrentUser"
    DetailPrint "Setting up Airhand for this user…"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --install-user'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONEXCLAMATION "$(AirhandUserFailed)" /SD IDOK
    ${EndIf}
  ${Else}
    DetailPrint "Installing the Airhand service…"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --install'
    Pop $0
    ${If} $0 != 0
      MessageBox MB_ICONEXCLAMATION "$(AirhandServiceFailed)" /SD IDOK
    ${EndIf}
  ${EndIf}
  ; 升级前本会话里开着托盘：先以登录用户的身份重新打开，保证驱动安装弹窗时远程还能连上并操作。
  ; 完成页上勾着"运行 Airhand"的话还会再打开一次，单实例只留一个
  ${If} $AirhandRelaunch = 1
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
  ${EndIf}
  ; 虚拟显示器驱动（见文件开头）。升级时 --install-vdd 发现驱动已经是这一版就直接返回
  ; （退出码 4），不再重装驱动，不会弹驱动确认框，也不会重置显示适配器。
  ${If} $MultiUser.InstallMode == "AllUsers"
    ReadRegStr $0 HKLM "${AIRHAND_VDDKEY}" "Instance"
    ${If} $0 != ""
      DetailPrint "Updating the virtual display driver…"
      ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --install-vdd' $0
      ${If} $0 == 0
        !insertmacro AirhandVddRebootNotice
      ${EndIf}
    ${Else}
      ReadRegDWORD $1 HKLM "${AIRHAND_VDDKEY}" "Asked"
      ${If} $1 <> 1
      ${AndIfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        WriteRegDWORD HKLM "${AIRHAND_VDDKEY}" "Asked" 1
        MessageBox MB_YESNO|MB_ICONQUESTION "$(AirhandAskVdd)" IDNO airhand_vdd_done
        DetailPrint "Installing the virtual display driver…"
        ExecWait '"$INSTDIR\${MAINBINARYNAME}.exe" --install-vdd' $0
        ${If} $0 == 0
          !insertmacro AirhandVddRebootNotice
        ${ElseIf} $0 == 1
          MessageBox MB_ICONEXCLAMATION "$(AirhandVddFailed)"
        ${ElseIf} $0 == 3
          MessageBox MB_ICONINFORMATION "$(AirhandVddForeign)"
        ${EndIf}
        airhand_vdd_done:
      ${EndIf}
    ${EndIf}
  ${EndIf}
  ; 虚拟 USB 设备的驱动 usbip-win2（见文件开头）
  !ifdef AIRHAND_USBIP_VERSION
    Call AirhandUsbipMissing
    ${If} $0 == 1
      StrCpy $1 0
      ClearErrors
      ${GetOptions} $CMDLINE "/USBIP" $2
      ${IfNot} ${Errors}
        StrCpy $1 1
      ${ElseIfNot} ${Silent}
      ${AndIf} $PassiveMode <> 1
        StrCpy $2 "$(AirhandAskUsbip)"
        ${If} $AirhandAdmin != 1
          StrCpy $2 "$2$\r$\n$\r$\n$(AirhandUsbipNeedsAdmin)"
        ${EndIf}
        MessageBox MB_YESNO|MB_ICONQUESTION "$2" IDNO airhand_usbip_asked
        StrCpy $1 1
        airhand_usbip_asked:
      ${EndIf}
      ${If} $1 == 1
        DetailPrint "Installing usbip-win2 ${AIRHAND_USBIP_VERSION} (the virtual USB device driver)…"
        InitPluginsDir
        File "/oname=$PLUGINSDIR\usbip-win2-setup.exe" "${AIRHAND_USBIP_SETUP}"
        ; 只装驱动和命令行工具（main、client），不装图形界面、SDK、调试符号；不重启。要重启时它也返回 0
        ClearErrors
        ExecWait '"$PLUGINSDIR\usbip-win2-setup.exe" /VERYSILENT /SUPPRESSMSGBOXES /NORESTART /SP- /COMPONENTS=main,client' $0
        ${If} ${Errors}
          StrCpy $0 "can't run it"
        ${EndIf}
        Delete "$PLUGINSDIR\usbip-win2-setup.exe"
        ${If} $0 == 0
          DetailPrint "usbip-win2 is installed"
        ${ElseIf} $0 == 2
        ${OrIf} $0 == 5
          ; 2：用户在 UAC 确认里选了否（它提升权限被取消时是这个）；5：安装中被取消。不用再说
          DetailPrint "usbip-win2 wasn't installed (cancelled)"
        ${Else}
          DetailPrint "usbip-win2 couldn't be installed ($0)"
          MessageBox MB_ICONEXCLAMATION "$(AirhandUsbipFailed)" /SD IDOK
        ${EndIf}
      ${EndIf}
    ${EndIf}
  !endif
  ; WinFsp（远程磁盘要的，见文件开头）：装过就不动，没装过、有管理员权限才安静地装（MSI 要提升权限）
  !ifdef AIRHAND_WINFSP_VERSION
    Call AirhandInstallWinFsp
  !endif
  ; usbipd-win（USB 设备重定向导出设备要的，见开头）：装过就不动，没装过、有管理员权限才安静地装
  !ifdef AIRHAND_USBIPD_VERSION
    Call AirhandInstallUsbipd
  !endif
!macroend

; ───────────────────────────── 卸载程序 ─────────────────────────────

; 卸载时要不要一起删除虚拟显示器驱动（见文件开头）：1 是要
Var AirhandRemoveVdd
Var AirhandVddCheckbox
UninstPage custom un.AirhandVddPage un.AirhandVddPageLeave

Function un.AirhandVddPage
  StrCpy $AirhandRemoveVdd 0
  ${If} ${Silent}
    Abort
  ${EndIf}
  Push $0
  ; 被动卸载、升级时由安装程序启动的旧版本卸载程序：不问，留着
  ClearErrors
  ${GetOptions} $CMDLINE "/P" $0
  ${IfNot} ${Errors}
    Pop $0
    Abort
  ${EndIf}
  ClearErrors
  ${GetOptions} $CMDLINE "/UPDATE" $0
  ${IfNot} ${Errors}
    Pop $0
    Abort
  ${EndIf}
  ReadEnvStr $0 AIRHAND_UPGRADE
  ${If} $0 == "1"
    Pop $0
    Abort
  ${EndIf}
  ; 不是 Airhand 装的（或者没装）：不关我们的事
  ReadRegStr $0 HKLM "${AIRHAND_VDDKEY}" "Instance"
  ${If} $0 == ""
    Pop $0
    Abort
  ${EndIf}
  Pop $0
  !insertmacro MUI_HEADER_TEXT "$(AirhandVddPageTitle)" "$(AirhandVddPageSubtitle)"
  nsDialogs::Create 1018
  Pop $0
  ${NSD_CreateLabel} 0 0 100% 60u "$(AirhandVddPageText)"
  Pop $0
  ${NSD_CreateCheckbox} 0 68u 100% 12u "$(AirhandVddRemove)"
  Pop $AirhandVddCheckbox
  nsDialogs::Show
FunctionEnd

Function un.AirhandVddPageLeave
  ${NSD_GetState} $AirhandVddCheckbox $AirhandRemoveVdd
FunctionEnd

!define MUI_CUSTOMFUNCTION_UNGUIINIT un.AirhandGuiInit
Function un.AirhandGuiInit
  Call un.AirhandBindUninstall
  ${If} $AirhandExisting == "AllUsers"
  ${AndIf} $AirhandAdmin != 1
    ; 普通账户卸载为所有用户安装的那份（例如从"设置 → 应用"）：以管理员身份重新运行卸载程序，这个随即退出
    ClearErrors
    ExecShell "runas" "$INSTDIR\uninstall.exe"
    ${If} ${Errors}
      MessageBox MB_ICONEXCLAMATION "$(AirhandUninstallNeedsAdmin)"
    ${EndIf}
    Quit
  ${EndIf}
FunctionEnd

; 卸载程序属于哪一份安装：按所在的位置找（卸载信息里的 InstallLocation，带引号），切换到那种方式。
; MultiUser 是按注册表猜的：普通账户卸载为所有用户安装的那份时，它猜成仅为我安装，就会在当前用户的注册表、
; 开始菜单里删东西，真正的服务、文件都还在
Function un.AirhandBindUninstall
  Push $0
  Call un.AirhandCheckAdmin
  StrCpy $AirhandExisting ""
  ReadRegStr $0 HKLM "${AIRHAND_UNINSTKEY}" "InstallLocation"
  ${If} $0 == '"$INSTDIR"'
    StrCpy $AirhandExisting "AllUsers"
    ${If} $AirhandAdmin == 1
      Call un.MultiUser.InstallMode.AllUsers
    ${EndIf}
  ${Else}
    ReadRegStr $0 HKCU "${AIRHAND_UNINSTKEY}" "InstallLocation"
    ${If} $0 == '"$INSTDIR"'
      StrCpy $AirhandExisting "CurrentUser"
      Call un.MultiUser.InstallMode.CurrentUser
    ${EndIf}
  ${EndIf}
  Pop $0
FunctionEnd

!macro NSIS_HOOK_PREUNINSTALL
  ; 静默卸载（/S）没有界面初始化：在这里找出属于哪一份安装。为所有用户安装的那份需要管理员权限，没有就失败
  Call un.AirhandBindUninstall
  ${If} $AirhandExisting == "AllUsers"
  ${AndIf} $AirhandAdmin != 1
    SetErrorLevel 740 ; ERROR_ELEVATION_REQUIRED
    Quit
  ${EndIf}
  DetailPrint "Removing Airhand…"
  nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall'
  Pop $0
  ${If} $0 != 0
    ; airhand.exe 运行失败（例如已经损坏）：直接删除它注册的东西
    ${If} $MultiUser.InstallMode == "AllUsers"
      nsExec::ExecToLog '"$SYSDIR\sc.exe" stop Airhand'
      Pop $0
      Sleep 3000
      nsExec::ExecToLog '"$SYSDIR\sc.exe" delete Airhand'
      Pop $0
      DeleteRegValue HKLM "${AIRHAND_RUNKEY}" "Airhand"
    ${Else}
      DeleteRegValue HKCU "${AIRHAND_RUNKEY}" "Airhand"
      DeleteRegValue HKCU "${AIRHAND_USERKEY}" "UserInstall"
    ${EndIf}
  ${EndIf}
  ; 勾选了一起删除虚拟显示器驱动（un.AirhandVddPage）：服务已经停了、虚拟显示器停用了，要在删文件之前运行
  ${If} $AirhandRemoveVdd == ${BST_CHECKED}
    DetailPrint "Removing the virtual display driver…"
    nsExec::ExecToLog '"$INSTDIR\${MAINBINARYNAME}.exe" --uninstall-vdd'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ReadEnvStr $0 AIRHAND_UPGRADE
  ; 同一个版本的安装程序里选"卸载 Airhand"：不是升级，是真的卸载
  ReadEnvStr $1 AIRHAND_INSTALLER_VERSION
  ${If} $1 == "${VERSION}"
    StrCpy $0 ""
  ${EndIf}
  ${If} $UpdateMode <> 1
  ${AndIf} $0 != "1"
    Delete "$INSTDIR\config.toml"
    Delete "$INSTDIR\config.toml.tmp"
    Delete "$INSTDIR\airhand-privacy.png"
    Delete "$INSTDIR\airhand-privacy.png.tmp"
    RMDir "$INSTDIR"
    ; 安装程序记下的安装位置和语言（Tauri 只在勾选"删除应用程序数据"时删除）
    DeleteRegKey SHCTX "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty SHCTX "${MANUKEY}"
    DeleteRegValue HKCU "${MANUPRODUCTKEY}" "Installer Language"
    DeleteRegKey /ifempty HKCU "${MANUPRODUCTKEY}"
    DeleteRegKey /ifempty HKCU "${MANUKEY}"
    ; 仅为我安装时记下的安装位置：PREUNINSTALL 的 --uninstall 已经删了值，键空了的话这里删掉（不依赖它和 MANUKEY 同名）
    DeleteRegKey /ifempty HKCU "${AIRHAND_USERKEY}"
    ; 任务管理器"启动应用"里对 Run 项的启用 / 禁用记录（见文件开头）：为所有用户安装时在 HKLM，仅为我安装时在 HKCU
    DeleteRegValue SHCTX "${AIRHAND_STARTUPKEY}" "Airhand"
    ; 没装虚拟显示器驱动（问过、没要）：问过的记录也删掉，重新安装时再问。装着的话记录留着（重新安装时认得它）；
    ; 删掉了的话 --uninstall-vdd 已经整个删掉了。它在 MANUKEY 下面（上面删 MANUKEY 时还不是空的）：删完再试一次
    ReadRegStr $2 HKLM "${AIRHAND_VDDKEY}" "Instance"
    ${If} $2 == ""
      DeleteRegKey HKLM "${AIRHAND_VDDKEY}"
    ${EndIf}
    DeleteRegKey /ifempty HKLM "${MANUKEY}"
    ; Tauri 的应用数据目录（含当前用户的主页背景；升级时保留）。
    ; 要在上面按 SHCTX 删完之后再切换到当前用户
    SetShellVarContext current
    RMDir /r "$APPDATA\${BUNDLEID}"
    RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
    ; 用户在 Windows 防火墙的提示里允许 airhand.exe 时系统添加的规则（仅为我安装、没有管理员权限的话删不掉）
    nsExec::ExecToLog '"$SYSDIR\netsh.exe" advfirewall firewall delete rule name=all program="$INSTDIR\${MAINBINARYNAME}.exe"'
    Pop $0
  ${EndIf}
  ; 控制台的 WebView 临时目录（正常退出时已经删除，这里清理强制结束时的残留）
  FindFirst $1 $2 "$TEMP\airhand-webview-*"
  ${DoWhile} $2 != ""
    RMDir /r "$TEMP\$2"
    FindNext $1 $2
  ${Loop}
  FindClose $1
!macroend
