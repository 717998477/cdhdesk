// 账号（桌面版）：登录同一个账号的电脑互相看得见，点一下直接连，不用抄控制码。
// 这里只有界面；接口在 src-tauri/src/account.rs，服务端在 web/src/account.rs。
import { useEffect, useState } from "react";
import type { AccountDevice } from "../lib/api";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { store, useStore } from "../lib/store";
import { fmtCode } from "../lib/devices";
import { openSession } from "../lib/actions";
import { presetSettings } from "../lib/presets";
import { bestCodec } from "../lib/codec";
import { IconMonitor } from "./Icons";

/** 一会儿刷一次列表（在线状态靠它保持准确） */
const REFRESH_MS = 60_000;
/** 心跳：自己的控制码交给服务器，别人才能在列表里看到这台 */
const HEARTBEAT_MS = 60_000;

/**
 * 账号的定时活儿：登录着就每分钟报一次本机控制码、顺手刷新列表。
 * 在 App 里调一次（见 App.tsx）。
 */
export function useAccountHeartbeat() {
  const signedIn = useStore((s) => s.account?.signedIn ?? false);
  const code = useStore((s) => s.host?.code ?? null);
  const pairing = useStore((s) => s.host?.pairing ?? null);
  // 设备名：桌面版就是计算机名（见 AppInfo.hostname）
  const name = useStore((s) => (s.app?.selfName || s.app?.hostname) ?? "");

  useEffect(() => {
    const link = api.account;
    if (!link) return;
    void link
      .state()
      .then((v) => {
        store.setAccount(v);
        if (v.signedIn) return link.devices().then((d) => store.setAccountDevices(d));
      })
      .catch(() => {});
  }, []);

  useEffect(() => {
    const link = api.account;
    if (!link || !signedIn || !code) return;
    let stop = false;
    const beat = () => {
      void link
        .heartbeat(name, "pc", code, pairing)
        .then((d) => {
          if (!stop) {
            store.setAccountDevices(d);
            store.setAccountProblem(null);
          }
        })
        .catch((e) => {
          if (!stop) store.setAccountProblem(e instanceof Error ? e.message : String(e));
        });
    };
    // 换了控制码、改了设备名之后马上报一次
    beat();
    const timer = window.setInterval(beat, HEARTBEAT_MS);
    return () => {
      stop = true;
      window.clearInterval(timer);
    };
  }, [signedIn, code, name, pairing]);

  // 没在报心跳（例如没本机控制码）也照样刷列表
  useEffect(() => {
    const link = api.account;
    if (!link || !signedIn) return;
    const timer = window.setInterval(() => {
      void link.devices().then((d) => store.setAccountDevices(d)).catch(() => {});
    }, REFRESH_MS);
    return () => window.clearInterval(timer);
  }, [signedIn]);
}

