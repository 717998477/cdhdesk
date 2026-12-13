import {
  type ReactNode,
  type RefObject,
  useCallback,
  useEffect,
  useId,
  useLayoutEffect,
  useRef,
  useState,
  useSyncExternalStore,
} from "react";
import { closeTab, fmtCode, hostAction, openSession, toggleFullscreen } from "../lib/actions";
import { api, MOUSE_MODES, type DiskMount, type DiskRoot, type HostState, type MouseMode, type Platform } from "../lib/api";
import { type MsgKey, t, useT } from "../lib/i18n";
import { LocalFiles } from "../lib/files";
import { gamepads } from "../lib/gamepad";
import { errorText, gamepadHint, noticeText, sessionStateText } from "../lib/messages";
import { CODEC_LABEL } from "../lib/presets";
import { SCROLL_STYLES } from "../lib/scroll-style";
import { SCALE_MODES, ZOOM_LEVELS, type RemoteSession } from "../lib/session";
import { store, useSession, useSessionTitle, useStore, type Session } from "../lib/store";
import {
  IconAppWindow,
  IconArrowLeft,
  IconChevron,
  IconClipboard,
  IconController,
  IconCpu,
  IconExpand,
  IconEye,
  IconFit,
  IconGamepad,
  IconKeyboard,
  IconMic,
  IconMicOff,
  IconMonitor,
  IconMouse,
  IconPointer,
  IconPopIn,
  IconPopOut,
  IconPower,
  IconDrive,
  IconFolder,
  IconShield,
  IconShieldOff,
  IconShrink,
  IconSliders,
  IconVolume,
  IconVolumeOff,
  IconWarn,
} from "./Icons";
import { Popover } from "./Popover";
import { SessionOverlay } from "./SessionOverlay";
import { QualityPanel, fmtKbps } from "./QualityPanel";
import { ApplicationPicker, ApplicationStatus, DetachedApplication } from "./ApplicationPanel";

/** 把会话的 canvas 挂到当前位置（同一时刻只会挂在一个地方） */
export function CanvasHost({ s, interactive }: { s: RemoteSession; interactive: boolean }) {
  const ref = useRef<HTMLDivElement>(null);
  const scrollStyle = useStore((st) => st.scrollStyle);
  useLayoutEffect(() => {
    const el = ref.current!;
    s.attach(el);
    s.setInteractive(interactive);
    s.screen.tabIndex = interactive ? 0 : -1;
    if (interactive) s.focus();
    return () => {
      s.setInteractive(false);
      s.detach();
    };
  }, [s, interactive]);
  const native = interactive && s.scaleMode === "native";
  // 自动滚动、边缘滚动时不显示滚动条（见 scroll-style.ts）
  return <div ref={ref} className={`canvas-host ${native ? "native" : ""} ${native && s.zoom === 1 && scrollStyle !== "bar" ? "auto-scroll" : ""}`} />;
}

type Combo = { label: MsgKey; keys: string[] };

const WINDOWS_COMBOS: Combo[] = [
  { label: "combo.winStart", keys: ["MetaLeft"] },
  { label: "combo.altTab", keys: ["AltLeft", "Tab"] },
  { label: "combo.winD", keys: ["MetaLeft", "KeyD"] },
  { label: "combo.winE", keys: ["MetaLeft", "KeyE"] },
  { label: "combo.winR", keys: ["MetaLeft", "KeyR"] },
  { label: "combo.taskManager", keys: ["ControlLeft", "ShiftLeft", "Escape"] },
  { label: "combo.altF4", keys: ["AltLeft", "F4"] },
  { label: "combo.printScreen", keys: ["PrintScreen"] },
];

// Linux 桌面（GNOME / KDE 等）的常用快捷键
const LINUX_COMBOS: Combo[] = [
  { label: "combo.super", keys: ["MetaLeft"] },
  { label: "combo.altTab", keys: ["AltLeft", "Tab"] },
  { label: "combo.superD", keys: ["MetaLeft", "KeyD"] },
  { label: "combo.terminal", keys: ["ControlLeft", "AltLeft", "KeyT"] },
  { label: "combo.altF2", keys: ["AltLeft", "F2"] },
  { label: "combo.superL", keys: ["MetaLeft", "KeyL"] },
  { label: "combo.altF4", keys: ["AltLeft", "F4"] },
  { label: "combo.printScreen", keys: ["PrintScreen"] },
];

// macOS 的常用快捷键（Command 键在对方那边就是 MetaLeft）
const MAC_COMBOS: Combo[] = [
  { label: "combo.cmdTab", keys: ["MetaLeft", "Tab"] },
  { label: "combo.spotlight", keys: ["MetaLeft", "Space"] },
  { label: "combo.missionControl", keys: ["ControlLeft", "ArrowUp"] },
  { label: "combo.forceQuit", keys: ["MetaLeft", "AltLeft", "Escape"] },
  { label: "combo.cmdQ", keys: ["MetaLeft", "KeyQ"] },
  { label: "combo.lockMac", keys: ["ControlLeft", "MetaLeft", "KeyQ"] },
  { label: "combo.screenshotMac", keys: ["MetaLeft", "ShiftLeft", "Digit5"] },
];

/** 被控端平台对应的快捷键。hello 之前不知道平台，按系统名称猜（Windows 报告 "Windows 11 ..."，macOS 报告 "macOS 15.3"） */
const combosFor = (platform: Platform | null, os: string) => {
  if (platform === "mac") return MAC_COMBOS;
  if (platform === "linux") return LINUX_COMBOS;
  if (platform === "windows") return WINDOWS_COMBOS;
  return os === "" || /windows/i.test(os) ? WINDOWS_COMBOS : /^macos/i.test(os) ? MAC_COMBOS : LINUX_COMBOS;
};

type Menu =
  | null
  | "files"
  | "disk"
  | "quality"
  | "mouse"
  | "scale"
  | "keys"
  | "display"
  | "clipboard"
  | "audio"
  | "mic"
  | "privacy"
  | "gamepad"
  | "sessions";

/** 鼠标模式的图标（工具栏的鼠标按钮显示现在的） */
const MOUSE_ICONS: Record<MouseMode, typeof IconMouse> = { auto: IconMouse, desktop: IconPointer, game: IconGamepad };

/** 顶端热区的高度（和 .hot-edge 一致） */
const HOT_EDGE = 6;
/** 鼠标从这个高度以内移出网页，也算移到了顶端（例如 macOS 的菜单栏常驻、带刘海的屏幕，网页顶端上面还有一条） */
const LEAVE_TOP = 48;
/**
 * 工具栏周围这一圈内不收起：跨过热区和工具栏之间的空隙；macOS 上的网页版全屏时鼠标碰到顶端，
 * 系统菜单栏和浏览器的工具栏会滑下来盖住工具栏，鼠标往下移出它们时还在这一圈里
 * （桌面版全屏时菜单栏不出现，见 src-tauri/src/fullscreen.rs）
 */
