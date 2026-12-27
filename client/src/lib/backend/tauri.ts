// 桌面版：控制台是 Tauri 窗口，控制端服务在同一个进程里（client/src-tauri）。
//
// 会话和网页版一样走 WebSocket（console.ts）：连的是本程序只监听 127.0.0.1 的服务，地址由 `console_url` 命令给出，
// 带着随机令牌（见 src-tauri/src/console.rs）。窗口、语言、我的设备这些还是 Tauri 的命令和事件。
// 剪贴板由 Rust 同步这台电脑的。
import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import { currentMonitor, getCurrentWindow, Window as TauriWindow } from "@tauri-apps/api/window";
import type {
  AccountApi,
  AccountDevice,
  AccountView,
  Backend,
  ClientLockApi,
  ClientLockView,
  HostState,
  LocalHost,
  PopoutFrames,
  SavedDevice,
  ServerConfig,
  ServerSettings,
  TransferProgress,
  DeviceApi,
  TerminalChunk,
  UpdateStatus,
  Updates,
  WindowFrame,
} from "../api";
import { ConsoleLink } from "../console";
import type { Lang } from "../i18n";
import type { ThemePref } from "../theme";
import type { ToolbarPreferences } from "../toolbar";
import { reportFirstPaint } from "../visibility";
import { desktopWallpaper, wallpaperBytes, type Wallpaper } from "../wallpaper";

/** 把异步注册的监听变成同步返回的取消函数 */
function unlistenLater(p: Promise<UnlistenFn>): () => void {
  return () => void p.then((f) => f());
}

function windowFrame(): WindowFrame {
  const w = getCurrentWindow();
  void reportFirstPaint(w).catch((e) => console.warn("can't report the first paint", e));
  return {
    visibilityWindow: async (label) => label ? TauriWindow.getByLabel(label) : w,
    monitorSize: async () => {
      const monitor = await currentMonitor();
      return monitor && { width: monitor.size.width, height: monitor.size.height };
    },
    onMoved: (cb) => unlistenLater(w.onMoved(() => cb())),
    minimize: () => w.minimize(),
    toggleMaximize: () => w.toggleMaximize(),
    isMaximized: () => w.isMaximized(),
    onResized: (cb) => unlistenLater(w.onResized(() => cb())),
    close: () => w.close(),
    destroy: () => w.destroy(),
    hide: () => invoke<boolean>("hide_console"),
    trayAvailable: () => invoke<boolean>("tray_available"),
    onCloseRequested: (cb) =>
      unlistenLater(
        w.onCloseRequested((e) => {
          if (cb()) return;
          e.preventDefault();
          // 例如在任务栏上关闭最小化的窗口：先把窗口拿出来，用户才看得到询问
          void w.unminimize().then(() => w.setFocus());
        }),
      ),
  };
}

/** 弹出窗口（见 lib/popout.ts、src-tauri/src/popout.rs） */
const popoutFrames: PopoutFrames = {
  app: (label, action) => invoke<void>("popout_app", { label, action }),
  setFullscreen: (label, on) => invoke<void>("popout_set_fullscreen", { label, on }),
  isFullscreen: (label) => invoke<boolean>("popout_fullscreen", { label }),
  focus: (label) => invoke<void>("popout_focus", { label }),
  close: (label) => invoke<void>("popout_close", { label }),
};

/** 自动更新（见 src-tauri/src/update/）：状态由 Rust 维护，托盘菜单里的操作也会发 update-changed */
const updates: Updates = {
  status: () => invoke<UpdateStatus>("update_status"),
  onChanged: (cb) => unlistenLater(listen<UpdateStatus>("update-changed", (e) => cb(e.payload))),
  check: () => invoke<void>("update_check"),
  install: () => invoke<void>("update_install"),
  openPage: () => invoke<void>("update_open_page"),
  setChannel: (channel) => invoke<void>("update_set_channel", { channel }),
  setProxy: (proxy) => invoke<void>("update_set_proxy", { proxy }),
  setAutoCheck: (on) => invoke<void>("update_set_auto_check", { on }),
};

