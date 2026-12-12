import { AccountSettings } from "./AccountPanel";
import { AdminPanel } from "./AdminPanel";
import { LockSettings } from "./ClientLockSettings";
import { codeChars, codeToNumber } from "../lib/code";
// 设置：齿轮按钮打开，占满窗口（不是弹出层），左边是各部分，右边是内容。Esc 或"返回"回到原来的页面。
//
// * 通用：外观（跟随系统 / 浅色 / 深色）、语言、本机名称；
// * 本机（桌面版）：被控端的选项（开机自动启动、结束远程后锁屏、允许远程终端……）、控制码和配对码的更换、忘掉配对过的设备。
//   以前这些都在托盘菜单里；
// * 服务器：连接状态、地址和证书指纹（桌面版可以改）；
// * 更新（桌面版，有更新源的构建才有）；
// * 关于：版本、配置文件、快捷键、卸载（macOS）、退出 Airhand。
import { useEffect, useId, useState, type ReactNode } from "react";
import { api, toProblem, type HostState, type Problem, type ServerConfig, type UpdateChannel, type UpdateStatus } from "../lib/api";
import { hostAction } from "../lib/actions";
import { setLang, t, useLang, useT, type Lang, type MsgKey } from "../lib/i18n";
import { problemText, updateProblemText } from "../lib/messages";
import { OS } from "../lib/platform";
import { normalizeFingerprint, validServer } from "../lib/server-config";
import { serverStatus, store, useStore, type SettingsSection } from "../lib/store";
import { THEMES, setThemePref, useResolvedTheme, useThemePref, type ThemePref } from "../lib/theme";
import {
  IconArrowLeft,
  IconCheck,
  IconContrast,
  IconCopy,
  IconDownload,
  IconInfo,
  IconLogOut,
  IconMonitor,
  IconMoon,
  IconRefresh,
  IconServer,
  IconSettings,
  IconSun,
  IconTrash,
  IconWarn,
} from "./Icons";
import { Logo } from "./Logo";

const SECTIONS: { id: SettingsSection; label: MsgKey; icon: typeof IconSettings }[] = [
  { id: "general", label: "settings.general", icon: IconSettings },
  { id: "host", label: "settings.host", icon: IconMonitor },
  { id: "server", label: "settings.server", icon: IconServer },
  // 网页控制台才有：管理已注册的账号、删占着控制码的旧设备、改访问密码
  { id: "admin", label: "settings.admin", icon: IconSettings },
  { id: "updates", label: "settings.updates", icon: IconDownload },
  { id: "about", label: "settings.about", icon: IconInfo },
];

export function SettingsView() {
  const t = useT();
  const current = useStore((s) => s.settingsSection);
  const host = useStore((s) => s.host);
  const update = useStore((s) => s.update);
  const hasHost = !!api.host && !!host?.available;
  const hasUpdates = !!api.updates && !!update?.enabled;
  const shown = SECTIONS.filter((s) =>
    s.id === "host" ? hasHost : s.id === "updates" ? hasUpdates : s.id === "admin" ? api.kind === "web" : true,
  );
  // 这一部分没有了（例如网页版没有本机）：显示第一部分
  const section = shown.some((s) => s.id === current) ? current : "general";

  // Esc 回到原来的页面（正在输入、弹出层或对话框开着时不算）
  useEffect(() => {
    const esc = (e: KeyboardEvent) => {
      if (e.key !== "Escape" || e.defaultPrevented) return;
      const el = document.activeElement;
      if (el instanceof HTMLInputElement || el instanceof HTMLTextAreaElement) return;
      if (document.querySelector("dialog[open], .popover")) return;
      store.closeSettings();
    };
    window.addEventListener("keydown", esc);
    return () => window.removeEventListener("keydown", esc);
  }, []);

  return (
    <div className="settings">
      <nav className="settings-nav" aria-label={t("settings.title")}>
        <button className="settings-back" onClick={store.closeSettings}>
          <IconArrowLeft size={16} />
          <span>{t("settings.back")}</span>
        </button>
        <div className="settings-nav-title">{t("settings.title")}</div>
        {shown.map((s) => (
          <button
            key={s.id}
            className={`nav-item ${section === s.id ? "active" : ""}`}
            aria-current={section === s.id ? "page" : undefined}
            onClick={() => store.setSettingsSection(s.id)}
          >
            <s.icon size={16} />
            <span>{t(s.label)}</span>
            {s.id === "updates" && update?.state === "available" && <span className="nav-dot" />}
          </button>
        ))}
      </nav>
      <div className="settings-body">
        <div className="settings-page" key={section}>
          {section === "general" && <GeneralPage />}
          {section === "host" && host && <HostPage host={host} />}
          {section === "server" && <ServerPage />}
          {section === "admin" && <AdminPage />}
          {section === "updates" && update && <UpdatesPage u={update} />}
          {section === "about" && <AboutPage />}
        </div>
      </div>
    </div>
  );
}