const KEEP_NEAR = 32;

/**
 * 全屏时悬浮工具栏的显示 / 收起。不用 CSS :hover：macOS 的系统菜单栏盖住顶端时网页就不算悬停了，
 * 工具栏会马上收起。这里只在鼠标明确离开（在网页里移到了工具栏附近以外）时才收起。
 * `win`：工具栏在哪个窗口里（弹出窗口的工具栏也用它，见 PopoutView）
 */
export function useToolbarReveal(active: boolean, toolbar: RefObject<HTMLElement | null>, win: Window = window) {
  // 全屏中切换到别的连接时会重新挂载，这时鼠标还在工具栏上：先显示
  const [revealed, setRevealed] = useState(active);
  const shown = useRef(active);
  useEffect(() => {
    const set = (v: boolean) => {
      shown.current = v;
      setRevealed(v);
    };
    if (!active) {
      set(false);
      return;
    }
    const near = (x: number, y: number) => {
      const r = toolbar.current?.getBoundingClientRect();
      return !!r && x >= r.left - KEEP_NEAR && x <= r.right + KEEP_NEAR && y <= r.bottom + KEEP_NEAR;
    };
    const onPointer = (e: PointerEvent) => {
      // 按着键拖动时（例如把远程的窗口拖到顶端）不弹出；触摸屏点一下顶端也能弹出
      if (e.clientY <= HOT_EDGE && (e.buttons === 0 || e.type === "pointerdown")) set(true);
      else if (shown.current && !near(e.clientX, e.clientY)) set(false);
    };
    const onLeave = (e: MouseEvent) => {
      if (e.relatedTarget) return; // 还在网页里
      set(e.clientY <= LEAVE_TOP && e.buttons === 0);
    };
    const doc = win.document;
    win.addEventListener("pointermove", onPointer);
    win.addEventListener("pointerdown", onPointer);
    doc.addEventListener("mouseout", onLeave);
    return () => {
      win.removeEventListener("pointermove", onPointer);
      win.removeEventListener("pointerdown", onPointer);
      doc.removeEventListener("mouseout", onLeave);
    };
  }, [active, toolbar, win]);
  return revealed;
}

