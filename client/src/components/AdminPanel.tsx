// 网页控制台的"管理"：已注册的账号（改名 / 免原口令改口令 / 删除）、它们的设备（控制码、配对码）、
// 中继上还占着的控制码（含没登录账号的那台）、控制台的访问密码。
//
// 只在网页版（api.kind === "web"）出现：这些接口在 /admin/api 下，靠控制台的访问密码（Cookie / Basic）鉴权。
import { useState } from "react";
import { useT } from "../lib/i18n";
import { normalizeFingerprint } from "../lib/server-config";
import { IconRefresh, IconTrash } from "./Icons";

interface AdminDevice {
  id: string;
  name: string;
  label: string;
  kind: string;
  code: string;
  pairing: string;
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
  console_user: string;
}

interface RelayCode {
  code: string;
  pairing?: string | null;
  last_seen: number;
  in_accounts: boolean;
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

interface Fingerprints {
  relay: string | null;
  relay_pinned: boolean;
  console: string;
}

async function load(): Promise<{
  view: AdminView;
  codes: RelayCode[] | null;
  fingerprints: Fingerprints | null;
  token: string | null;
}> {
  const res = await fetch("/admin/api/accounts");
  if (!res.ok) throw new Error(res.status === 401 ? "需要先登录控制台" : `HTTP ${res.status}`);
  const view = (await res.json()) as AdminView;
  // 中继那边没配管理端口时这里是 503，账号列表照样能用
  const codes = await fetch("/admin/api/codes")
    .then((r) => (r.ok ? (r.json() as Promise<RelayCode[]>) : null))
    .catch(() => null);
  const fingerprints = await fetch("/admin/api/fingerprint")
    .then((r) => (r.ok ? (r.json() as Promise<Fingerprints>) : null))
    .catch(() => null);
  const token = await fetch("/admin/api/access-token")
    .then((r) => (r.ok ? (r.json() as Promise<{ token: string }>) : null))
    .then((v) => (v ? v.token : null))
    .catch(() => null);
  return { view, codes, fingerprints, token };
}

export function AdminPanel() {
  const t = useT();
  const [view, setView] = useState<AdminView | null>(null);
  const [codes, setCodes] = useState<RelayCode[] | null>(null);
  const [fingerprints, setFingerprints] = useState<Fingerprints | null>(null);
  const [token, setToken] = useState<string | null>(null);
  const [tokenEdit, setTokenEdit] = useState("");
  const [tokenHint, setTokenHint] = useState<string | null>(null);
  // 网页控制台信任的中继证书指纹（可以固定成自定义值，留空则自动记住）
  const [fpEdit, setFpEdit] = useState("");
  const [fpHint, setFpHint] = useState<string | null>(null);
  const [copied, setCopied] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [hint, setHint] = useState<string | null>(null);
  // 正在等第二次确认的删除（`device:<id>` / `user:<id>` / `code:<码>`）
  const [confirm, setConfirm] = useState<string | null>(null);
  // 正在改的账号（`id`），以及输入框里的内容
  const [editing, setEditing] = useState<string | null>(null);
  const [editName, setEditName] = useState("");
  const [editPassword, setEditPassword] = useState("");
  // 控制台的登录账号
  const [oldPw, setOldPw] = useState("");
  const [consoleUser, setConsoleUser] = useState("");
  const [newPw, setNewPw] = useState("");
  const [pwHint, setPwHint] = useState<string | null>(null);

  const refresh = async () => {
    setBusy(true);
    setError(null);
    try {
      const r = await load();
      setView(r.view);
      setCodes(r.codes);
      setFingerprints(r.fingerprints);
      setFpEdit(r.fingerprints?.relay ?? "");
      setToken(r.token);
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
      setCodes((await load()).codes);
      setHint(t("admin.deletedReleased"));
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
      setCodes((await load()).codes);
      setHint(t("admin.deletedReleased"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConfirm(null);
      setBusy(false);
    }
  };

  const releaseCode = async (code: string) => {
    if (confirm !== `code:${code}`) {
      setConfirm(`code:${code}`);
      setHint(t("admin.confirmRelease"));
      return;
    }
    setBusy(true);
    setError(null);
    try {
      await post("/admin/api/codes/release", { code });
      setCodes((await load()).codes);
      setHint(t("admin.released"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setConfirm(null);
      setBusy(false);
    }
  };

  const saveName = async (u: AdminUser) => {
    setBusy(true);
    setError(null);
    try {
      setView(await post<AdminView>("/admin/api/user/rename", { id: u.id, name: editName }));
      setEditing(null);
      setEditName("");
      setHint(t("admin.renamed"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const saveUserPassword = async (u: AdminUser) => {
    setBusy(true);
    setError(null);
    try {
      setView(await post<AdminView>("/admin/api/user/password", { id: u.id, next: editPassword }));
      setEditing(null);
      setEditPassword("");
      setHint(t("admin.userPasswordSaved"));
    } catch (e) {
      setError(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const saveConsole = async () => {
    setPwHint(null);
    if (newPw && newPw.length < 6) {
      setPwHint(t("admin.passwordShort"));
      return;
    }
    if (!consoleUser.trim() && !newPw) {
      return;
    }
    setBusy(true);
    try {
      const r = await post<{ set: boolean; user: string }>("/admin/api/console/account", {
        current: oldPw,
        user: consoleUser.trim(),
        password: newPw,
      });
      setNewPw("");
      setOldPw("");
      setConsoleUser("");
      setPwHint(t("admin.consoleSaved"));
      setView((v) => (v ? { ...v, password_set: r.set, console_user: r.user } : v));
    } catch (e) {
      setPwHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const saveToken = async () => {
    setTokenHint(null);
    setBusy(true);
    try {
      const r = await post<{ token: string }>("/admin/api/access-token", { token: tokenEdit });
      setToken(r.token);
      setTokenEdit("");
      setTokenHint(t("admin.tokenSaved"));
      // 网页控制台本身也换成了新令牌，重新加载让 WebSocket 用新令牌重连
      window.setTimeout(() => window.location.reload(), 800);
    } catch (e) {
      setTokenHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const saveFingerprint = async () => {
    setFpHint(null);
    const fp = normalizeFingerprint(fpEdit);
    if (fp === null) {
      setFpHint(t("admin.fingerprintInvalid"));
      return;
    }
    setBusy(true);
    try {
      const r = await post<Fingerprints>("/admin/api/fingerprint", { fingerprint: fp });
      setFingerprints(r);
      setFpEdit(r.relay ?? "");
      setFpHint(t("admin.fingerprintSaved"));
      // 控制台的中继连接在服务端，刷新页面后新开的 WebSocket 就会使用新指纹
      window.setTimeout(() => window.location.reload(), 800);
    } catch (e) {
      setFpHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const regenerateConsoleCertificate = async () => {
    if (!window.confirm(t("admin.consoleCertConfirm"))) return;
    setFpHint(null);
    setBusy(true);
    try {
      const r = await post<{ fingerprint: string; fingerprints: Fingerprints }>(
        "/admin/api/console-certificate/regenerate",
        {},
      );
      setFingerprints(r.fingerprints);
      setFpEdit(r.fingerprints.relay ?? "");
      setFpHint(t("admin.consoleCertRegenerated"));
      // 新证书已经对新的 TLS 握手生效；刷新后会走新证书
      window.setTimeout(() => window.location.reload(), 1200);
    } catch (e) {
      setFpHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const regenerateRelayCertificate = async () => {
    if (!window.confirm(t("admin.relayCertConfirm"))) return;
    setFpHint(null);
    setBusy(true);
    try {
      const r = await post<{ fingerprint: string; fingerprints: Fingerprints }>(
        "/admin/api/relay-certificate/regenerate",
        {},
      );
      setFingerprints(r.fingerprints);
      setFpEdit(r.fingerprints.relay ?? r.fingerprint);
      setFpHint(t("admin.relayCertRegenerated"));
    } catch (e) {
      setFpHint(e instanceof Error ? e.message : String(e));
    } finally {
      setBusy(false);
    }
  };

  const copy = async (value: string) => {
    try {
      await navigator.clipboard.writeText(value);
    } catch {
      // 浏览器不给剪贴板权限（http 下的局域网地址）：退回自己选一段
      const box = document.createElement("textarea");
      box.value = value;
      document.body.appendChild(box);
      box.select();
      document.execCommand("copy");
      box.remove();
    }
    setCopied(value);
    setTimeout(() => setCopied(null), 2000);
  };

  // 中继上占着、但账号列表里没有的（没登录账号的设备，或者删账号后没清掉的残留）
  const loose = codes?.filter((c) => !c.in_accounts) ?? [];

  return (
    <>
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
              <button className="btn ghost" onClick={() => setEditing(editing === u.id ? null : u.id)} disabled={busy}>
                {t("admin.editAccount")}
              </button>
              <button
                className={`btn ghost ${confirm === `user:${u.id}` ? "danger" : ""}`}
                onClick={() => void removeUser(u)}
                disabled={busy}
              >
                <IconTrash /> {confirm === `user:${u.id}` ? t("admin.confirm") : t("admin.deleteAccount")}
              </button>
            </div>

            {editing === u.id && (
              <div className="row admin-password">
                <label className="field">
                  <span>{t("admin.newName")}</span>
                  <input value={editName} placeholder={u.name} onChange={(e) => setEditName(e.target.value)} />
                </label>
                <button className="btn" disabled={busy || !editName.trim()} onClick={() => void saveName(u)}>
                  {t("admin.saveName")}
                </button>
                <label className="field">
                  <span>{t("admin.newPassword")}</span>
                  <input
                    type="password"
                    value={editPassword}
                    onChange={(e) => setEditPassword(e.target.value)}
                    placeholder={t("admin.passwordPlaceholder")}
                    autoComplete="new-password"
                  />
                </label>
                <button className="btn" disabled={busy || !editPassword} onClick={() => void saveUserPassword(u)}>
                  {t("admin.resetPassword")}
                </button>
              </div>
            )}

            {u.devices.length > 0 && (
              <table className="admin-table">
                <thead>
                  <tr>
                    <th>{t("admin.device")}</th>
                    <th>{t("admin.code")}</th>
                    <th>{t("admin.pairing")}</th>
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
                      <td className="mono">{d.pairing || "—"}</td>
                      <td>
                        {d.online ? (
                          <span className="badge ok">{t("admin.online")}</span>
                        ) : (
                          <span className="badge">{t("admin.offline")}</span>
                        )}
                      </td>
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
      </section>

      <section className="group">
        <div className="group-head">
          <h2>{t("admin.relayTitle")}</h2>
        </div>
        <p className="note">{t("admin.relayHint")}</p>
        <p className="note">{t("admin.relayPairingHint")}</p>
        {codes === null && <p className="note">{t("admin.relayOffline")}</p>}
        {codes !== null && loose.length === 0 && <p className="note">{t("admin.relayEmpty")}</p>}
        {loose.length > 0 && (
          <table className="admin-table">
            <thead>
              <tr>
                <th>{t("admin.code")}</th>
                <th>{t("admin.pairing")}</th>
                <th>{t("admin.lastSeen")}</th>
                <th />
              </tr>
            </thead>
            <tbody>
              {loose.map((c) => (
                <tr key={c.code}>
                  <td className="mono">{c.code}</td>
                  <td className={c.pairing ? "mono" : "note"}>
                    {c.pairing || <span title={t("admin.pairingNotUploadedHint")}>{t("admin.pairingNotUploaded")}</span>}
                  </td>
                  <td className="note">{when(c.last_seen)}</td>
                  <td>
                    <button
                      className={`btn ghost ${confirm === `code:${c.code}` ? "danger" : ""}`}
                      onClick={() => void releaseCode(c.code)}
                      disabled={busy}
                    >
                      <IconTrash /> {confirm === `code:${c.code}` ? t("admin.confirm") : t("admin.release")}
                    </button>
                  </td>
                </tr>
              ))}
            </tbody>
          </table>
        )}
      </section>

      <section className="group">
        <div className="group-head">
          <h2>{t("admin.consoleAccount")}</h2>
          {pwHint && (
            <span className={`badge ${pwHint === t("admin.consoleSaved") ? "ok" : "warn"}`}>{pwHint}</span>
          )}
        </div>
        <p className="note">
          {view.password_set
            ? `${t("admin.consoleHint")} ${t("admin.consoleUser")}: ${view.console_user}`
            : `${t("admin.consoleHint")} ${t("admin.consoleNone")}`}
        </p>
        <div className="row admin-password">
          {view.password_set && (
            <label className="field">
              <span>{t("admin.consoleCurrent")}</span>
              <input type="password" value={oldPw} onChange={(e) => setOldPw(e.target.value)} autoComplete="current-password" />
            </label>
          )}
          <label className="field">
            <span>{t("admin.consoleUser")}</span>
            <input
              value={consoleUser}
              placeholder={view.console_user || "admin"}
              onChange={(e) => setConsoleUser(e.target.value)}
              autoComplete="username"
            />
          </label>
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
          <button className="btn" onClick={() => void saveConsole()} disabled={busy || (!consoleUser.trim() && !newPw)}>
            {t("admin.consoleSave")}
          </button>
        </div>
        <p className="note">{t("admin.consoleUserHint")} · {t("admin.passwordPlaceholder")}</p>
      </section>

      <section className="group">
        <div className="group-head">
          <h2>{t("admin.fingerprintTitle")}</h2>
          {fpHint && (
            <span className={`badge ${fpHint === t("admin.fingerprintSaved") ? "ok" : "warn"}`}>{fpHint}</span>
          )}
        </div>
        <p className="note">{t("admin.fingerprintHint")}</p>
        {[
          { label: t("admin.fingerprintRelay"), value: fingerprints?.relay ?? "" },
          { label: t("admin.fingerprintConsole"), value: fingerprints?.console ?? "" },
        ].map((f) =>
          f.value ? (
            <div className="row admin-password" key={f.label}>
              <label className="field">
                <span>{f.label}</span>
                <input className="mono" readOnly value={f.value} onFocus={(e) => e.currentTarget.select()} />
              </label>
              <button className="btn ghost" onClick={() => void copy(f.value)}>
                {copied === f.value ? t("admin.fingerprintCopied") : t("admin.fingerprintCopy")}
              </button>
              {f.label === t("admin.fingerprintRelay") && (
                <button className="btn" onClick={() => void regenerateRelayCertificate()} disabled={busy}>
                  {t("admin.relayCertRegenerate")}
                </button>
              )}
              {f.label === t("admin.fingerprintConsole") && (
                <button className="btn" onClick={() => void regenerateConsoleCertificate()} disabled={busy}>
                  {t("admin.consoleCertRegenerate")}
                </button>
              )}
            </div>
          ) : (
            <p className="note" key={f.label}>
              {f.label}: {t("admin.fingerprintUnknown")}
            </p>
          ),
        )}
        {fingerprints && (
          <div className="row admin-password">
            <label className="field">
              <span>
                {t("admin.fingerprintNew")}{" "}
                <span className="note">
                  {fingerprints.relay_pinned ? t("admin.fingerprintPinned") : t("admin.fingerprintRemembered")}
                </span>
              </span>
              <input
                className="mono"
                value={fpEdit}
                onChange={(e) => setFpEdit(e.target.value)}
                placeholder={t("server.fingerprintPlaceholder")}
                spellCheck={false}
                autoComplete="off"
                autoCapitalize="off"
                disabled={busy}
              />
            </label>
            <button
              className="btn"
              onClick={() => void saveFingerprint()}
              disabled={busy || normalizeFingerprint(fpEdit) === null || normalizeFingerprint(fpEdit) === (fingerprints.relay ?? "")}
            >
              {t("admin.fingerprintSave")}
            </button>
          </div>
        )}
        <p className="note">{t("admin.fingerprintEditHint")}</p>
        <p className="note">{t("admin.fingerprintConsoleHint")}</p>
      </section>

      <section className="group">
        <div className="group-head">
          <h2>{t("admin.tokenTitle")}</h2>
          {tokenHint && (
            <span className={`badge ${tokenHint === t("admin.tokenSaved") ? "ok" : "warn"}`}>{tokenHint}</span>
          )}
        </div>
        <p className="note">{t("admin.tokenHint")}</p>
        {token === null ? (
          <p className="note">{t("admin.tokenOffline")}</p>
        ) : (
          <>
            <div className="row admin-password">
              <label className="field">
                <span>{t("admin.tokenCurrent")}</span>
                <input
                  className="mono"
                  readOnly
                  value={token || t("admin.tokenEmpty")}
                  onFocus={(e) => e.currentTarget.select()}
                />
              </label>
              {token && (
                <button className="btn ghost" onClick={() => void copy(token)}>
                  {copied === token ? t("admin.fingerprintCopied") : t("admin.fingerprintCopy")}
                </button>
              )}
              <label className="field">
                <span>{t("admin.tokenNew")}</span>
                <input value={tokenEdit} onChange={(e) => setTokenEdit(e.target.value)} autoComplete="off" />
              </label>
              <button className="btn" onClick={() => void saveToken()} disabled={busy || !tokenEdit.trim()}>
                {t("admin.tokenSave")}
              </button>
            </div>
          </>
        )}
      </section>
    </>
  );
}