/** 主页上的"同账号的设备"：没登录时给登录表单，登录了列出设备，点一下就连 */
export function AccountDevices() {
  const t = useT();
  const account = useStore((s) => s.account);
  const devices = useStore((s) => s.accountDevices);
  const busy = useStore((s) => s.accountBusy);
  const waking = useStore((s) => s.wakingDevice);
  const problem = useStore((s) => s.accountProblem);
  const sessionBusy = useStore((s) => s.draft.busy);
  const decoders = useStore((s) => s.decoders);
  const preset = useStore((s) => s.draft.preset);
  const online = useStore((s) => s.servers[0]?.status.state === "connected");
  const [user, setUser] = useState("");
  const [password, setPassword] = useState("");
  const [mode, setMode] = useState<"in" | "up">("in");
  /** 正在改名的设备（null = 没在改） */
  const [renaming, setRenaming] = useState<AccountDevice | null>(null);
  const [draft, setDraft] = useState("");
  /** 正在确认删除的设备 id（null = 没在删） */
  const [deleting, setDeleting] = useState<string | null>(null);
  /** 账号设置（改用户名 / 改密码）展开了吗 */
  const [profile, setProfile] = useState(false);
  const [newName, setNewName] = useState("");
  const [oldPassword, setOldPassword] = useState("");
  const [newPassword, setNewPassword] = useState("");
  const [savedHint, setSavedHint] = useState(false);

  if (!api.account) return null;

  const submit = async () => {
    if (!api.account || busy) return;
    store.setAccountBusy(true);
    store.setAccountProblem(null);
    try {
      const v = await api.account.signIn(user.trim(), password, mode === "up");
      store.setAccount(v);
      setPassword("");
      store.setAccountDevices(await api.account.devices());
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    } finally {
      store.setAccountBusy(false);
    }
  };

  const open = (d: AccountDevice) => {
    // 同账号的设备带着它报上来的配对码连：对方直接放行，不再弹"输入配对码"
    const codec = bestCodec(decoders);
    if (!codec) return;
    void openSession(d.code, presetSettings(preset, codec), { pairing: d.pairing ?? undefined });
  };

  /**
   * 点一下同账号的一台：开共享的直接连；没开的多半是手机，就先请它开，
   * 然后等它变成"开着共享"再连（最多等 40 秒，对方要在手机上点一下系统确认）。
   */
  const tap = async (d: AccountDevice) => {
    if (!api.account) return;
    if (d.hosting && d.code) {
      open(d);
      return;
    }
    store.setWakingDevice(d.id);
    store.setAccountProblem(null);
    try {
      store.setAccountDevices(await api.account.wake(d.id));
      const until = Date.now() + 40_000;
      while (Date.now() < until) {
        await new Promise((r) => setTimeout(r, 2000));
        const list = await api.account.devices();
        store.setAccountDevices(list);
        const now = list.find((x) => x.id === d.id);
        if (now?.hosting && now.code) {
          store.setWakingDevice(null);
          open(now);
          return;
        }
      }
      store.setAccountProblem(t("account.noShare"));
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    } finally {
      store.setWakingDevice(null);
    }
  };

  const saveName = async () => {
    if (!api.account || !renaming) return;
    try {
      store.setAccountDevices(await api.account.rename(renaming.id, draft.trim()));
      setRenaming(null);
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    }
  };

  /** 手动刷新同账号设备列表 */
  const refresh = async () => {
    if (!api.account) return;
    store.setAccountProblem(null);
    try {
      store.setAccountDevices(await api.account.devices());
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    }
  };

  /** 从列表里删掉一台 */
  const remove = async (id: string) => {
    if (!api.account) return;
    try {
      store.setAccountDevices(await api.account.forget(id));
      setDeleting(null);
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    }
  };

  /** 保存账号资料：改用户名和/或改口令 */
  const saveProfile = async () => {
    if (!api.account || busy) return;
    const wantName = newName.trim().length > 0;
    const wantPassword = newPassword.length > 0;
    if (wantPassword && oldPassword.length === 0) {
      store.setAccountProblem(t("account.needCurrent"));
      return;
    }
    store.setAccountBusy(true);
    store.setAccountProblem(null);
    try {
      if (wantName) store.setAccount(await api.account.renameAccount(newName.trim()));
      if (wantPassword) {
        store.setAccount(await api.account.changePassword(oldPassword, newPassword));
      }
      setNewName("");
      setOldPassword("");
      setNewPassword("");
      setProfile(false);
      setSavedHint(true);
      window.setTimeout(() => setSavedHint(false), 2500);
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    } finally {
      store.setAccountBusy(false);
    }
  };

  if (!account?.signedIn) {
    return (
      <section className="devices account">
        <div className="section-head">
          <h2 className="section-title">{t("account.title")}</h2>
          <span className="section-hint">{t("account.hint")}</span>
        </div>
        <form
          className="account-form"
          onSubmit={(e) => {
            e.preventDefault();
            void submit();
          }}
        >
          <input
            value={user}
            autoComplete="username"
            placeholder={t("account.username")}
            aria-label={t("account.username")}
            onChange={(e) => setUser(e.target.value)}
          />
          <input
            type="password"
            value={password}
            autoComplete={mode === "up" ? "new-password" : "current-password"}
            placeholder={t("account.password")}
            aria-label={t("account.password")}
            onChange={(e) => setPassword(e.target.value)}
          />
          <button className="primary" type="submit" disabled={busy || !user.trim() || !password}>
            {mode === "up" ? t("account.register") : t("account.signIn")}
          </button>
          <button
            className="text-btn"
            type="button"
            onClick={() => {
              setMode(mode === "in" ? "up" : "in");
              store.setAccountProblem(null);
            }}
          >
            {mode === "in" ? t("account.toRegister") : t("account.toSignIn")}
          </button>
        </form>
        {problem && <div className="account-problem">{problem}</div>}
        <div className="account-foot">
          {t("account.noAccountHint")}
          <span className="account-server mono">{account?.url ?? ""}</span>
        </div>
      </section>
    );
  }

  return (
    <section className="devices account" aria-labelledby="account-devices-title">
      <div className="section-head">
        <h2 id="account-devices-title" className="section-title">
          {t("account.title")}
          <span className="count">{devices.length}</span>
        </h2>
        <div className="account-head-meta">
          <span className="account-head-user">
            {account.username} · {t("account.sameAccount")}
          </span>
          <div className="account-head-actions">
            <button className="text-btn" onClick={() => void refresh()}>
              {t("account.refresh")}
            </button>
            <button
              className="text-btn"
              onClick={() => {
                setProfile(!profile);
                store.setAccountProblem(null);
              }}
            >
              {t("account.settings")}
            </button>
            <button
              className="text-btn account-signout"
              onClick={() => {
                if (!api.account) return;
                store.setAccountBusy(true);
                void api.account
                  .signOut()
                  .then((v) => {
                    store.setAccount(v);
                    store.setAccountDevices([]);
                    store.setAccountProblem(null);
                  })
                  .finally(() => store.setAccountBusy(false));
              }}
            >
              {t("account.signOut")}
            </button>
          </div>
        </div>
      </div>
      {profile && (
        <div className="account-form account-profile">
          <input
            value={newName}
            placeholder={t("account.newName")}
            aria-label={t("account.newName")}
            onChange={(e) => setNewName(e.target.value)}
          />
          <input
            type="password"
            value={oldPassword}
            autoComplete="current-password"
            placeholder={t("account.currentPassword")}
            aria-label={t("account.currentPassword")}
            onChange={(e) => setOldPassword(e.target.value)}
          />
          <input
            type="password"
            value={newPassword}
            autoComplete="new-password"
            placeholder={t("account.newPassword")}
            aria-label={t("account.newPassword")}
            onChange={(e) => setNewPassword(e.target.value)}
          />
          <button
            className="primary"
            disabled={busy || (newName.trim() === "" && newPassword === "")}
            onClick={() => void saveProfile()}
          >
            {t("account.save")}
          </button>
          <button className="text-btn" onClick={() => setProfile(false)}>
            {t("account.cancel")}
          </button>
        </div>
      )}
      {savedHint && <div className="account-saved">{t("account.profileSaved")}</div>}
      {devices.length === 0 ? (
        <p className="devices-empty">{t("account.empty")}</p>
      ) : (
        <div className="device-grid">
          {devices.map((d) => {
            const can = d.online && !sessionBusy && online && waking === null;
            if (renaming?.id === d.id) {
              // 改名：就地换成输入框，不弹窗（弹窗在部分窗口里不好摆）
              return (
                <div className="device-item account-item editing" key={d.id}>
                  <span className="avatar">
                    <IconMonitor size={16} />
                  </span>
                  <span className="device-meta">
                    <input
                      className="rename-input"
                      autoFocus
                      value={draft}
                      maxLength={32}
                      placeholder={d.name || fmtCode(d.code)}
                      aria-label={t("account.renameTitle")}
                      onChange={(e) => setDraft(e.target.value)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter") void saveName();
                        if (e.key === "Escape") setRenaming(null);
                      }}
                    />
                    <span className="device-sub">
                      <span className="ellipsis">{t("account.renameHint")}</span>
                    </span>
                  </span>
                  <span className="device-actions">
                    <button className="ghost-btn small" onClick={() => void saveName()}>
                      {t("account.save")}
                    </button>
                    <button className="ghost-btn small" onClick={() => setRenaming(null)}>
                      {t("account.cancel")}
                    </button>
                  </span>
                </div>
              );
            }
            return (
              <div
                className={`device-item account-item ${can ? "" : "disabled"}`}
                key={d.id}
                role="button"
                tabIndex={can ? 0 : -1}
                onClick={() => can && void tap(d)}
                onKeyDown={(e) => {
                  if (can && (e.key === "Enter" || e.key === " ")) {
                    e.preventDefault();
                    void tap(d);
                  }
                }}
                title={d.online ? t("account.connect") : t("account.offline")}
              >
                <span className="avatar">
                  <IconMonitor size={16} />
                </span>
                <span className="device-meta">
                  <span className="device-name">{d.name || fmtCode(d.code)}</span>
                  <span className="device-sub">
                    <span className={`dot ${d.online ? "live" : "offline"}`} />
                    <span className="device-code">{fmtCode(d.code)}</span>
                    <span className="ellipsis">
                      ·{" "}
                      {!d.online
                        ? t("account.offline")
                        : waking === d.id
                          ? t("account.opening")
                          : d.hosting
                            ? t("account.connect")
                            : t("account.askShare")}
                    </span>
                  </span>
                </span>
                <span className="device-actions">
                  {deleting === d.id ? (
                    <>
                      <button
                        className="ghost-btn small"
                        title={t("account.deleteHint")}
                        onClick={(e) => {
                          e.stopPropagation();
                          void remove(d.id);
                        }}
                      >
                        {t("account.deleteConfirm")}
                      </button>
                      <button
                        className="ghost-btn small"
                        onClick={(e) => {
                          e.stopPropagation();
                          setDeleting(null);
                        }}
                      >
                        {t("account.cancel")}
                      </button>
                    </>
                  ) : (
                    <>
                      <button
                        className="ghost-btn small"
                        title={t("account.rename")}
                        onClick={(e) => {
                          e.stopPropagation();
                          setDraft(d.name);
                          setRenaming(d);
                        }}
                      >
                        {t("account.rename")}
                      </button>
                      <button
                        className="ghost-btn small"
                        title={t("account.deleteTitle")}
                        onClick={(e) => {
                          e.stopPropagation();
                          setDeleting(d.id);
                        }}
                      >
                        {t("account.delete")}
                      </button>
                    </>
                  )}
                </span>
              </div>
            );
          })}
        </div>
      )}
      {problem && <div className="account-problem">{problem}</div>}
    </section>
  );
}