// ───────────────────────── 通用的小部件 ─────────────────────────

function Group({ title, children, foot }: { title?: string; children: ReactNode; foot?: ReactNode }) {
  return (
    <section className="group">
      {title && <h2 className="group-title">{title}</h2>}
      <div className="rows">{children}</div>
      {foot && <div className="group-foot">{foot}</div>}
    </section>
  );
}

function Row({ title, desc, children, stack }: { title: ReactNode; desc?: ReactNode; children?: ReactNode; stack?: boolean }) {
  return (
    <div className={`row ${stack ? "stack" : ""}`}>
      <div className="row-text">
        <div className="row-title">{title}</div>
        {desc && <div className="row-desc">{desc}</div>}
      </div>
      {children && <div className="row-control">{children}</div>}
    </div>
  );
}

/**
 * 一个开关。改了之后先显示新的值，等 Rust 那边改好了（状态跟着变）再以它为准；一直没变（没改成）就过一会儿退回去
 */
function ToggleRow({
  title,
  desc,
  checked,
  disabled,
  onChange,
  children,
}: {
  title: string;
  desc?: ReactNode;
  checked: boolean;
  disabled?: boolean;
  onChange: (on: boolean) => void;
  children?: ReactNode;
}) {
  const id = useId();
  const [pending, setPending] = useState<boolean | null>(null);
  useEffect(() => {
    if (pending !== null && checked === pending) setPending(null);
  }, [checked, pending]);
  useEffect(() => {
    if (pending === null) return;
    const timer = window.setTimeout(() => setPending(null), 5000);
    return () => clearTimeout(timer);
  }, [pending]);
  return (
    <div className={`row ${disabled ? "disabled" : ""}`}>
      <div className="row-text">
        <label className="row-title" htmlFor={id}>
          {title}
        </label>
        {desc && <div className="row-desc">{desc}</div>}
        {children}
      </div>
      <div className="row-control">
        <input
          id={id}
          type="checkbox"
          role="switch"
          className="switch"
          checked={pending ?? checked}
          disabled={disabled}
          onChange={(e) => {
            setPending(e.target.checked);
            onChange(e.target.checked);
          }}
        />
      </div>
    </div>
  );
}

/** 复制一段文字，复制好了显示一会儿"已复制" */
function CopyButton({ text }: { text: string }) {
  const t = useT();
  const [done, setDone] = useState(false);
  useEffect(() => {
    if (!done) return;
    const timer = window.setTimeout(() => setDone(false), 1500);
    return () => clearTimeout(timer);
  }, [done]);
  return (
    <button
      className={`ghost-btn small ${done ? "done" : ""}`}
      onClick={() =>
        void navigator.clipboard?.writeText(text).then(
          () => setDone(true),
          () => {},
        )
      }
    >
      {done ? <IconCheck size={14} /> : <IconCopy size={14} />}
      <span>{t(done ? "common.copied" : "common.copy")}</span>
    </button>
  );
}

// ───────────────────────── 通用 ─────────────────────────

function GeneralPage() {
  const t = useT();
  const app = useStore((s) => s.app);
  const web = api.kind === "web";
  return (
    <>
      <h1 className="page-title">{t("settings.general")}</h1>
      <Group title={t("settings.appearance")}>
        <div className="row stack">
          <ThemePicker />
        </div>
      </Group>
      <Group title={t("settings.language")}>
        <Row title="Language / 语言">
          <LangSwitch />
        </Row>
      </Group>
      <Group>
        <Row title={t("settings.name")} desc={t(web ? "settings.nameHintWeb" : "settings.nameHint")}>
          {web || !api.device ? (
            <span className="row-value" title={app?.hostname}>
              {app?.hostname || t("common.thisComputer")}
            </span>
          ) : (
            <NameField current={app?.selfName || ""} fallback={app?.hostname || ""} />
          )}
        </Row>
      </Group>
    </>
  );
}

