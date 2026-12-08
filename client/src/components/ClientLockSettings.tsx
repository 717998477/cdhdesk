// 设置里的"客户端锁定"（仿 UU 远程）：总开关、安全密码、三种自动锁的时机。
// 锁定时的遮罩在 ClientLock.tsx；数据在 src-tauri/src/clientlock.rs（当前用户的应用数据目录）。
import { useEffect, useId, useState } from "react";
import type { ClientLockView } from "../lib/api";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { store, useStore } from "../lib/store";
import { IconLock } from "./Icons";

export function LockSettings() {
  const t = useT();
  const lock = useStore((s) => s.lock);
  const [editing, setEditing] = useState(false);
  const [old, setOld] = useState("");
  const [fresh, setFresh] = useState("");
  const [again, setAgain] = useState("");
  const [problem, setProblem] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);

  // 打开这一页时读一次（自动锁那边改过的也能跟上）
  useEffect(() => {
    void api.lock?.state().then((v) => store.setLock(v));
  }, []);

  const link = api.lock;
  if (!link || !lock) return null;

  const patch = async (changes: Partial<Omit<ClientLockView, "hasPassword">>) => {
    try {
      store.setLock(await link.set(changes));
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    }
  };

  /** 打开总开关之前先要有密码：没有密码就弹设置密码的框 */
  const toggle = (on: boolean) => {
    if (on && !lock.hasPassword) {
      setEditing(true);
      return;
    }
    void patch({ enabled: on });
  };

  const close = () => {
    setEditing(false);
    setProblem(null);
    setOld("");
    setFresh("");
    setAgain("");
  };

  const savePassword = async () => {
    if (fresh.length < 4) {
      setProblem(t("clientLock.tooShort"));
      return;
    }
    if (fresh !== again) {
      setProblem(t("clientLock.mismatch"));
      return;
    }
    setBusy(true);
    setProblem(null);
    try {
      store.setLock(await link.password(lock.hasPassword ? old : null, fresh));
      // 设好密码顺手把锁定打开（用户点的就是要打开）
      store.setLock(await link.set({ enabled: true }));
      close();
    } catch (e) {
      setProblem(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="group">
      <h2 className="group-title">{t("clientLock.title")}</h2>
      <div className="rows">
        <div className="row">
          <div className="row-text">
            <div className="row-title">
              <span className="row-title-icon">
                <IconLock size={15} />
              </span>
              {t("clientLock.title")}
            </div>
            <div className="row-desc">{t("clientLock.desc")}</div>
          </div>
          <div className="row-control">
            <Switch label={t("clientLock.title")} on={lock.enabled} onChange={toggle} />
          </div>
        </div>

        <div className="row">
          <div className="row-text">
            <div className="row-title">{t("clientLock.password")}</div>
            <div className="row-desc">
              {lock.hasPassword ? t("clientLock.hasPassword") : t("clientLock.noPassword")}
            </div>
          </div>
          <div className="row-control">
            {lock.hasPassword && <span className="tag good">{t("clientLock.set")}</span>}
            <button className="ghost-btn small" onClick={() => setEditing(true)}>
              {lock.hasPassword ? t("common.change") : t("clientLock.setPassword")}
            </button>
          </div>
        </div>

        <LockToggle
          title={t("clientLock.duringRemote")}
          desc={t("clientLock.duringRemoteHint")}
          on={lock.duringRemote}
          disabled={!lock.enabled}
          onChange={(on) => void patch({ duringRemote: on })}
        />
        <LockToggle
          title={t("clientLock.atStartup")}
          desc={t("clientLock.atStartupHint")}
          on={lock.atStartup}
          disabled={!lock.enabled}
          onChange={(on) => void patch({ atStartup: on })}
        />
        <LockToggle
          title={t("clientLock.onMinimize")}
          desc={t("clientLock.onMinimizeHint")}
          on={lock.onMinimize}
          disabled={!lock.enabled}
          onChange={(on) => void patch({ onMinimize: on })}
        />
      </div>
      <div className="group-foot">{t("clientLock.foot")}</div>
      {problem && !editing && <div className="group-foot bad">{problem}</div>}

      {editing && (
        <div className="lock-backdrop">
          <div className="lock-dialog">
            <h3>{lock.hasPassword ? t("clientLock.changePassword") : t("clientLock.setPassword")}</h3>
            {lock.hasPassword && (
              <label>
                <span>{t("clientLock.oldPassword")}</span>
                <input type="password" autoComplete="off" value={old} onChange={(e) => setOld(e.target.value)} />
              </label>
            )}
            <label>
              <span>{t("clientLock.newPassword")}</span>
              <input type="password" autoComplete="off" value={fresh} onChange={(e) => setFresh(e.target.value)} />
            </label>
            <label>
              <span>{t("clientLock.again")}</span>
              <input type="password" autoComplete="off" value={again} onChange={(e) => setAgain(e.target.value)} />
            </label>
            {problem && <div className="lock-dialog-error">{problem}</div>}
            <div className="lock-dialog-actions">
              <button className="ghost-btn" onClick={close}>
                {t("common.cancel")}
              </button>
              <button className="primary" disabled={busy} onClick={() => void savePassword()}>
                {t("common.save")}
              </button>
            </div>
          </div>
        </div>
      )}
    </section>
  );
}

function Switch({ label, on, onChange }: { label: string; on: boolean; onChange: (on: boolean) => void }) {
  return (
    <input
      type="checkbox"
      role="switch"
      className="switch"
      checked={on}
      aria-label={label}
      onChange={(e) => onChange(e.target.checked)}
    />
  );
}

function LockToggle({
  title,
  desc,
  on,
  disabled,
  onChange,
}: {
  title: string;
  desc: string;
  on: boolean;
  disabled: boolean;
  onChange: (on: boolean) => void;
}) {
  const id = useId();
  return (
    <div className={`row ${disabled ? "disabled" : ""}`}>
      <div className="row-text">
        <label className="row-title" htmlFor={id}>
          {title}
        </label>
        <div className="row-desc">{desc}</div>
      </div>
      <div className="row-control">
        <input
          id={id}
          type="checkbox"
          role="switch"
          className="switch"
          checked={on}
          disabled={disabled}
          onChange={(e) => onChange(e.target.checked)}
        />
      </div>
    </div>
  );
}