export function SessionView({ s }: { s: RemoteSession }) {
  // 订阅语言切换（文案直接用导入的 t）
  useT();
  useSession(s);
  const immersive = useStore((st) => st.immersive);
  const multi = useStore((st) => st.sessions.length > 1);
  const title = useSessionTitle(s);
  const [menu, setMenu] = useState<Menu>(null);
  const [toast, setToast] = useState<string | null>(null);
  // 这里接着的手柄（接上、拔掉时刷新）
  useSyncExternalStore(gamepads.subscribe, gamepads.getVersion);
  const pads = gamepads.pads;
  /** 正在往画面上拖文件 */
  const [dropping, setDropping] = useState(false);
  const toolbarRef = useRef<HTMLElement>(null);
  const revealed = useToolbarReveal(immersive, toolbarRef);
  // 菜单关掉后键盘回到远程画面（例如按 Esc 关掉画质面板后接着打字）
  const closeMenu = useCallback(() => {
    setMenu(null);
    s.focus();
  }, [s]);
  const toggleMenu = (m: Menu) => setMenu((cur) => (cur === m ? null : m));

  useEffect(() => {
    if (!toast) return;
    const t = window.setTimeout(() => setToast(null), 2400);
    return () => clearTimeout(t);
  }, [toast]);

  // 第一次锁定鼠标时（自动模式里被控端隐藏光标、进入游戏模式）提示怎么放开：
  // 全屏时 Esc 发给了对方，指针也碰不到顶端叫出工具栏
  const pointerLocked = s.pointerLocked;
  const lockHinted = useRef(false);
  useEffect(() => {
    if (!pointerLocked || lockHinted.current) return;
    lockHinted.current = true;
    setToast(t("session.mouseLocked"));
  }, [pointerLocked]);

  const fullscreen = async () => {
    setMenu(null);
    await toggleFullscreen();
    s.focus();
  };

  const typeClipboard = async () => {
    try {
      const text = await api.localClipboardText();
      if (!text) return setToast(t("session.noClipboard"));
      s.sendText(text);
      setToast(t("session.typed", { n: text.length }));
    } catch (e) {
      setToast(errorText(e));
    }
    s.focus();
  };

  const st = s.stats;
  const live = s.state === "live";
  const detachedApp = s.application && s.isPopped(0);
  useEffect(() => {
    if (s.appPopupBlocked) setToast(t("apps.blocked"));
  }, [s.appPopupBlocked]);
  const MouseIcon = MOUSE_ICONS[s.mouseMode];
  // 同时看着好几个显示器（多屏）
  const showingAll = s.allDisplays && s.shown.length > 1;
  const rtt = st.rttMs != null ? Math.round(st.rttMs) : null;
  const rttClass = rtt == null ? "" : rtt < 60 ? "good" : rtt < 150 ? "ok" : "bad";

  return (
    <div className={`session-view ${immersive ? "immersive" : ""}`}>
      {immersive && <div className="hot-edge" />}
      <header ref={toolbarRef} className={`toolbar ${revealed ? "revealed" : ""}`}>
        {/* 像浏览器的地址栏：连的是哪台、现在怎么样 */}
        <div className="addr">
          {immersive && multi ? (
            // 全屏时看不到标签栏：在这里切换到其它连接
            <div className="menu-anchor addr-switch">
              <button
                className={`addr-title switcher ${menu === "sessions" ? "on" : ""}`}
                title={t("session.switchSession")}
                aria-expanded={menu === "sessions"}
                onClick={() => toggleMenu("sessions")}
              >
                <span className={`dot ${s.state}`} />
                <span className="host">{title}</span>
                <IconChevron size={14} />
              </button>
              {menu === "sessions" && <SessionSwitcher current={s} onClose={closeMenu} />}
            </div>
          ) : (
            <div className="addr-title">
              <span className={`dot ${s.state}`} />
              <h1 className="host">{s.application ? `${s.appWindow?.title ?? t("connect.application")} · ${title}` : title}</h1>
            </div>
          )}
          <span
            className="addr-code"
            title={s.safety ? `${t("session.safety", { code: s.safety })} · ${t("session.safetyHint")}` : undefined}
          >
            {fmtCode(s.code)}
          </span>

          <div className="addr-stats">
            {live && s.application && !s.appWindow ? null : live ? (
              <>
                <span>{Math.round(st.fps)} fps</span>
                <span>{fmtKbps(st.kbps)}</span>
                <span className={`rtt ${rttClass}`}>{rtt != null ? `${rtt} ms` : "— ms"}</span>
                {st.direct !== null && (
                  <span className="muted" title={t("session.pathTitle")}>
                    {st.direct ? t("session.direct") : t("session.relayed")}
                  </span>
                )}
                {s.syncActive && s.syncStats.videoDelayMs >= 5 && (
                  <span className="muted" title={t("session.syncTitle")}>
                    {t("session.sync", { ms: Math.round(s.syncStats.videoDelayMs) })}
                  </span>
                )}
                {st.width > 0 && (
                  <span className="muted stat-res">
                    {st.width}×{st.height}
                  </span>
                )}
              </>
            ) : (
              <span className="muted">{sessionStateText(s)}</span>
            )}
          </div>
          {s.encoder && live && (
            <span className={`tag ${s.encoder.hardware ? "hw" : ""}`} title={s.encoder.name}>
              <IconCpu size={13} />
              <span className="tag-text">
                {CODEC_LABEL[s.encoder.codec]} · {s.encoder.hardware ? t("session.hwEncoding") : t("session.swEncoding")}
              </span>
            </span>
          )}
        </div>

        <div className="tb-right">
          {s.viewOnly && <span className="badge" title={t("connect.viewOnlyTip")}><IconEye size={16} />{t("connect.viewOnly")}</span>}
          {live && s.mode === "desktop" && s.hostPlatform === "windows" && (
            <button className="tb-btn icon" title={t("apps.alongside")} aria-label={t("apps.alongside")}
              onClick={() => void openSession(s.code, s.settings, { mode: "application" })}>
              <IconAppWindow size={18} />
            </button>
          )}
          {live && s.appWindow && (
            <>
              <button className="tb-btn" title={t("apps.switch")} aria-label={t("apps.switch")} onClick={() => s.listApplications()}>
                <IconArrowLeft size={17} /><span>{t("apps.switch")}</span>
              </button>
              {!detachedApp && (
                <button className="tb-btn icon" title={t("session.popOut")} aria-label={t("session.popOut")}
                  onClick={() => { if (!s.popOut(0)) setToast(t("apps.blocked")); }}>
                  <IconPopOut size={17} />
                </button>
              )}
            </>
          )}
          {(s.displays.length > 1 || s.extensionState !== null) && (
            <div className="menu-anchor">
              <button className="tb-btn" aria-expanded={menu === "display"} onClick={() => toggleMenu("display")} title={t("session.switchDisplay")}>
                <IconMonitor size={17} />
                <span>
                  {s.extensionActive ? t("extension.toggle") : showingAll ? t("session.allDisplays") : t("session.display", { n: s.currentDisplay + 1 })}
                </span>
                {s.extensionState === "failed" && <IconWarn size={14} />}
                <IconChevron size={14} />
              </button>
              {menu === "display" && (
                <Dropdown onClose={closeMenu} className="display-menu">
                  {s.extensionState !== null && <ExtensionToggle s={s} />}
                  {!s.extensionActive && s.displays.length > 1 && s.displays.map((d) => {
                    const popped = s.isPopped(d.index);
                    const canPop = s.canPopOut(d.index);
                    return (
                      <div key={d.index} className="dd-row">
                        <button
                          className={`dd-item ${(showingAll ? s.shown.includes(d.index) : d.index === s.currentDisplay) ? "active" : ""}`}
                          onClick={() => {
                            // 点一个显示器：只看它；它在单独的窗口里时切到那个窗口
                            if (popped) {
                              setMenu(null);
                              s.focusPopout(d.index);
                              return;
                            }
                            s.selectDisplay(d.index);
                            closeMenu();
                          }}
                        >
                          <span>
                            {t("session.display", { n: d.index + 1 })}
                            {d.primary ? t("session.primary") : ""}
                            {popped && <span className="muted small block">{t("session.inWindow")}</span>}
                          </span>
                          <span className="muted small">
                            {d.width}×{d.height}
                          </span>
                        </button>
                        {(popped || canPop) && (
                          // 放到单独的窗口里 / 放回来（要在点击里开窗口：浏览器只在用户操作里让开）
                          <button
                            className="dd-icon"
                            title={popped ? t("session.popIn") : t("session.popOut")}
                            aria-label={popped ? t("session.popIn") : t("session.popOut")}
                            onClick={() => {
                              if (popped) {
                                s.dockDisplay(d.index);
                                closeMenu();
                              } else {
                                setMenu(null);
                                if (!s.popOut(d.index)) setToast(t("session.popOutFailed"));
                              }
                            }}
                          >
                            {popped ? <IconPopIn size={16} /> : <IconPopOut size={16} />}
                          </button>
                        )}
                      </div>
                    );
                  })}
                  {!s.extensionActive && s.canShowAll && (
                    <>
                      <div className="dd-sep" />
                      <label className="dd-item toggle">
                        <span>
                          {t("session.showAll")}
                          <span className="muted small block">{t("session.showAllHint")}</span>
                          {s.displays.length > s.maxStreams && (
                            <span className="muted small block">{t("session.showAllLimit", { n: s.maxStreams })}</span>
                          )}
                        </span>
                        <input
                          type="checkbox"
                          className="switch"
                          checked={s.allDisplays}
                          onChange={(e) => {
                            s.setAllDisplays(e.target.checked);
                            s.focus();
                          }}
                        />
                      </label>
                      <div className="dd-foot muted small">{t("session.popOutHint")}</div>
                    </>
                  )}
                </Dropdown>
              )}
            </div>
          )}

          <div className="menu-anchor">
            <button className="tb-btn" aria-expanded={menu === "quality"} onClick={() => toggleMenu("quality")}>
              <IconSliders size={17} />
              <span>{t("session.quality")}</span>
            </button>
            {menu === "quality" && <QualityPanel s={s} onClose={closeMenu} />}
          </div>

          {s.mode === "desktop" && <div className="menu-anchor">
            <button className="tb-btn icon" aria-expanded={menu === "keys"} title={t("session.shortcuts")}
              aria-label={t("session.shortcuts")} onClick={() => toggleMenu("keys")}>
              <IconKeyboard size={17} />
            </button>
            {menu === "keys" && (
              <Dropdown onClose={closeMenu}>
                {s.hostActions.length > 0
                  ? // 手机：系统操作（返回、主页……），对方列出了哪些就显示哪些
                    s.hostActions.map((a) => (
                      <button
                        key={a}
                        className="dd-item"
                        onClick={() => {
                          s.sendSystem(a);
                          closeMenu();
                          s.focus();
                        }}
                      >
                        {t(`action.${a}` as const)}
                      </button>
                    ))
                  : combosFor(s.hostPlatform, s.hostOs).map((c) => (
                      <button
                        key={c.label}
                        className="dd-item"
                        onClick={() => {
                          s.sendCombo(c.keys);
                          closeMenu();
                          s.focus();
                        }}
                      >
                        {t(c.label)}
                      </button>
                    ))}
                {s.hostPlatform === "mac" && (
                  <>
                    <div className="dd-sep" />
                    <label className="dd-item toggle">
                      <span>{t("session.swapCtrlCommand")}</span>
                      <input
                        type="checkbox"
                        className="switch"
                        checked={s.swapCtrlCommand}
                        onChange={(e) => {
                          s.setSwapCtrlCommand(e.target.checked);
                          closeMenu();
                          s.focus();
                        }}
                      />
                    </label>
                  </>
                )}
              </Dropdown>
            )}
          </div>}

          {s.mode === "desktop" && <div className="menu-anchor">
            <button
              className="tb-btn icon" aria-expanded={menu === "clipboard"}
              title={t("session.clipboard")}
              aria-label={t("session.clipboard")}
              onClick={() => toggleMenu("clipboard")}
            >
              <IconClipboard size={17} />
              {s.clipboardSync && <span className="tb-dot" />}
            </button>
            {menu === "clipboard" && (
              <Dropdown onClose={closeMenu}>
                <label className="dd-item toggle">
                  <span>
                    {t("session.clipSync")}
                    <span className="muted small block">
                      {t(api.kind === "web" ? "session.clipSyncHintWeb" : "session.clipSyncHint")}
                    </span>
                    <span className="muted small block">
                      {t(api.kind === "web" ? "session.clipFilesHintWeb" : "session.clipFilesHint")}
                    </span>
                  </span>
                  <input
                    type="checkbox"
                    className="switch"
                    checked={s.clipboardSync}
                    onChange={(e) => s.setClipboardSync(e.target.checked)}
                  />
                </label>
                <button
                  className="dd-item"
                  onClick={() => {
                    closeMenu();
                    void typeClipboard();
                  }}
                >
                  <span>
                    {t("session.clipType")}
                    <span className="muted small block">{t("session.clipTypeHint")}</span>
                  </span>
                </button>
              </Dropdown>
            )}
          </div>}
          {!s.application && <div className="menu-anchor">
            <button
              className="tb-btn icon" aria-expanded={menu === "audio"}
              title={s.audioEnabled ? t("session.sound") : t("session.soundMuted")}
              aria-label={s.audioEnabled ? t("session.sound") : t("session.soundMuted")}
              onClick={() => toggleMenu("audio")}
            >
              {s.audioEnabled ? <IconVolume size={17} /> : <IconVolumeOff size={17} />}
              {s.audioEnabled && s.audioError !== null ? (
                <span className="tb-dot warn" />
              ) : (
                s.audioEnabled && s.avSync && <span className="tb-dot" />
              )}
            </button>
            {menu === "audio" && (
              <Dropdown onClose={closeMenu} className="audio-menu">
                <label className="dd-item toggle">
                  <span>
                    {t("session.playSound")}
                    <span className="muted small block">{audioHint(s)}</span>
                  </span>
                  <input
                    type="checkbox"
                    className="switch"
                    checked={s.audioEnabled}
                    onChange={(e) => s.setAudioEnabled(e.target.checked)}
                  />
                </label>
                <label className={`dd-item toggle ${s.audioEnabled ? "" : "disabled"}`}>
                  <span>
                    {t("session.avSync")}
                    <span className="muted small block">{t("session.avSyncHint")}</span>
                    <span className="muted small block">{syncHint(s)}</span>
                  </span>
                  <input
                    type="checkbox"
                    className="switch"
                    checked={s.avSync}
                    disabled={!s.audioEnabled}
                    onChange={(e) => s.setAvSync(e.target.checked)}
                  />
                </label>
              </Dropdown>
            )}
          </div>}
          {s.micState !== null && s.micState !== "unsupported" && (
            // 支持麦克风转发时才显示，Windows 缺驱动时也能打开开关触发安装
            <div className="menu-anchor">
              <button
                className="tb-btn icon" aria-expanded={menu === "mic"}
                title={s.micLive ? t("session.micOn") : t("session.mic")}
                aria-label={s.micLive ? t("session.micOn") : t("session.mic")}
                onClick={() => toggleMenu("mic")}
              >
                {s.micEnabled ? <IconMic size={17} /> : <IconMicOff size={17} />}
                {micProblem(s) ? <span className="tb-dot warn" /> : s.micLive && <span className="tb-dot" />}
              </button>
              {menu === "mic" && (
                <Dropdown onClose={closeMenu} className="audio-menu">
                  <label className="dd-item toggle">
                    <span>
                      {t("mic.send")}
                      <span className="muted small block">{micHint(s)}</span>
                    </span>
                    <input
                      type="checkbox"
                      className="switch"
                      checked={s.micEnabled}
                      onChange={(e) => s.setMicEnabled(e.target.checked)}
                    />
                  </label>
                </Dropdown>
              )}
            </div>
          )}
          {s.privacyState !== null && (
            // 防窥模式：对方说了它的状态才显示（Windows、macOS 被控端）；开不了的也显示，在菜单里说明为什么
            <div className="menu-anchor">
              <button
                className={`tb-btn icon ${privacyActive(s) ? "on" : ""}`} aria-expanded={menu === "privacy"}
                title={s.privacyState === "on" ? t("session.privacyOn") : t("session.privacy")}
                aria-label={s.privacyState === "on" ? t("session.privacyOn") : t("session.privacy")}
                onClick={() => toggleMenu("privacy")}
              >
                {privacyActive(s) ? <IconShield size={17} /> : <IconShieldOff size={17} />}
                {s.privacyState === "failed" ? (
                  <span className="tb-dot warn" />
                ) : (
                  s.privacyState === "on" && <span className="tb-dot" />
                )}
              </button>
              {menu === "privacy" && (
                <Dropdown onClose={closeMenu} className="audio-menu">
                  <label className={`dd-item toggle ${privacyUsable(s) ? "" : "disabled"}`}>
                    <span>
                      {t("privacy.toggle")}
                      <span className="muted small block">{privacyHint(s)}</span>
                    </span>
                    <input
                      type="checkbox"
                      className="switch"
                      checked={privacyActive(s)}
                      disabled={!privacyUsable(s)}
                      onChange={(e) => s.setPrivacy(e.target.checked)}
                    />
                  </label>
                  {privacyUsable(s) && (
                    <>
                      <div className="dd-sep" />
                      <div className="dd-foot muted small">{t("privacy.note")}</div>
                    </>
                  )}
                </Dropdown>
              )}
            </div>
          )}
          {s.gamepadState !== null && pads.length > 0 && (
            // 手柄：对方说了它能不能接、这里也接着手柄（浏览器在手柄上按过键之后才说）时才显示
            <div className="menu-anchor">
              <button
                className="tb-btn icon" aria-expanded={menu === "gamepad"}
                title={s.gamepadSendable ? t("session.gamepadOn") : t("session.gamepad")}
                aria-label={s.gamepadSendable ? t("session.gamepadOn") : t("session.gamepad")}
                onClick={() => toggleMenu("gamepad")}
              >
                <IconController size={17} />
                {s.gamepadEnabled && s.gamepadState !== "ready" ? (
                  <span className="tb-dot warn" />
                ) : (
                  s.gamepadSendable && <span className="tb-dot" />
                )}
              </button>
              {menu === "gamepad" && (
                <Dropdown onClose={closeMenu} className="audio-menu">
                  <label className="dd-item toggle">
                    <span>
                      {t("gamepad.send")}
                      <span className="muted small block">
                        {gamepadHint(s.gamepadState, s.hostPlatform, s.gamepadDetail)}
                      </span>
                    </span>
                    <input
                      type="checkbox"
                      className="switch"
                      checked={s.gamepadEnabled}
                      onChange={(e) => s.setGamepadEnabled(e.target.checked)}
                    />
                  </label>
                  <div className="dd-sep" />
                  <div className="dd-foot muted small">{t("gamepad.pads")}</div>
                  {pads.map((p) => (
                    <div key={p.pad} className="dd-foot small">
                      {t("gamepad.pad", { n: p.pad + 1, name: p.name })}
                      {!p.rumble && <span className="muted"> {t("gamepad.noRumble")}</span>}
                    </div>
                  ))}
                  <div className="dd-sep" />
                  <div className="dd-foot muted small">{t("gamepad.note")}</div>
                </Dropdown>
              )}
            </div>
          )}
          {s.mode === "desktop" && s.hostPlatform !== "android" && s.hostPlatform !== "ios" && (
            // 鼠标：自动 / 桌面 / 游戏（见 input.ts），还有画面里有光标时显不显示本机光标。手机是点触屏的，没有这些
            <div className="menu-anchor">
              <button
                className={`tb-btn icon ${s.mouseMode === "game" ? "on" : ""}`} aria-expanded={menu === "mouse"}
                title={t("session.mouse", { mode: t(`mouse.${s.mouseMode}`) })}
                aria-label={t("session.mouse", { mode: t(`mouse.${s.mouseMode}`) })}
                onClick={() => toggleMenu("mouse")}
              >
                <MouseIcon size={17} />
              </button>
              {menu === "mouse" && <MouseMenu s={s} onClose={closeMenu} />}
            </div>
          )}
          {s.hostPlatform !== "android" && s.hostPlatform !== "ios" && (
            // 文件互传：选文件发给对方，对方发来的在这里下载（见 files.ts；剪贴板里的文件是同一套通道）
            <div className="menu-anchor">
              <button
                className={`tb-btn icon ${menu === "files" || s.remoteFiles ? "on" : ""}`}
                title={t("files.title")}
                onClick={() => toggleMenu("files")}
              >
                <IconFolder size={17} />
              </button>
              {menu === "files" && <FileMenu s={s} onClose={closeMenu} />}
            </div>
          )}
          {api.disk && (
            // 远程磁盘（驱动版）：把对方共享的盘挂成本机的盘符（见 src-tauri/src/mount/windows.rs）
            <div className="menu-anchor">
              <button
                className={`tb-btn icon ${menu === "disk" ? "on" : ""}`}
                title={t("disk.title")}
                onClick={() => toggleMenu("disk")}
              >
                <IconDrive size={17} />
              </button>
              {menu === "disk" && s.sid !== null && (
                <DiskMenu sid={s.sid} onClose={closeMenu} />
              )}
            </div>
          )}
          {(!s.application || (s.appWindow && !detachedApp)) && <div className="menu-anchor">
            <button
              className={`tb-btn icon ${s.scaleMode === "native" ? "on" : ""}`} aria-expanded={menu === "scale"}
              title={t("scale.title")}
              aria-label={t("scale.title")}
              onClick={() => toggleMenu("scale")}
            >
              <IconFit size={17} />
            </button>
            {menu === "scale" && <ScaleMenu s={s} onClose={closeMenu} />}
          </div>}
          <button
            className={`tb-btn icon ${immersive ? "on" : ""}`}
            title={immersive ? t("session.exitFullscreen") : t("session.fullscreen")}
            aria-label={immersive ? t("session.exitFullscreen") : t("session.fullscreen")}
            onClick={fullscreen}
          >
            {immersive ? <IconShrink size={17} /> : <IconExpand size={17} />}
          </button>
          <span className="tb-sep" />
          <button
            className="tb-btn icon danger"
            title={t("session.disconnect")}
            aria-label={t("session.disconnect")}
            onClick={() => closeTab(s.id)}
          >
            <IconPower size={17} />
          </button>
        </div>
      </header>

      <div
        className={`stage ${dropping ? "dropping" : ""}`}
        // 拖到画面上的文件（文件夹也行）：放进对方的剪贴板，在对方那里粘贴（见 files.ts）。桌面版的窗口里拖放由 Tauri 接管
        onDragOver={(e) => {
          if (api.kind !== "web" || !live || !e.dataTransfer.types.includes("Files")) return;
          e.preventDefault();
          if (!s.clipboardSync) {
            e.dataTransfer.dropEffect = "none";
            return;
          }
          e.dataTransfer.dropEffect = "copy";
          if (!dropping) setDropping(true);
        }}
        onDragLeave={(e) => {
          if (e.currentTarget === e.target) setDropping(false);
        }}
        onDrop={(e) => {
          if (api.kind !== "web" || !live) return;
          e.preventDefault();
          setDropping(false);
          if (!s.clipboardSync) return;
          const files = LocalFiles.fromDataTransfer(e.dataTransfer);
          if (files && s.offerFiles(files, true)) setToast(t("session.filesOffered"));
        }}
      >
        {!s.application ? <CanvasHost s={s} interactive={live} /> : live && (
          !s.appWindow ? <ApplicationPicker s={s} /> : detachedApp ? <DetachedApplication s={s} /> : (
            <>
              <CanvasHost s={s} interactive={s.appInteractive} />
              <ApplicationStatus s={s} />
            </>
          )
        )}
        {dropping && <div className="drop-hint">{t("session.dropFiles")}</div>}

        {!live && <SessionOverlay key={s.state} s={s} />}

        {s.notice && (
          <button className="notice" onClick={() => { s.dismissNotice(); s.focus(); }}>
            <IconWarn size={16} />
            <span>{noticeText(s.notice, s.hostPlatform)}</span>
          </button>
        )}
        {live && s.gamePaused && <div className="lock-hint">{t("session.clickToLock")}</div>}
        {s.receive && (
          <div className="files-bar">
            <span className="files-bar-text">
              {s.receive.paused
                ? t("files.paused", { name: s.receive.name })
                : t("files.receiving", {
                    name: s.receive.name,
                    pct: s.receive.total > 0 ? Math.floor((s.receive.done * 100) / s.receive.total) : 0,
                  })}
            </span>
            <button className="ghost-btn small" onClick={() => s.toggleReceivePause()}>
              {s.receive.paused ? t("files.resume") : t("files.pause")}
            </button>
            <button className="ghost-btn small" onClick={() => s.cancelReceive()}>
              {t("files.cancel")}
            </button>
          </div>
        )}
        {!s.receive && s.remoteFiles && (
          <div className="files-bar">
            <span className="files-bar-text">
              {s.download
                ? t("session.downloading", {
                    pct: s.download.total > 0 ? Math.floor((s.download.done * 100) / s.download.total) : 0,
                  })
                : t("session.remoteFiles", {
                    n: s.remoteFiles.items.length,
                    names: s.remoteFiles.items
                      .slice(0, 3)
                      .map((i) => i.path[0])
                      .join("、")
                      .concat(s.remoteFiles.items.length > 3 ? "…" : ""),
                  })}
            </span>
            <button className="primary-btn small" disabled={s.download !== null} onClick={() => void s.downloadRemoteFiles()}>
              {t("session.download")}
            </button>
            <button className="ghost-btn small" disabled={s.download !== null} onClick={() => s.dismissRemoteFiles()}>
              ✕
            </button>
          </div>
        )}
        {toast && <div className="toast" role="status">{toast}</div>}
      </div>
    </div>
  );
}