/** 中转服务器的设置（见 src-tauri/src/config.rs 的 set_server）：保存后本机的被控端和控制台用新的设置重新连接 */
const serverSettings: ServerSettings = {
  get: () => invoke<ServerConfig>("server_config"),
  set: (server, fingerprint, token) => invoke<ServerConfig>("set_server_config", { server, fingerprint, token }),
  setRelays: (relays) => invoke<ServerConfig>("set_relays", { relays }),
  open: (server) => new ConsoleLink(async () => {
    const url = new URL(await invoke<string>("console_url"));
    url.searchParams.set("relay", server);
    return url.href;
  }),
};

/** 本机的被控端（见 src-tauri/src/status.rs 的 HostView、lib.rs 的 Action）：状态由 Rust 维护，托盘菜单里的操作也会发 host-changed */
const host: LocalHost = {
  state: () => invoke<HostState>("host_state"),
  readTerminal: (number, offset) => invoke<TerminalChunk | null>("read_terminal", { number, offset }),
  virtualDisplayGpus: () => invoke<string[]>("virtual_display_gpus"),
  onChanged: (cb) => unlistenLater(listen<HostState>("host-changed", (e) => cb(e.payload))),
  run: (action) => invoke<void>("app_action", { action }),
};

const lock: ClientLockApi = {
  state: () => invoke<ClientLockView>("client_lock"),
  set: (changes) => invoke<ClientLockView>("client_lock_set", { changes }),
  password: (oldPassword, newPassword) =>
    invoke<ClientLockView>("client_lock_password", { oldPassword, newPassword }),
  verify: (password) => invoke<boolean>("client_lock_verify", { password }),
  clear: () => invoke<ClientLockView>("client_lock_clear"),
};

const account: AccountApi = {
  state: () => invoke<AccountView>("account_state"),
  setUrl: (url) => invoke<AccountView>("account_set_url", { url }),
  signIn: (username, password, register) =>
    invoke<AccountView>("account_sign_in", { username, password, register }),
  signOut: () => invoke<AccountView>("account_sign_out"),
  devices: () => invoke<AccountDevice[]>("account_devices"),
  heartbeat: (name, kind, code, pairing) =>
    invoke<AccountDevice[]>("account_heartbeat", { name, kind, code, pairing }),
  forget: (id) => invoke<AccountDevice[]>("account_forget", { id }),
  rename: (id, name) => invoke<AccountDevice[]>("account_rename", { id, name }),
  wake: (id) => invoke<AccountDevice[]>("account_wake", { id }),
  renameAccount: (name) => invoke<AccountView>("account_rename_self", { name }),
  changePassword: (current, next) =>
    invoke<AccountView>("account_change_password", { current, next }),
};

/** 本机设置（桌面版） */
const device: DeviceApi = {
  setSelfName: (name) => invoke<void>("set_self_name", { name }),
};