/** 设置里的"账号"：服务器地址、当前账号、退出登录 */
export function AccountSettings() {
  const t = useT();
  const account = useStore((s) => s.account);
  const busy = useStore((s) => s.accountBusy);
  const [url, setUrl] = useState(account?.url ?? "");
  const [editing, setEditing] = useState(false);

  if (!api.account || !account) return null;

  const save = async () => {
    if (!api.account || busy) return;
    store.setAccountBusy(true);
    try {
      store.setAccount(await api.account.setUrl(url));
      store.setAccountDevices([]);
      setEditing(false);
    } catch (e) {
      store.setAccountProblem(e instanceof Error ? e.message : String(e));
    } finally {
      store.setAccountBusy(false);
    }
  };

  return (
    <section className="group">
      <h2 className="group-title">{t("account.title")}</h2>
      <div className="rows">
        <div className="row">
          <div className="row-text">
            <div className="row-title">{t("account.server")}</div>
            <div className="row-desc">{t("account.serverHint")}</div>
          </div>
          <div className="row-control">
            {editing ? (
              <>
                <input
                  className="row-input"
                  value={url}
                  onChange={(e) => setUrl(e.target.value)}
                  placeholder="https://cdhwan.pw:6688"
                />
                <button className="primary small" disabled={busy} onClick={() => void save()}>
                  {t("common.save")}
                </button>
              </>
            ) : (
              <>
                <span className="row-value mono">{account.url}</span>
                <button className="ghost-btn small" onClick={() => { setUrl(account.url); setEditing(true); }}>
                  {t("common.change")}
                </button>
              </>
            )}
          </div>
        </div>
        <div className="row">
          <div className="row-text">
            <div className="row-title">{t("account.current")}</div>
            <div className="row-desc">
              {account.signedIn ? account.username : t("account.notSignedIn")}
            </div>
          </div>
          <div className="row-control">
            {account.signedIn ? (
              <button
                className="ghost-btn small"
                onClick={() => {
                  void api.account?.signOut().then((v) => {
                    store.setAccount(v);
                    store.setAccountDevices([]);
                  });
                }}
              >
                {t("account.signOut")}
              </button>
            ) : (
              <span className="row-hint">{t("account.signInOnHome")}</span>
            )}
          </div>
        </div>
      </div>
      <div className="group-foot">{t("account.foot")}</div>
    </section>
  );
}
