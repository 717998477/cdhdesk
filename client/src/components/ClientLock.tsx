// 客户端锁定：远程协助期间、启动时、最小化时把整个界面盖住，要密码才能继续用。
// 设置见"设置 → 本机 → 客户端锁定"，存在当前用户的应用数据目录里（src-tauri/src/clientlock.rs）。
import { useEffect, useRef, useState } from "react";
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { store, useStore } from "../lib/store";
import { IconLock } from "./Icons";

/** 整个窗口的锁定遮罩：锁着时盖住其它一切，密码对了才收起来 */
export function ClientLockOverlay() {
  const t = useT();
  const locked = useStore((s) => s.locked);
  const [password, setPassword] = useState("");
  const [error, setError] = useState(false);
  const [busy, setBusy] = useState(false);
  const input = useRef<HTMLInputElement>(null);

  useEffect(() => {
    if (locked) {
      setPassword("");
      setError(false);
      // 稍等一下再抢焦点（遮罩刚出现时窗口可能还没有焦点）
      const timer = window.setTimeout(() => input.current?.focus(), 50);
      return () => window.clearTimeout(timer);
    }
  }, [locked]);

  if (!locked) return null;

  const unlock = async () => {
    if (!api.lock || busy) return;
    setBusy(true);
    try {
      const ok = await api.lock.verify(password);
      if (ok) {
        setPassword("");
        setError(false);
        store.setLocked(false);
      } else {
        setError(true);
        setPassword("");
        input.current?.focus();
      }
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className="client-lock" role="dialog" aria-modal="true">
      <div className="client-lock-card">
        <div className="client-lock-icon">
          <IconLock size={28} />
        </div>
        <h2>{t("clientLock.locked")}</h2>
        <p>{t("clientLock.lockedHint")}</p>
        <form
          onSubmit={(e) => {
            e.preventDefault();
            void unlock();
          }}
        >
          <input
            ref={input}
            type="password"
            value={password}
            autoComplete="off"
            placeholder={t("clientLock.passwordPlaceholder")}
            className={error ? "invalid" : undefined}
            onChange={(e) => {
              setPassword(e.target.value);
              setError(false);
            }}
          />
          {error && <div className="client-lock-error">{t("clientLock.wrongPassword")}</div>}
          <button className="primary" type="submit" disabled={busy || password.length === 0}>
            {t("clientLock.unlock")}
          </button>
        </form>
      </div>
    </div>
  );
}

/**
 * 自动锁的时机：打开时、本机开始被远程控制时（控制结束自动解开）、最小化时（见 TitleBar）。
 * 只在桌面版有这一项。
 */
export function useClientLock() {
  const host = useStore((s) => s.host);

  // 启动时：读设置，该锁就锁上
  useEffect(() => {
    const lock = api.lock;
    if (!lock) return;
    void lock.state().then((v) => {
      store.setLock(v);
      if (v.enabled && v.hasPassword && v.atStartup) store.setLocked(true);
    });
  }, []);

  // 远程协助期间自动锁：有人开始控制本机时锁上，控制结束（控制端都走了）解开
  const remote = (host?.controllers.length ?? 0) > 0;
  const byRemote = useRef(false);
  useEffect(() => {
    const lock = store.get().lock;
    if (!lock || !lock.enabled || !lock.hasPassword || !lock.duringRemote) {
      if (byRemote.current) {
        byRemote.current = false;
        store.setLocked(false);
      }
      return;
    }
    if (remote && !store.get().locked) {
      byRemote.current = true;
      store.setLocked(true);
    } else if (!remote && byRemote.current) {
      byRemote.current = false;
      store.setLocked(false);
    }
  }, [remote]);
}

/** 点了最小化之后：设置里要求"最小化时锁定"就锁上 */
export function lockOnMinimize() {
  const lock = store.get().lock;
  if (lock?.enabled && lock.hasPassword && lock.onMinimize) store.setLocked(true);
}