/** 文件互传：选文件发给对方；对方发来的在这里下载（改配置、等对方接收都不用） */
function FileMenu({ s, onClose }: { s: RemoteSession; onClose: () => void }) {
  const t = useT();
  const [sent, setSent] = useState<number | null>(null);
  const [needSync, setNeedSync] = useState(false);
  const offer = (files: FileList | null) => {
    if (!files || files.length === 0) return;
    const local = LocalFiles.fromFiles(Array.from(files));
    if (!local) {
      setNeedSync(false);
      return;
    }
    if (s.offerFiles(local, true)) {
      setSent(files.length);
      setNeedSync(false);
    } else {
      // 剪贴板同步关着或者还没连上（见 RemoteSession.offerFiles）
      setSent(null);
      setNeedSync(true);
    }
  };
  const incoming = s.remoteFiles;
  return (
    <Popover className="dropdown file-menu" onClose={onClose}>
      <div className="dd-title pop-title">{t("files.title")}</div>

      <label className="dd-item mode">
        <IconFolder size={18} />
        <span>
          {t("files.pick")}
          <span className="muted small block">{t("files.pickHint")}</span>
        </span>
        <input
          type="file"
          multiple
          hidden
          onChange={(e) => {
            offer(e.target.files);
            e.target.value = "";
          }}
        />
      </label>
      {sent !== null && <div className="dd-foot small">{t("files.sent", { n: sent })}</div>}
      {needSync && <div className="dd-foot small warn">{t("files.needSync")}</div>}

      <div className="dd-sep" />
      {s.receive ? (
        <>
          <div className="dd-foot small">
            {s.receive.paused
              ? t("files.paused", { name: s.receive.name })
              : t("files.receiving", {
                  name: s.receive.name,
                  pct: s.receive.total > 0 ? Math.floor((s.receive.done * 100) / s.receive.total) : 0,
                })}
          </div>
          <div className="dd-row">
            <button className="primary-btn small" onClick={() => s.toggleReceivePause()}>
              {s.receive.paused ? t("files.resume") : t("files.pause")}
            </button>
            <button className="ghost-btn small" onClick={() => s.cancelReceive()}>
              {t("files.cancel")}
            </button>
          </div>
        </>
      ) : api.recv && s.remoteFiles ? (
        <>
          <div className="dd-foot small">
            {t("files.incoming", {
              n: s.remoteFiles.items.length,
              names: s.remoteFiles.items.slice(0, 3).map((i) => i.path[0]).join("、"),
            })}
          </div>
          <div className="dd-row">
            <button className="primary-btn small" onClick={() => void s.receiveFiles()}>
              {t("files.startReceive")}
            </button>
            <button className="ghost-btn small" onClick={() => s.dismissRemoteFiles()}>
              {t("files.discard")}
            </button>
          </div>
        </>
      ) : incoming ? (
        <>
          <div className="dd-foot small">
            {t("files.incoming", { n: incoming.items.length, names: incoming.items.slice(0, 3).map((i) => i.path[0]).join("、") })}
          </div>
          {s.download && (
            <div className="dd-foot small">
              {t("session.downloading", {
                pct: s.download.total > 0 ? Math.floor((s.download.done * 100) / s.download.total) : 0,
              })}
            </div>
          )}
          <div className="dd-row">
            <button className="primary-btn small" disabled={s.download !== null} onClick={() => void s.downloadRemoteFiles()}>
              {t("session.download")}
            </button>
            <button className="ghost-btn small" disabled={s.download !== null} onClick={() => s.dismissRemoteFiles()}>
              {t("files.discard")}
            </button>
          </div>
        </>
      ) : s.receivedTo ? (
        <div className="dd-foot small">{t("files.savedTo", { path: s.receivedTo })}</div>
      ) : (
        <div className="dd-foot small muted">{t("files.none")}</div>
      )}
      <div className="dd-sep" />
      <div className="dd-foot muted small">{t("files.hint")}</div>
    </Popover>
  );
}