/** 本机名字：自己起的名字（空 = 用计算机名）。别人在列表里看到的就是它 */
function NameField({ current, fallback }: { current: string; fallback: string }) {
  const t = useT();
  const [value, setValue] = useState(current);
  const [busy, setBusy] = useState(false);
  const [saved, setSaved] = useState(false);
  const [error, setError] = useState<string | null>(null);

  useEffect(() => setValue(current), [current]);

  const apply = async () => {
    if (!api.device || busy) return;
    setBusy(true);
    setError(null);
    try {
      await api.device.setSelfName(value.trim());
      // 名字是在后端（服务 / 主窗口）保存的，界面上的那份是启动时读的：改完重新取一次，
      // 不然切到别的页面再回来又显示旧名字（见 config::self_name）
      const info = await api.appInfo();
      store.setApp(info);
      setSaved(true);
      window.setTimeout(() => setSaved(false), 1500);
    } catch (e) {
      setError(problemText(toProblem(e)));
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="row-control">
      <input
        className="row-input"
        value={value}
        placeholder={fallback || t("common.thisComputer")}
        aria-label={t("settings.name")}
        onChange={(e) => setValue(e.target.value)}
        onKeyDown={(e) => {
          if (e.key === "Enter") void apply();
        }}
      />
      <button className="primary small" disabled={busy} onClick={() => void apply()}>
        {saved ? t("common.saved") : t("common.save")}
      </button>
      {error && <span className="field-error">{error}</span>}
    </div>
  );
}

const THEME_ICONS: Record<ThemePref, typeof IconSun> = { system: IconContrast, light: IconSun, dark: IconMoon };

/** 外观：三个选项，每个带一小块预览。跟随系统时写出系统现在是什么 */
function ThemePicker() {
  const t = useT();
  const pref = useThemePref();
  const resolved = useResolvedTheme();
  const choose = (p: ThemePref) => {
    setThemePref(p);
    void api.setTheme(p);
  };
  return (
    <div className="theme-picker">
      <div className="theme-options" role="radiogroup" aria-label={t("settings.appearance")}>
        {THEMES.map((p) => {
          const Icon = THEME_ICONS[p];
          return (
            <button
              key={p}
              role="radio"
              aria-checked={pref === p}
              className={`theme-option ${pref === p ? "active" : ""}`}
              onClick={() => choose(p)}
            >
              <span className={`theme-preview ${p}`} aria-hidden>
                <span className="tp-bar" />
                <span className="tp-card" />
                <span className="tp-card" />
              </span>
              <span className="theme-label">
                <Icon size={15} />
                {t(`theme.${p}`)}
              </span>
            </button>
          );
        })}
      </div>
      {pref === "system" && <div className="row-desc">{t(`theme.systemNow.${resolved}`)}</div>}
    </div>
  );
}

/** 每个选项都用它自己的语言书写，看不懂当前语言的人也能找到 */
const LANGS: { id: Lang; label: string }[] = [
  { id: "zh", label: "简体中文" },
  { id: "en", label: "English" },
];

export function LangSwitch() {
  const lang = useLang();
  const choose = (l: Lang) => {
    setLang(l);
    // 同步给 Rust 端：托盘菜单、之后产生的提示与错误
    void api.setLanguage(l);
  };
  return (
    <div className="segmented" role="group" aria-label="Language / 语言">
      {LANGS.map((l) => (
        <button key={l.id} className={lang === l.id ? "active" : ""} aria-pressed={lang === l.id} onClick={() => choose(l.id)}>
          {l.label}
        </button>
      ))}
    </div>
  );
}

// ───────────────────────── 本机 ─────────────────────────

/** 设置 → 本机：把本机的哪些盘共享给控制端（勾选即生效，不用改配置文件） */
function DiskSharing({ disks }: { disks: NonNullable<HostState["disks"]> }) {
  const t = useT();
  // 空的是"全部"：界面上都是勾上的
  const on = (name: string) => disks.only.length === 0 || disks.only.includes(name);
  const save = (share: boolean, write: boolean, only: string[]) =>
    hostAction({ cmd: "setShareDisks", on: share, write, only });

  const toggle = (name: string, checked: boolean) => {
    const now = disks.local.filter((d) => (checked ? true : on(d)));
    // 勾上的正好是全部时写空的（以后加盘自动共享）
    const list = checked ? [...new Set([...now, name])] : now.filter((d) => d !== name);
    const only = list.length === disks.local.length ? [] : list;
    save(disks.share, disks.write, only);
  };

  return (
    <Group title={t("disks.title")}>
      <ToggleRow
        title={t("disks.share")}
        desc={t("disks.hint")}
        checked={disks.share}
        onChange={(share) => save(share, disks.write, disks.only)}
      />
      {disks.share && (
        <>
          {disks.local.map((name) => (
            <ToggleRow
              key={name}
              title={name}
              desc={t("disks.drive")}
              checked={on(name)}
              onChange={(checked) => toggle(name, checked)}
            />
          ))}
          <ToggleRow
            title={t("disks.write")}
            desc={t("disks.writeHint")}
            checked={disks.write}
            onChange={(write) => save(true, write, disks.only)}
          />
        </>
      )}
      <ToggleRow
        title={t("disks.keep")}
        desc={t("disks.keepHint")}
        checked={disks.keep}
        onChange={(on) => hostAction({ cmd: "setKeepDisks", on })}
      />
    </Group>
  );
}

/** 反向共享：把我的盘挂到对方的电脑上（远程改的文件直接落到本机盘） */
function DiskReverse({ disks }: { disks: NonNullable<HostState["disks"]> }) {
  const t = useT();
  const on = (name: string) =>
    disks.toRemoteOnly.length === 0 || disks.toRemoteOnly.includes(name);
  const save = (share: boolean, write: boolean, only: string[]) =>
    hostAction({ cmd: "setShareToRemote", on: share, write, only });

  const toggle = (name: string, checked: boolean) => {
    const now = disks.local.filter((d) => (checked ? true : on(d)));
    const list = checked ? [...new Set([...now, name])] : now.filter((d) => d !== name);
    if (list.length === 0) {
      // 一个都不留：关掉反向共享（空列表在配置里是"全部"，不能表示"一个都不挂"）
      save(false, disks.toRemoteWrite, []);
      return;
    }
    const only = list.length === disks.local.length ? [] : list;
    save(true, disks.toRemoteWrite, only);
  };

  return (
    <Group title={t("disks.reverseTitle")}>
      <ToggleRow
        title={t("disks.reverseShare")}
        desc={t("disks.reverseHint")}
        checked={disks.toRemote}
        onChange={(share) => save(share, disks.toRemoteWrite, disks.toRemoteOnly)}
      />
      {disks.toRemote && (
        <>
          {disks.local.map((name) => (
            <ToggleRow
              key={name}
              title={name}
              desc={t("disks.reverseDrive")}
              checked={on(name)}
              onChange={(checked) => toggle(name, checked)}
            />
          ))}
          <ToggleRow
            title={t("disks.reverseWrite")}
            desc={t("disks.reverseWriteHint")}
            checked={disks.toRemoteWrite}
            onChange={(write) => save(true, write, disks.toRemoteOnly)}
          />
        </>
      )}
    </Group>
  );
}

function HostPage({ host }: { host: HostState }) {
  const t = useT();
  const awdl = host.pauseAwdl;
  const autostart = host.autostart;
  const running = host.runtime === "running";
  const autostartTitle = OS === "win" && !host.userInstall ? t("autostart.service") : t("autostart.user");
  const autostartHint =
    autostart?.note === "notInstalled"
      ? t("autostart.notInstalled")
      : autostart?.note === "needsApproval"
        ? t("autostart.needsApproval")
        : OS === "mac"
          ? t("autostart.macHint")
          : t(host.userInstall ? "autostart.userHint" : "autostart.serviceHint");
  return (
    <>
      <h1 className="page-title">{t("settings.host")}</h1>
      {host.userInstall && (
        <div className="alert">
          <IconInfo size={16} />
          <span className="alert-text">{t("settings.userInstall")}</span>
        </div>
      )}

      {autostart && (
        <Group title={t("settings.startup")}>
          <ToggleRow
            title={autostartTitle}
            desc={autostartHint}
            checked={autostart.on}
            disabled={!autostart.enabled}
            onChange={(on) => hostAction({ cmd: "setAutostart", on })}
          />
        </Group>
      )}

      {host.disks && <DiskSharing disks={host.disks} />}
      {host.disks && <DiskReverse disks={host.disks} />}

      {(host.lockOnEnd !== null ||
        host.alwaysVirtual !== null ||
        host.virtualSound !== null ||
        host.remoteTerminal !== null ||
        host.preventSleep !== null ||
        awdl) && (
        <Group title={t("settings.remote")}>
          {host.lockOnEnd !== null && (
            <ToggleRow
              title={t("lockOnEnd.title")}
              desc={t("lockOnEnd.hint")}
              checked={host.lockOnEnd}
              onChange={(on) => hostAction({ cmd: "setLockOnEnd", on })}
            />
          )}
          {host.alwaysVirtual !== null && (
            <ToggleRow
              title={t("alwaysVirtual.title")}
              desc={t("alwaysVirtual.hint")}
              checked={host.alwaysVirtual}
              onChange={(on) => hostAction({ cmd: "setAlwaysVirtual", on })}
            />
          )}
          {host.virtualSound !== null && (
            <ToggleRow
              title={t("virtualSound.title")}
              desc={host.virtualSoundProblem ?? t("virtualSound.hint")}
              checked={host.virtualSound}
              onChange={(on) => hostAction({ cmd: "setVirtualSound", on })}
            />
          )}
          {host.remoteTerminal !== null && (
            <ToggleRow
              title={t("remoteTerminal.title")}
              desc={t("remoteTerminal.hint")}
              checked={host.remoteTerminal}
              onChange={(on) => hostAction({ cmd: "setRemoteTerminal", on })}
            />
          )}
          {host.preventSleep !== null && (
            <ToggleRow
              title={t("preventSleep.title")}
              desc={t("preventSleep.hint")}
              checked={host.preventSleep}
              onChange={(on) => hostAction({ cmd: "setPreventSleep", on })}
            />
          )}
          {awdl && (
            <ToggleRow
              title={t("pauseAwdl.title")}
              desc={t("pauseAwdl.hint")}
              checked={awdl.on}
              disabled={awdl.busy}
              onChange={(on) => hostAction({ cmd: "setPauseAwdl", on })}
            >
              {awdl.busy ? (
                <div className="row-status">
                  <span className="spinner tiny" />
                  {t("pauseAwdl.busy")}
                </div>
              ) : awdl.problem ? (
                <div className="row-status warn">
                  <IconWarn size={14} />
                  {t(`pauseAwdl.${awdl.problem}`)}
                  <button className="text-btn" onClick={() => hostAction({ cmd: "repairAwdl" })}>
                    {t("pauseAwdl.repair")}
                  </button>
                </div>
              ) : (
                awdl.paused && <div className="row-status good">{t("pauseAwdl.paused")}</div>
              )}
            </ToggleRow>
          )}
        </Group>
      )}

      {running && (
        <Group title={t("settings.security")}>
          <Row title={t("host.code")} desc={t("security.codeHint")}>
            {host.code && <span className="row-value mono">{`${host.code.slice(0, 3)} ${host.code.slice(3)}`}</span>}
            <button className="ghost-btn small" disabled={!host.code} onClick={() => store.setConfirm({ kind: "newCode" })}>
              <IconRefresh size={14} />
              {t("common.change")}
            </button>
          </Row>
          <CustomCodeRow
            title={t("security.customCode")}
            desc={t("security.customCodeHint")}
            value={host.code ?? ""}
            onSave={(code) => hostAction({ cmd: "setCustomCode", code: codeToNumber(code) })}
          />
          <Row title={t("host.pairing")} desc={t("security.pairingHint")}>
            {host.pairing && !host.pairingLocked && (
              <span className="row-value mono">{`${host.pairing.slice(0, 3)} ${host.pairing.slice(3)}`}</span>
            )}
            <button className="ghost-btn small" onClick={() => hostAction({ cmd: "newPairing" })}>
              <IconRefresh size={14} />
              {t("common.change")}
            </button>
          </Row>
          <CustomCodeRow
            title={t("security.customPairing")}
            desc={t("security.customPairingHint")}
            value={host.pairing ?? ""}
            onSave={(code) => hostAction({ cmd: "setPairingCode", code })}
          />
          <Row
            title={t("security.paired")}
            desc={host.paired > 0 ? t("security.pairedCount", { n: host.paired }) : t("security.pairedNone")}
          >
            <button
              className="danger-ghost small"
              disabled={host.paired === 0}
              onClick={() => store.setConfirm({ kind: "forgetPaired", n: host.paired })}
            >
              {t("security.forget")}
            </button>
          </Row>
        </Group>
      )}

      {/* 客户端锁定（仿 UU 的界面锁）：只有桌面版有 */}
      <LockSettings />
      {/* 账号（同账号的设备互相看得见）：只有桌面版有 */}
      <AccountSettings />
    </>
  );
}

// ───────────────────────── 服务器 ─────────────────────────

/** 网页控制台的"管理"（只有网页版有这个部分） */
function AdminPage() {
  return <AdminPanel />;
}

function ServerPage() {
  const t = useT();
  const status = useStore(serverStatus);
  const server = useStore((s) => s.server);
  const problem = useStore((s) => s.serverProblem);
  const switching = useStore((s) => s.switchingServer);
  const app = useStore((s) => s.app);
  const [editing, setEditing] = useState(false);
  // 刚换了服务器设置、和控制端服务断开的那一下也写"正在连接"
  const state = switching && server.state === "disconnected" ? "connecting" : server.state;
  const tone = status === "connected" ? "good" : status === "connecting" ? "warn" : "bad";
  return (
    <>
      <h1 className="page-title">{t("settings.server")}</h1>
      <Group
        title={t("server.title")}
        foot={
          <>
            {t("server.hint")}
            {api.kind === "web" && <span className="block">{t("server.webHint")}</span>}
          </>
        }
      >
        <Row
          title={t(`server.${state}`)}
          desc={
            problem && status !== "connected" ? (
              <>
                {problemText(problem)}
                <span className="block">{t(server.state === "connecting" ? "server.retrying" : "server.retryLater")}</span>
              </>
            ) : undefined
          }
        >
          <span className={`status-pill ${tone} ${server.state === "connecting" ? "trying" : ""}`}>
            <span className="dot" />
            {t(`server.short.${status}`)}
          </span>
        </Row>
        {app &&
          (editing && api.serverSettings ? (
            <div className="row stack">
              <ServerForm
                onCancel={() => setEditing(false)}
                onSaved={(cfg, changed) => {
                  setEditing(false);
                  if (changed) store.serverSwitched();
                  store.setApp({ ...app, server: cfg.server, pinned: cfg.fingerprint !== "" });
                }}
              />
            </div>
          ) : (
            <Row
              title={t("server.address")}
              desc={
                <>
                  <span className="mono">{app.server}</span>
                  {!app.pinned && (
                    <span className="badge warn" title={t("server.unpinnedHint")}>
                      {t("server.unpinned")}
                    </span>
                  )}
                </>
              }
            >
              {api.serverSettings && (
                <button className="ghost-btn small" onClick={() => setEditing(true)}>
                  {t("server.edit")}
                </button>
              )}
            </Row>
          ))}
      </Group>
    </>
  );
}

/**
 * 改服务器地址和证书指纹（桌面版）。规则和 Rust 的一样（见 server-config.ts），填得不对时就在输入框下面说明、不让保存。
 * 保存后 Rust 写进 config.toml，本机的被控端和主窗口马上换过去；`changed`：设置变了（和控制端服务的连接会断开一下）
 */
function ServerForm({ onCancel, onSaved }: { onCancel: () => void; onSaved: (cfg: ServerConfig, changed: boolean) => void }) {
  const t = useT();
  const settings = api.serverSettings!;
  const [cfg, setCfg] = useState<ServerConfig | null>(null);
  const [address, setAddress] = useState("");
  const [fingerprint, setFingerprint] = useState("");
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<Problem | null>(null);
  const addressId = useId();
  const fpId = useId();

  useEffect(() => {
    let live = true;
    settings.get().then(
      (c) => {
        if (!live) return;
        setCfg(c);
        setAddress(c.server);
        setFingerprint(c.fingerprint);
      },
      (e) => live && setError(toProblem(e)),
    );
    return () => {
      live = false;
    };
  }, [settings]);

  if (!cfg) {
    return error ? (
      <div className="alert bad" role="alert">
        <IconWarn size={16} />
        <span className="alert-text">{problemText(error)}</span>
      </div>
    ) : (
      <div className="loading">
        <span className="spinner tiny" />
      </div>
    );
  }

  const addressOk = validServer(address);
  const fp = normalizeFingerprint(fingerprint);
  const changed = address.trim() !== cfg.server || fp !== cfg.fingerprint;
  const isDefault = address.trim() === cfg.defaultServer && fp === cfg.defaultFingerprint;
  // 没有固定指纹、还是这个服务器时，给看第一次连接时记住的证书（可以和服务器日志对一下，一键固定）
  const remembered = !fp && address.trim() === cfg.server ? cfg.remembered : null;
  const canSave = addressOk && fp !== null && changed && !busy;

  const save = async () => {
    if (!canSave || fp === null) return;
    setBusy(true);
    setError(null);
    try {
      const next = await settings.set(address.trim(), fp);
      onSaved(next, next.server !== cfg.server || next.fingerprint !== cfg.fingerprint);
    } catch (e) {
      setError(toProblem(e));
      setBusy(false);
    }
  };

  return (
    <form
      className="form"
      onSubmit={(e) => {
        e.preventDefault();
        void save();
      }}
    >
      <div className="field">
        <label className="field-label" htmlFor={addressId}>
          {t("server.address")}
        </label>
        <input
          id={addressId}
          className={`text-input mono ${address.trim() && !addressOk ? "invalid" : ""}`}
          value={address}
          placeholder={cfg.defaultServer}
          spellCheck={false}
          autoComplete="off"
          autoCapitalize="off"
          autoFocus
          disabled={busy}
          onChange={(e) => setAddress(e.target.value)}
        />
        {address.trim() && !addressOk && <div className="field-error">{t("server.invalidAddress")}</div>}
      </div>

      <div className="field">
        <label className="field-label" htmlFor={fpId}>
          <span>
            {t("server.fingerprint")} <span className="field-optional">{t("server.optional")}</span>
          </span>
        </label>
        <textarea
          id={fpId}
          className={`text-input mono ${fp === null ? "invalid" : ""}`}
          rows={2}
          value={fingerprint}
          placeholder={t("server.fingerprintPlaceholder")}
          spellCheck={false}
          autoComplete="off"
          autoCapitalize="off"
          disabled={busy}
          onChange={(e) => setFingerprint(e.target.value)}
          // 指纹里没有换行：回车和地址栏一样是保存
          onKeyDown={(e) => {
            if (e.key === "Enter" && !e.shiftKey && !e.nativeEvent.isComposing) {
              e.preventDefault();
              void save();
            }
          }}
        />
        {fp === null ? (
          <div className="field-error">{t("server.invalidFingerprint")}</div>
        ) : (
          <div className="field-hint">{t(fp ? "server.pinnedHint" : "server.unpinnedEditHint")}</div>
        )}
        {remembered && (
          <div className="remembered">
            <div className="remembered-head">
              <span>{t("server.remembered")}</span>
              <button type="button" className="text-btn" disabled={busy} onClick={() => setFingerprint(remembered)}>
                {t("server.pinRemembered")}
              </button>
            </div>
            <div className="mono">{remembered}</div>
          </div>
        )}
      </div>

      <div className="field-hint">{t("server.applyHint")}</div>

      {error && (
        <div className="alert bad" role="alert">
          <IconWarn size={16} />
          <span className="alert-text">{problemText(error)}</span>
        </div>
      )}

      <div className="form-actions">
        {!isDefault && (
          <button
            type="button"
            className="text-btn"
            title={t("server.useDefaultHint")}
            disabled={busy}
            onClick={() => {
              setAddress(cfg.defaultServer);
              setFingerprint(cfg.defaultFingerprint);
            }}
          >
            {t("server.useDefault")}
          </button>
        )}
        <span className="spacer" />
        <button type="button" className="ghost-btn" disabled={busy} onClick={onCancel}>
          {t("confirm.cancel")}
        </button>
        <button type="submit" className="primary-btn" disabled={!canSave}>
          {busy && <span className="spinner tiny" />}
          {t("server.save")}
        </button>
      </div>
    </form>
  );
}

// ───────────────────────── 更新 ─────────────────────────

const CHANNELS: UpdateChannel[] = ["stable", "prerelease"];

/**
 * 自动更新（桌面版，有更新源的构建才有）：现在怎么样、一个按钮（检查 / 更新 / 重试）、更新通道、自动检查。
 * 检查、下载、安装都在 Rust 里，这里只显示和转达
 */
function UpdatesPage({ u }: { u: UpdateStatus }) {
  const t = useT();
  const updates = api.updates!;
  const release = "release" in u ? u.release : null;
  const pct = u.state === "downloading" && u.total > 0 ? Math.min(100, Math.floor((u.received * 100) / u.total)) : 0;
  const showRestartHint = u.canInstall && (u.state === "available" || (u.state === "failed" && release));
  return (
    <>
      <h1 className="page-title">{t("settings.updates")}</h1>
      <Group>
        <div className="row stack">
          <div className="update-head">
            <div className="row-text">
              <div className={`update-state ${u.state}`} role={u.state === "failed" ? "alert" : undefined}>
                {updateStateText(u)}
                {release?.prerelease && <span className="badge warn">{t("update.prereleaseBadge")}</span>}
              </div>
              <div className="row-desc">{t("about.desktop", { version: u.current })}</div>
            </div>
            <UpdateButton u={u} />
          </div>
          {u.state === "downloading" && (
            <div className="progress" role="progressbar" aria-valuenow={pct} aria-valuemin={0} aria-valuemax={100}>
              <div style={{ width: `${pct}%` }} />
            </div>
          )}
          {release && (
            <button className="text-btn left" onClick={() => void updates.openPage()}>
              {t("update.notes")}
            </button>
          )}
          {showRestartHint && <div className="row-desc">{t("update.restartHint")}</div>}
          {!u.canInstall && release && <div className="row-desc">{t("update.manualHint")}</div>}
        </div>
      </Group>
      <Group title={t("update.channel")} foot={t(`update.channelHint.${u.channel}` as const)}>
        <Row title={t("update.channel")}>
          <div className="segmented" role="group" aria-label={t("update.channel")}>
            {CHANNELS.map((c) => (
              <button
                key={c}
                className={u.channel === c ? "active" : ""}
                aria-pressed={u.channel === c}
                onClick={() => void updates.setChannel(c)}
              >
                {t(`update.channel.${c}` as const)}
              </button>
            ))}
          </div>
        </Row>
        <ToggleRow
          title={t("update.auto")}
          desc={t("update.autoHint")}
          checked={u.autoCheck}
          onChange={(on) => void updates.setAutoCheck(on)}
        />
      </Group>
    </>
  );
}

/** 更新现在怎么样了 */
function updateStateText(u: UpdateStatus): string {
  switch (u.state) {
    case "idle":
      return t("update.idle");
    case "checking":
      return t("update.checking");
    case "upToDate":
      return t("update.upToDate");
    case "available":
      return t("update.available", { version: u.release.version });
    case "downloading": {
      const pct = u.total > 0 ? Math.min(100, Math.floor((u.received * 100) / u.total)) : 0;
      return t("update.downloading", { version: u.release.version, pct });
    }
    case "installing":
      return t("update.installing", { version: u.release.version });
    case "failed": {
      const reason = updateProblemText(u.problem);
      return u.release
        ? t("update.failedInstall", { version: u.release.version, reason })
        : t("update.failedCheck", { reason });
    }
  }
}

/** 找到了新版本是"更新"（不能自己装时是"去下载"），没能更新是"重试"，其它时候是"检查更新" */
function UpdateButton({ u }: { u: UpdateStatus }) {
  const t = useT();
  const updates = api.updates;
  if (!updates || u.state === "downloading" || u.state === "installing") return null;
  const release = "release" in u ? u.release : null;
  const manual = !u.canInstall || (u.state === "failed" && u.problem.kind === "noPermission");
  if (release) {
    const label = manual ? t("update.download") : t(u.state === "failed" ? "update.retry" : "update.install");
    return (
      <button className="primary-btn" onClick={() => void updates.install()}>
        <IconDownload size={15} />
        {label}
      </button>
    );
  }
  return (
    <button className="ghost-btn" disabled={u.state === "checking"} onClick={() => void updates.check()}>
      <IconRefresh size={14} className={u.state === "checking" ? "spin" : undefined} />
      <span>{t("update.check")}</span>
    </button>
  );
}

// ───────────────────────── 关于 ─────────────────────────

function AboutPage() {
  const t = useT();
  const app = useStore((s) => s.app);
  const host = useStore((s) => s.host);
  const web = api.kind === "web";
  return (
    <>
      <h1 className="page-title">{t("settings.about")}</h1>
      <div className="about-head">
        <Logo size={52} />
        <div>
          <div className="about-name">Airhand</div>
          <div className="row-desc">{t("about.tagline")}</div>
          <div className="row-desc">{t(web ? "about.web" : "about.desktop", { version: app?.version ?? "—" })}</div>
        </div>
      </div>

      {/* 设置、本机的控制码、我的设备都在这个文件里 */}
      {app?.configPath && (
        <Group title={t("menu.config")} foot={t("menu.configHint")}>
          <div className="row">
            <div className="row-text">
              <div className="path">{breakablePath(app.configPath)}</div>
            </div>
            <div className="row-control">
              <CopyButton text={app.configPath} />
            </div>
          </div>
        </Group>
      )}

      {/* 网页版：浏览器会拦下这些快捷键 */}
      {!web && (
        <Group title={t("menu.shortcuts")} foot={t("menu.shortcutsHint")}>
          <div className="row">
            <div className="keys-grid">
              <Keys keys={["Ctrl", "T"]}>{t("shortcut.newTab")}</Keys>
              <Keys keys={["Ctrl", "W"]}>{t("shortcut.closeTab")}</Keys>
              <Keys keys={["Ctrl", "Tab"]}>{t("shortcut.nextTab")}</Keys>
              <Keys keys={["Ctrl", "1~9"]}>{t("shortcut.nthTab")}</Keys>
              <Keys keys={["Ctrl", "Shift", "T"]}>{t("shortcut.reopen")}</Keys>
              <Keys keys={["Ctrl", ","]}>{t("shortcut.settings")}</Keys>
            </div>
          </div>
        </Group>
      )}

      {!web && api.host && (
        <Group>
          {host?.canUninstall && (
            <Row
              title={
                <span className="row-title-icon">
                  <IconTrash size={15} />
                  {t("about.uninstall")}
                </span>
              }
              desc={t("about.uninstallHint")}
            >
              <button className="ghost-btn small" onClick={() => hostAction({ cmd: "uninstall" })}>
                {t("about.uninstall")}
              </button>
            </Row>
          )}
          <Row
            title={
              <span className="row-title-icon">
                <IconLogOut size={15} />
                {t("about.quit")}
              </span>
            }
            desc={t("about.quitHint")}
          >
            <button className="danger-ghost small" onClick={() => store.setConfirm({ kind: "quit" })}>
              {t("about.quit")}
            </button>
          </Row>
        </Group>
      )}
    </>
  );
}

/** 长路径只在分隔符后面换行，不把文件名从中间断开 */
function breakablePath(path: string): ReactNode[] {
  return path.split(/(?<=[\\/])/).map((part, i) => (
    <span key={i}>
      {part}
      <wbr />
    </span>
  ));
}

function Keys({ keys, children }: { keys: string[]; children: ReactNode }) {
  return (
    <>
      <span className="keys">
        {keys.map((k) => (
          <kbd key={k}>{k}</kbd>
        ))}
      </span>
      <span>{children}</span>
    </>
  );
}

/** 自定义控制码 / 配对码：点"自定义"展开输入框，填 6 位数字保存（旧的立即失效 / 配对恢复） */
function CustomCodeRow({
  title,
  desc,
  value,
  onSave,
}: {
  title: string;
  desc: string;
  value: string;
  onSave: (code: string) => void;
}) {
  const t = useT();
  const [open, setOpen] = useState(false);
  const [input, setInput] = useState("");
  const ok = /^[0-9A-Z]{6}$/.test(input);
  return (
    <>
      <Row title={title} desc={desc}>
        <button
          className="ghost-btn small"
          onClick={() => {
            setInput(value);
            setOpen(true);
          }}
        >
          {t("common.custom")}
        </button>
      </Row>
      {open && (
        <Row title={t("security.customHint")} stack>
          <div className="field">
            <input
              className={`text-input mono ${input && !ok ? "invalid" : ""}`}
              value={input}
              placeholder={t("security.customPlaceholder")}
              spellCheck={false}
              autoComplete="off"
              autoFocus
              inputMode="text"
              onChange={(e) => setInput(codeChars(e.target.value))}
            />
          </div>
          <button
            className="ghost-btn small"
            disabled={!ok}
            onClick={() => {
              onSave(input);
              setOpen(false);
            }}
          >
            {t("common.save")}
          </button>
          <button className="ghost-btn small" onClick={() => setOpen(false)}>
            {t("common.cancel")}
          </button>
        </Row>
      )}
    </>
  );
}
