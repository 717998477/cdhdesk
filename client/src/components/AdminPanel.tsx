// 网页控制台的"管理"：已注册的账号、它们的设备（控制码）、删掉占着控制码的旧记录、改访问密码。
//
// 只在网页版（api.kind === "web"）出现：这些接口在 /admin/api 下，靠控制台的访问密码（Cookie / Basic）鉴权。
import { useState } from "react";
import { useT } from "../lib/i18n";
import { IconRefresh, IconTrash, IconWarn } from "./Icons";

interface AdminDevice {
  id: string;
  name: string;
  label: string;
  kind: string;
  code: string;
  seen: number;
  online: boolean;
}

interface AdminUser {
  id: string;
  name: string;
  created: number;
  devices: AdminDevice[];
}

interface AdminView {
  users: AdminUser[];
  password_set: boolean;
}

function when(seconds: number): string {
  if (!seconds) return "—";
  const at = new Date(seconds * 1000);
  const pad = (n: number) => String(n).padStart(2, "0");
  return `${at.getFullYear()}-${pad(at.getMonth() + 1)}-${pad(at.getDate())} ${pad(at.getHours())}:${pad(at.getMinutes())}`;
}

async function post<T>(path: string, body: unknown): Promise<T> {
  const res = await fetch(path, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify(body),
  });
  const data = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error((data as { error?: string }).error ?? `HTTP ${res.status}`);
  return data as T;
}

async function load(): Promise<AdminView> {
  const res = await fetch("/admin/api/accounts");
  if (!res.ok) throw new Error(res.status === 401 ? "需要先登录控制台" : `HTTP ${res.status}`);
  return (await res.json()) as AdminView;
}

export function AdminPanel() {
  const t = useT();
  const [view, setView] = useState<AdminView | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  // 正在等第二次确认的删除（`device:<id>` / `user:<id>`）
  const [confirm, setConfirm] = useState<string | null>(null);
  // 改密码
  const [oldPw, setOldPw] = useState("");
  const [newPw, setNewPw] = useState("");
  const [pwHint, setPwHint] = useState<string | null>(null);

  const refresh = async () => {
    setBusy(true);
    setError(null);
    try {
      setView(await load());
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  if (!view) {
    return (
      <section className="group">
        <div className="group-head">
          <h2>{t("admin.title")}</h2>
          {error && <span className="badge warn">{error}</span>}
        </div>
        <p className="note">{t("admin.intro")}</p>
        <div className="row">
          <button className="btn" onClick={() => void refresh()} disabled={busy}>
            <IconRefresh /> {busy ? t("admin.loading") : t("admin.load")}
          </button>
        </div>
      </section>
    );
  }

  const removeDevice = async (d: AdminDevice) => {
    if (confirm !== `device:${d.id}`) {
      setConfirm(`device:${d.id}`);
      setHint(t("admin.confirmDelete"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      setView(await post<AdminView>("/admin/api/device/delete", { id: d.id }));
      setHint(t("admin.deleted"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConfirm(null);
      setBusy(false);
    }
  };

  const removeUser = async (u: AdminUser) => {
    if (confirm !== `user:${u.id}`) {
      setConfirm(`user:${u.id}`);
      setHint(t("admin.confirmDeleteUser"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      setView(await post<AdminView>("/admin/api/user/delete", { id: u.id }));
      setHint(t("admin.deleted"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConfirm(null);
      setBusy(false);
    }
  };

  const savePassword = async () => {
    setPwHint(null);
    if (newPw.length < 6) {
      setPwHint(t("admin.passwordShort"));
      return;
    }
    setBusy(true);
    try {
      await post("/admin/api/password", { current: oldPw, next: newPw });
      setNewPw("");
      setOldPw("");
      setPwHint(t("admin.passwordSaved"));
    } catch (e) {
      setPwHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  return (
    <section className="group">
      <div className="group-head">
        <h2>{t("admin.title")}</h2>
        <div className="row">
          {(busy || error || hint) && (
            <span className={`badge ${error ? "warn" : "ok"}`}>{error ?? hint ?? ""}</span>
          )}
          <button className="btn" onClick={() => void refresh()} disabled={busy}>
            <IconRefresh /> {t("admin.refresh")}
          </button>
        </div>
      </div>
      <p className="note">{t("admin.intro")}</p>

      {view.users.length === 0 && <p className="note">{t("admin.empty")}</p>}

      {view.users.map((u) => (
        <div className="admin-user" key={u.id}>
          <div className="row admin-user-head">
            <strong>{u.name}</strong>
            <span className="note">
              {t("admin.registered")} {when(u.created)} · {u.devices.length} {t("admin.devices")}
            </span>
            <button
              className={`btn ghost ${confirm === `user:${u.id}` ? "danger" : ""}`}
              onClick={() => void removeUser(u)}
              disabled={busy}
            >
              <IconTrash /> {confirm === `user:${u.id}` ? t("admin.confirm") : t("admin.deleteAccount")}
            </button>
          </div>
          {u.devices.length > 0 && (
            <table className="admin-table">
              <thead>
                <tr>
                  <th>{t("admin.device")}</th>
                  <th>{t("admin.code")}</th>
                  <th>{t("admin.state")}</th>
                  <th>{t("admin.lastSeen")}</th>
                  <th />
                </tr>
              </thead>
              <tbody>
                {u.devices.map((d) => (
                  <tr key={d.id}>
                    <td>
                      {d.label || d.name}
                      <span className="note"> {d.kind}</span>
                    </td>
                    <td className="mono">{d.code || "—"}</td>
                    <td>{d.online ? <span className="badge ok">{t("admin.online")}</span> : <span className="badge">{t("admin.offline")}</span>}</td>
                    <td className="note">{when(d.seen)}</td>
                    <td>
                      <button
                        className={`btn ghost ${confirm === `device:${d.id}` ? "danger" : ""}`}
                        onClick={() => void removeDevice(d)}
                        disabled={busy}
                      >
                        <IconTrash /> {confirm === `device:${d.id}` ? t("admin.confirm") : t("admin.deleteDevice")}
                      </button>
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      ))}

      <div className="group-head" style={{ marginTop: 18 }}>
        <h2>{t("admin.password")}</h2>
        {pwHint && <span className={`badge ${pwHint === t("admin.passwordSaved") ? "ok" : "warn"}`}>{pwHint}</span>}
      </div>
      <p className="note">
        {view.password_set ? t("admin.passwordHint") : `${t("admin.passwordHint")} ${t("admin.passwordNone")}`}
      </p>
      <div className="row admin-password">
        {view.password_set && (
          <label className="field">
            <span>{t("admin.currentPassword")}</span>
            <input type="password" value={oldPw} onChange={(e) => setOldPw(e.target.value)} autoComplete="current-password" />
          </label>
        )}
        <label className="field">
          <span>{t("admin.newPassword")}</span>
          <input
            type="password"
            value={newPw}
            onChange={(e) => setNewPw(e.target.value)}
            placeholder={t("admin.passwordPlaceholder")}
            autoComplete="new-password"
          />
        </label>
        <button className="btn" onClick={() => void savePassword()} disabled={busy || !newPw}>
          {t("admin.savePassword")}
        </button>
      </div>
      {!view.password_set && (
        <p className="note">
          <IconWarn /> {t("admin.warnNoPassword")}
        </p>
      )}
    </section>
  );
}