/** 远程磁盘：对方共享了哪些盘，挂成本机的哪个盘符，卸掉 */
function DiskMenu({ sid, onClose }: { sid: number; onClose: () => void }) {
  const disk = api.disk!;
  const [roots, setRoots] = useState<DiskRoot[] | null>(null);
  const [mounted, setMounted] = useState<DiskMount[]>([]);
  const [busy, setBusy] = useState(false);
  const [err, setErr] = useState<string | null>(null);
  // 反向：本机的盘挂到对方电脑上（和设置 → 本机的开关是同一份设置）
  const [local, setLocal] = useState<HostState["disks"]>(null);
  const refresh = useCallback(() => {
    disk.mounts(sid).then(setMounted, () => setMounted([]));
  }, [disk, sid]);
  useEffect(() => {
    let live = true;
    disk.roots(sid).then(
      (r) => live && setRoots(r),
      (e) => live && setErr(errorText(e)),
    );
    refresh();
    const off = api.host?.onChanged((st) => live && setLocal(st.disks ?? null));
    api.host?.state().then((st) => live && setLocal(st.disks ?? null), () => {});
    return () => {
      live = false;
      off?.();
    };
  }, [disk, sid, refresh]);
  /** 反向共享：本机的哪个盘挂在对方电脑上（空列表就是"一个都没挂"） */
  const revOn = (name: string) =>
    !!local && local.toRemote && local.toRemoteOnly.includes(name);
  const revToggle = (name: string, checked: boolean) => {
    if (!local) return;
    const list = checked
      ? [...new Set([...local.toRemoteOnly, name])]
      : local.toRemoteOnly.filter((d) => d !== name);
    rev({ on: true, write: local.toRemoteWrite, only: list });
  };
  const rev = (a: { on: boolean; write: boolean; only: string[] }) => {
    hostAction({ cmd: "setShareToRemote", ...a });
    setLocal((v) => (v ? { ...v, toRemote: a.on, toRemoteWrite: a.write, toRemoteOnly: a.only } : v));
  };
  const running = (id: string) => mounted.find((m) => m.root === id);
  return (
    <Popover className="dropdown disk-menu" onClose={onClose}>
      <div className="dd-title pop-title">{t("disk.title")}</div>
      {err && <div className="dd-foot small warn">{err}</div>}
      {roots === null ? (
        <div className="dd-foot small">{t("disk.loading")}</div>
      ) : roots.length === 0 ? (
        <div className="dd-foot small muted">{t("disk.none")}</div>
      ) : (
        roots.map((r) => {
          const m = running(r.name);
          return (
            <div key={r.name} className="dd-row">
              <span className="dd-name">{r.name}</span>
              <span className="muted small">{r.write ? t("disk.readWrite") : t("disk.readOnly")}</span>
              {m ? (
                <button
                  className="ghost-btn small"
                  disabled={busy}
                  onClick={() => {
                    setBusy(true);
                    setErr(null);
                    disk
                      .unmount(sid, r.name)
                      .then(refresh, (e) => setErr(errorText(e)))
                      .finally(() => setBusy(false));
                  }}
                >
                  {t("disk.unmount", { letter: m.letter })}
                </button>
              ) : (
                <button
                  className="primary-btn small"
                  disabled={busy}
                  onClick={() => {
                    setBusy(true);
                    setErr(null);
                    disk
                      .mount(sid, r.name, null, !r.write)
                      .then(
                        (info) => {
                          refresh();
                          setErr(t("disk.mounted", { letter: info.letter }));
                        },
                        (e) => setErr(errorText(e)),
                      )
                      .finally(() => setBusy(false));
                  }}
                >
                  {t("disk.mount")}
                </button>
              )}
            </div>
          );
        })
      )}
      {mounted.length > 0 && (
        <>
          <div className="dd-sep" />
          {mounted.map((m) => (
            <div key={m.letter} className="dd-foot small">
              {t("disk.mountedAt", { letter: m.letter, root: m.root })}
            </div>
          ))}
        </>
      )}
      {local && local.local.length > 0 && (
        <>
          <div className="dd-sep" />
          <div className="dd-title pop-title small">{t("disks.reverseTitle")}</div>
          <div className="dd-row">
            <span className="dd-name">{t("disks.reverseShare")}</span>
            <button
              className={local.toRemote ? "ghost-btn small" : "primary-btn small"}
              onClick={() =>
                // 打开只是"允许共享"：一个盘都不挂，等下面手动勾；关掉就是全部卸掉
                rev({ on: !local.toRemote, write: local.toRemoteWrite, only: [] })
              }
            >
              {local.toRemote ? t("common.off") : t("common.on")}
            </button>
          </div>
          {local.local.map((name) => (
            <div key={name} className="dd-row">
              <span className="dd-name">{name}</span>
              <span className="muted small">{t("disks.reverseDrive")}</span>
              <button
                className={revOn(name) ? "ghost-btn small" : "primary-btn small"}
                disabled={!local.toRemote}
                onClick={() => revToggle(name, !revOn(name))}
              >
                {revOn(name) ? t("disk.unmount", { letter: name }) : t("disk.mount")}
              </button>
            </div>
          ))}
          <div className="dd-foot muted small">{t("disks.reverseHint")}</div>
        </>
      )}
      <div className="dd-sep" />
      <div className="dd-foot muted small">{t("disk.hint")}</div>
    </Popover>
  );
}