class DesktopConsole extends ConsoleLink implements Backend {
  readonly kind = "desktop" as const;
  readonly frame = windowFrame();
  readonly popouts = popoutFrames;
  readonly updates = updates;
  readonly serverSettings = serverSettings;
  readonly host = host;
  readonly lock = lock;
  readonly account = account;
  // 远程磁盘（只有 Windows 真能挂；别的平台调了会报"只有 Windows 桌面版…"）
  readonly disk = {
    roots: (sid: number) => this.diskRoots(sid),
    mount: (sid: number, root: string, letter?: string | null, readOnly = false) =>
      this.diskMount(sid, root, letter, readOnly),
    unmount: (sid: number, root?: string) => this.diskUnmount(sid, root),
    mounts: (sid: number) => this.diskMounts(sid),
  };
  // 双栏文件互传（见 src-tauri 的 airhand_link::pane）
  readonly pane = {
    local: (path: string) => this.paneLocal(path),
    remote: (sid: number, path: string) => this.paneRemote(sid, path),
    upload: (sid: number, sources: string[], dest: string) => this.paneUpload(sid, sources, dest),
    download: (sid: number, sources: string[], dest: string) => this.paneDownload(sid, sources, dest),
    pause: (id: number) => this.panePause(id),
    resume: (id: number) => this.paneResume(id),
    cancel: (id: number) => this.paneCancel(id),
    onProgress: (cb: (p: TransferProgress) => void) => this.onTransfer(cb),
  };
  readonly recv = {
    dir: () => invoke<string>("recv_dir"),
    begin: (rel: string) => invoke<number>("recv_begin", { rel }),
    mkdir: (rel: string) => invoke<void>("recv_mkdir", { rel }),
    write: (id: number, data: Uint8Array) =>
      invoke<void>("recv_write", { id, data: Array.from(data) }),
    end: (id: number) => invoke<string>("recv_end", { id }),
    abort: (id: number) => invoke<void>("recv_abort", { id }),
    /** 记一行到 %ProgramData%\Airhand\recv.log（收文件出问题时看） */
    note: (text: string) => invoke<void>("recv_note", { text }),
  };
  readonly device = device;

  constructor() {
    super(() => invoke<string>("console_url"));
  }

  localClipboardText() {
    return invoke<string>("clipboard_text");
  }

  loadDevices() {
    return invoke<SavedDevice[]>("devices_load");
  }

  saveDevices(devices: SavedDevice[]) {
    return invoke<void>("devices_save", { devices });
  }

  setLanguage(lang: Lang) {
    return invoke<void>("set_language", { lang });
  }

  setTheme(theme: ThemePref) {
    return this.savePreference("set_theme", { theme });
  }

  async loadWallpaper() {
    return desktopWallpaper(await invoke<ArrayBuffer>("wallpaper_load"));
  }

  async saveWallpaper(value: Wallpaper) {
    await invoke<void>("wallpaper_save", await wallpaperBytes(value));
  }

  // 快速连续切换时，不能让前一次的异步写入覆盖最后的选择。
  private preferenceSave = Promise.resolve();
  private savePreference(command: string, args: { on: boolean } | { theme: ThemePref } | { toolbar: ToolbarPreferences }) {
    const save = this.preferenceSave.then(() => invoke<void>(command, args));
    this.preferenceSave = save.catch(() => {});
    return save;
  }

  savePlayRemoteSound(on: boolean) {
    return this.savePreference("set_play_remote_sound", { on });
  }

  saveToolbar(toolbar: ToolbarPreferences) {
    return this.savePreference("toolbar_save", { toolbar });
  }

  onLangChanged(cb: (lang: Lang) => void) {
    return unlistenLater(listen<Lang>("lang-changed", (e) => cb(e.payload)));
  }

  // 换成物理像素交给 Rust：各系统怎么移、移不了时报错，见 src-tauri/src/pointer.rs
  readonly warpPointer = (x: number, y: number) => {
    const dpr = devicePixelRatio || 1;
    return invoke<void>("warp_pointer", { x: Math.round(x * dpr), y: Math.round(y * dpr) });
  };

  // 不直接用 setFullscreen：无边框窗口全屏时还要停用拖动边缘改大小（见 src-tauri/src/fullscreen.rs）
  setWindowFullscreen(on: boolean) {
    return invoke<void>("set_fullscreen", { on });
  }

  // 不用 isFullscreen：macOS 上的全屏是自己把窗口铺满屏幕（见 src-tauri/src/fullscreen.rs），它不知道，进全屏时窗口一变大就会被当成退出了
  onWindowFullscreenExit(cb: () => void) {
    return unlistenLater(
      getCurrentWindow().onResized(async () => {
        if (!(await invoke<boolean>("window_fullscreen"))) cb();
      }),
    );
  }
}

export function tauriBackend(): Backend {
  return new DesktopConsole();
}