/** 鼠标菜单：三种模式（点了马上生效，游戏模式马上锁定指针），画面里有光标时显不显示本机光标，怎么放开鼠标 */
function MouseMenu({ s, onClose }: { s: RemoteSession; onClose: () => void }) {
  const localCursor = useStore((st) => st.localCursor);
  const game = s.mouseMode === "game";
  return (
    <Dropdown onClose={onClose} className="mouse-menu">
      <div className="dd-title pop-title">{t("mouse.title")}</div>
      {MOUSE_MODES.map((m) => {
        const Icon = MOUSE_ICONS[m];
        return (
          <button
            key={m}
            className={`dd-item mode ${s.mouseMode === m ? "active" : ""}`}
            onClick={() => {
              // 在点击里换：游戏模式要马上锁定指针，浏览器只在用户操作里让锁定
              s.setMouseMode(m);
              onClose();
            }}
          >
            <Icon size={18} />
            <span>
              {t(`mouse.${m}`)}
              <span className="muted small block">{t(`mouse.${m}.hint`)}</span>
            </span>
          </button>
        );
      })}
      <div className="dd-sep" />
      <label className={`dd-item toggle ${game ? "disabled" : ""}`}>
        <span>
          {t("mouse.localCursor")}
          <span className="muted small block">{t(game ? "mouse.localCursor.game" : "mouse.localCursor.hint")}</span>
        </span>
        <input
          type="checkbox"
          className="switch"
          checked={localCursor}
          disabled={game}
          onChange={(e) => store.setLocalCursor(e.target.checked)}
        />
      </label>
      <div className="dd-sep" />
      <div className="dd-foot muted small">{t("mouse.footer")}</div>
    </Dropdown>
  );
}

/** 显示方式：适应窗口 / 原始大小 / 本地放大，以及原始大小时的滚屏方式（见 scroll-style.ts） */
function ScaleMenu({ s, onClose }: { s: RemoteSession; onClose: () => void }) {
  const scrollStyle = useStore((st) => st.scrollStyle);
  // 放大时只用滚动条（自动滚动、边缘滚动只用在 1:1）：滚屏方式先不能选，原因写在 title 里
  const zoomed = s.scaleMode === "native" && s.zoom !== 1;
  return (
    <Dropdown onClose={onClose} className="scale-menu">
      {SCALE_MODES.map((m) => (
        <button
          key={m}
          className={`dd-item ${s.scaleMode === m && (m === "fit" || s.zoom === 1) ? "active" : ""}`}
          aria-pressed={s.scaleMode === m && (m === "fit" || s.zoom === 1)}
          onClick={() => {
            s.setScaleMode(m);
            onClose();
          }}
        >
          {t(`scale.${m}`)}
        </button>
      ))}
      <div className="dd-sep" />
      {ZOOM_LEVELS.map((zoom) => (
        <button
          key={zoom}
          className={`dd-item ${s.scaleMode === "native" && s.zoom === zoom ? "active" : ""}`}
          aria-pressed={s.scaleMode === "native" && s.zoom === zoom}
          onClick={() => {
            s.setScaleMode("native", zoom);
            onClose();
          }}
        >
          {t("scale.zoomPercent", { percent: zoom * 100 })}
        </button>
      ))}
      <div className="dd-sep" />
      <div className="dd-title pop-title">{t("scale.scrollStyle")}</div>
      {SCROLL_STYLES.map((m) => (
        <button
          key={m}
          className={`dd-item ${scrollStyle === m ? "active" : ""}`}
          disabled={zoomed}
          title={zoomed ? t("scale.zoomScrollbar") : undefined}
          onClick={() => {
            store.setScrollStyle(m);
            onClose();
          }}
        >
          {t(`scroll.${m}`)}
        </button>
      ))}
    </Dropdown>
  );
}

function audioHint(s: RemoteSession): string {
  if (!s.audioEnabled) return t("audio.muted");
  if (s.audioError !== null) return t("notice.audioFailed", { detail: s.audioError });
  const st = s.audio.stats;
  return st ? t("audio.jitter", { ms: Math.round(st.targetMs) }) : t("audio.remote");
}

/** 麦克风打开了、但声音没发过去（本机采集不了，或者对方现在接不了） */
function micProblem(s: RemoteSession): boolean {
  return s.micError !== null || (s.micEnabled && s.micState !== "ready");
}

function micHint(s: RemoteSession): string {
  if (s.micError !== null) return t(`mic.local.${s.micError}` as const);
  const device = "Airhand Microphone";
  switch (s.micState) {
    case "noDriver":
      return t("mic.noDriver");
    case "preparing":
      return t("mic.preparing");
    // 旧版本的 Windows 被控端（用 Steam Streaming Microphone）才会说的
    case "noDevice":
      return t("mic.noDevice");
    case "steamMissing":
      return t("mic.steamMissing");
    case "setupFailed":
      return t("mic.setupFailed", { detail: s.micDetail ?? "—" });
    case "busy":
      return t("mic.busy");
    case "failed":
      return t("mic.failed", { device, detail: s.micDetail ?? "—" });
    default: {
      const hint = t(s.micLive ? "mic.live" : "mic.ready", { device });
      return s.hostPlatform === "mac" ? `${hint} ${t("mic.macPermission")}` : hint;
    }
  }
}

/** 复用显示器菜单里的原生复选框样式，状态由对方确认 */
function ExtensionToggle({ s }: { s: RemoteSession }) {
  const id = useId();
  const state = s.extensionState;
  if (state === null) return null;
  const hint = state === "unavailable" ? t(s.hostPlatform === "mac" ? "extension.unavailableMac" : "privacy.unavailable")
    : state === "privacy" ? t("extension.privacy")
    : !s.extensionUsable ? t("extension.popouts")
    : t(`extension.${state}`);
  return (
    <label className={`dd-item toggle ${s.extensionUsable ? "" : "disabled"}`} htmlFor={id}>
      <span>
        <span id={`${id}-title`}>{t("extension.toggle")}</span>
        <span id={`${id}-hint`} className="muted small block" aria-live="polite">{hint}</span>
      </span>
      <input
        id={id} type="checkbox" {...{ switch: "" }} role="switch" className="switch"
        aria-labelledby={`${id}-title`} aria-describedby={`${id}-hint`}
        checked={s.extensionActive} disabled={!s.extensionUsable}
        onChange={(e) => s.setExtension(e.target.checked)}
      />
    </label>
  );
}

/** 防窥模式开着或者正在打开 */
function privacyActive(s: RemoteSession): boolean {
  return s.privacyState === "on" || s.privacyState === "starting";
}

/** 对方能开防窥模式（Windows 装了虚拟显示器驱动、Mac 允许了辅助功能，设置也允许） */
function privacyUsable(s: RemoteSession): boolean {
  return s.privacyState !== "unavailable" && s.privacyState !== "notAllowed";
}

/** 防窥模式现在怎么样。对方是 Mac 时不换虚拟显示器，开不了的原因也不一样 */
function privacyHint(s: RemoteSession): string {
  const mac = s.hostPlatform === "mac";
  switch (s.privacyState) {
    case "unavailable":
      return t(mac ? "privacy.unavailableMac" : "privacy.unavailable");
    case "notAllowed":
      return t("privacy.notAllowed");
    case "starting":
      return t(mac ? "privacy.startingMac" : "privacy.starting");
    case "on":
      return t("privacy.on");
    case "failed":
      return t("privacy.failed", { detail: s.privacyDetail ?? "—" });
    default:
      return t(mac ? "privacy.offMac" : "privacy.off");
  }
}

function syncHint(s: RemoteSession): string {
  if (!s.audioEnabled) return t("sync.needSound");
  const { skewMs, videoDelayMs, extraMs } = s.syncStats;
  if (skewMs === null) return t("sync.waiting");
  const skew = Math.round(skewMs);
  if (!s.avSync) return skew >= 0 ? t("sync.audioLate", { ms: skew }) : t("sync.videoLate", { ms: -skew });
  const before = skew >= 0 ? t("sync.wasAudioLate", { ms: skew }) : t("sync.wasVideoLate", { ms: -skew });
  if (extraMs > 0) return t("sync.audioDelayed", { ms: Math.round(extraMs), before });
  return t("sync.videoDelayed", { ms: Math.round(videoDelayMs), before });
}

/** 全屏时切换到其它连接（标签栏藏起来了），仍然保持全屏 */
function SessionSwitcher({ current, onClose }: { current: RemoteSession; onClose: () => void }) {
  const sessions = useStore((st) => st.sessions);
  return (
    <Dropdown onClose={onClose} className="left session-menu">
      {sessions.map((x) => (
        <SwitcherItem
          key={x.id}
          s={x}
          active={x === current}
          onPick={() => {
            onClose();
            store.setView(x.id);
          }}
        />
      ))}
    </Dropdown>
  );
}

function SwitcherItem({ s, active, onPick }: { s: Session; active: boolean; onPick: () => void }) {
  useSession(s);
  const title = useSessionTitle(s);
  return (
    <button className={`dd-item ${active ? "active" : ""}`} onClick={onPick}>
      <span className="dd-main">
        <span className={`dot ${s.state}`} />
        <span className="ellipsis">{title}</span>
        {s.kind === "desktop" && s.viewOnly && <span className="badge">{t("connect.viewOnly")}</span>}
      </span>
      <span className="muted small">{s.state === "live" ? fmtCode(s.code) : sessionStateText(s)}</span>
    </button>
  );
}

function Dropdown({ children, onClose, className = "" }: { children: ReactNode; onClose: () => void; className?: string }) {
  return (
    <Popover className={`dropdown ${className}`} onClose={onClose}>
      {children}
    </Popover>
  );
}
