// 双栏文件互传的话痨部分：只有桌面版有（见 src-tauri 的 airhand_link::pane）。
// 打开方式：主页的"我的设备"里点文件互传（这里自己连一条会话，不打开远程桌面），
// 或者远程会话的工具条上点它（直接用那个会话，sid 已经有了）。
import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { api, type PaneEntry, type PaneListing, type TransferProgress } from "../lib/api";
import { useT } from "../lib/i18n";
import "./transfer.css";

/** 主页那边打开它用的事件（见 DeviceList） */
export const TRANSFER_EVENT = "airhand:transfer";

export function openTransfer(code: string) {
  window.dispatchEvent(new CustomEvent(TRANSFER_EVENT, { detail: { code } }));
}

function size(n: number): string {
  if (n >= 1 << 30) return `${(n / (1 << 30)).toFixed(1)} GB`;
  if (n >= 1 << 20) return `${(n / (1 << 20)).toFixed(1)} MB`;
  if (n >= 1 << 10) return `${(n / 1024).toFixed(0)} KB`;
  return `${n} B`;
}

function problemText(e: unknown): string {
  if (typeof e === "string") return e;
  const p = e as { kind?: string; detail?: string } | undefined;
  return p?.kind ? `${p.kind}${p.detail ? `：${p.detail}` : ""}` : "出错了";
}

/** 一栏 */
function Pane(props: {
  title: string;
  listing: PaneListing | null;
  error: string | null;
  selected: Set<string>;
  onSelect: (path: string, on: boolean) => void;
  onEnter: (path: string) => void;
  onUp: () => void;
  onRefresh: () => void;
}) {
  const t = useT();
  const { listing, selected } = props;
  return (
    <section className="pane">
      <header className="pane-head">
        <span className="pane-title">{props.title}</span>
        <div className="pane-crumbs">
          <button className="icon-btn" title={t("files.up")} onClick={props.onUp} disabled={!listing || listing.parent === null}>
            ↑
          </button>
          <button className="icon-btn" title={t("files.refresh")} onClick={props.onRefresh}>⟳</button>
          <span className="pane-path ellipsis" title={listing?.path}>{listing?.path || t("files.roots")}</span>
        </div>
      </header>
      {props.error ? (
        <div className="pane-empty err">{props.error}</div>
      ) : !listing ? (
        <div className="pane-empty">{t("files.loading")}</div>
      ) : listing.entries.length === 0 ? (
        <div className="pane-empty">{t("files.empty")}</div>
      ) : (
        <ul className="pane-list" role="list">
          {listing.entries.map((e: PaneEntry) => (
            <li key={e.path} className={`pane-row ${selected.has(e.path) ? "on" : ""}`}>
              <input type="checkbox" checked={selected.has(e.path)} onClick={(ev) => ev.stopPropagation()}
                onChange={(ev) => props.onSelect(e.path, ev.currentTarget.checked)} />
              <button className={`pane-name ${e.dir ? "dir" : ""}`} onDoubleClick={() => e.dir && props.onEnter(e.path)}
                onClick={() => props.onSelect(e.path, !selected.has(e.path))} title={e.path}>
                <span className="ellipsis">{e.dir ? "📁 " : "📄 "}{e.name}</span>
                {!e.dir && <span className="muted small">{size(e.size)}</span>}
              </button>
              {e.dir && (
                <button className="icon-btn" title={t("files.enter")} onClick={() => props.onEnter(e.path)}>→</button>
              )}
            </li>
          ))}
        </ul>
      )}
    </section>
  );
}

/** 一次复制的那一行 */
function Job({ p, onPause, onResume, onCancel }: {
  p: TransferProgress;
  onPause: () => void;
  onResume: () => void;
  onCancel: () => void;
}) {
  const t = useT();
  const pct = p.total > 0 ? Math.min(100, Math.floor((p.done * 100) / p.total)) : p.state === "done" ? 100 : 0;
  const live = p.state === "running" || p.state === "paused";
  return (
    <div className={`job ${p.state}`}>
      <div className="job-name ellipsis">{p.name || t("files.preparing")}</div>
      <div className="job-bar"><span style={{ width: `${pct}%` }} /></div>
      <div className="job-meta small muted">
        {pct}% · {size(p.done)} / {size(p.total)}
        {p.state === "paused" && ` · ${t("files.paused")}`}
        {p.state === "done" && ` · ${t("files.done")}`}
        {p.state === "cancelled" && ` · ${t("files.cancelled")}`}
        {p.state === "failed" && ` · ${p.error ?? t("files.failed")}`}
      </div>
      {live && (
        <div className="job-actions">
          <button className="ghost-btn small" onClick={p.state === "paused" ? onResume : onPause}>
            {p.state === "paused" ? t("files.resume") : t("files.pause")}
          </button>
          <button className="ghost-btn small" onClick={onCancel}>{t("files.cancel")}</button>
        </div>
      )}
    </div>
  );
}

/** 双栏互传的窗口：左本机、右对面 */
export function TransferDialog({ code, sid, onClose }: {
  code: string;
  /** 已经连着的会话（远程会话里点开的）；没有就自己连一条"只传文件"的 */
  sid?: number | null;
  onClose: () => void;
}) {
  const t = useT();
  const pane = api.pane;
  const [session, setSession] = useState<number | null>(sid ?? null);
  const [error, setError] = useState<string | null>(null);
  const [left, setLeft] = useState<PaneListing | null>(null);
  const [right, setRight] = useState<PaneListing | null>(null);
  const [leftError, setLeftError] = useState<string | null>(null);
  const [rightError, setRightError] = useState<string | null>(null);
  const [selLeft, setSelLeft] = useState<Set<string>>(new Set());
  const [selRight, setSelRight] = useState<Set<string>>(new Set());
  const [jobs, setJobs] = useState<TransferProgress[]>([]);
  const ownSid = useRef<number | null>(null);

  const patchJob = useCallback((p: TransferProgress) => {
    setJobs((list) => {
      const i = list.findIndex((j) => j.id === p.id);
      const next = i < 0 ? [...list, p] : list.map((j) => (j.id === p.id ? p : j));
      // 只留最近的这些，免得越滚越长
      return next.slice(-8);
    });
  }, []);

  // 暂停 / 继续 / 取消：先在本机把状态改掉（按钮立刻有反应），再把话带过去；
  // 带不过去就把错误摆出来——以前是 void 一扔，点了像没点
  const act = useCallback(
    async (job: TransferProgress, state: TransferProgress["state"], send: () => Promise<void>) => {
      patchJob({ ...job, state });
      try {
        await send();
      } catch (e) {
        patchJob(job);
        setError(problemText(e));
      }
    },
    [patchJob],
  );


  // 自己连一条只传文件的会话（主页点进来的）
  useEffect(() => {
    if (!pane || sid != null) return;
    let live = true;
    void (async () => {
      try {
        const info = await api.connect(
          code,
          {
            resume: null,
            hostKey: null,
            pairing: null,
            settings: { fps: 30, bitrateKbps: 4000, maxShort: 1080, adaptive: true, codec: "h264" },
            audio: false,
            files: true,
          },
          null,
          () => {},
          false,
        );
        if (!live) {
          void api.command({ cmd: "disconnect", sid: info.sid });
          return;
        }
        ownSid.current = info.sid;
        setSession(info.sid);
      } catch (e) {
        if (live) setError(problemText(e));
      }
    })();
    return () => {
      live = false;
      if (ownSid.current != null) void api.command({ cmd: "disconnect", sid: ownSid.current });
    };
  }, [code, pane, sid]);

  useEffect(() => {
    if (!pane) return;
    return pane.onProgress(patchJob);
  }, [pane, patchJob]);

  const loadLeft = useCallback(async (path: string) => {
    if (!pane) return;
    try {
      setLeft(await pane.local(path));
      setLeftError(null);
      setSelLeft(new Set());
    } catch (e) {
      setLeftError(problemText(e));
    }
  }, [pane]);

  const loadRight = useCallback(async (path: string) => {
    if (!pane || session == null) return;
    try {
      setRight(await pane.remote(session, path));
      setRightError(null);
      setSelRight(new Set());
    } catch (e) {
      setRightError(problemText(e));
    }
  }, [pane, session]);

  useEffect(() => {
    void loadLeft("");
  }, [loadLeft]);

  useEffect(() => {
    if (session != null) void loadRight("");
  }, [session, loadRight]);

  const pick = (set: Set<string>, path: string, on: boolean) => {
    const next = new Set(set);
    if (on) next.add(path);
    else next.delete(path);
    return next;
  };

  const up = (listing: PaneListing | null, load: (p: string) => void) => {
    if (listing && listing.parent !== null) load(listing.parent);
  };

  const send = async (dir: "up" | "down") => {
    if (!pane || session == null) return;
    try {
      if (dir === "up" && selLeft.size > 0 && right && !right.path) {
        setError(t("files.needFolder"));
      } else if (dir === "down" && selRight.size > 0 && left && !left.path) {
        setError(t("files.needFolder"));
      } else if (dir === "up" && selLeft.size > 0 && right) {
        await pane.upload(session, [...selLeft], right.path);
        setSelLeft(new Set());
      } else if (dir === "down" && selRight.size > 0 && left) {
        await pane.download(session, [...selRight], left.path);
        setSelRight(new Set());
      }
    } catch (e) {
      setError(problemText(e));
    }
  };

  const live = useMemo(() => jobs.filter((j) => j.state === "running" || j.state === "paused"), [jobs]);
  // 一栏停在根上（盘符列表）时没有"目标目录"可言：对面要的是具体路径，根上没地方放
  const canUp = selLeft.size > 0 && !!right?.path;
  const canDown = selRight.size > 0 && !!left?.path;
  const needFolder = (selLeft.size > 0 && !!right && !right.path) || (selRight.size > 0 && !!left && !left.path);

  if (!pane) return null;

  return (
    <div className="transfer-overlay" role="dialog" aria-modal="true">
      <div className="transfer">
        <header className="transfer-head">
          <span className="transfer-title">{t("files.title")}</span>
          <span className="muted small ellipsis">{code}</span>
          <button className="icon-btn" onClick={onClose} title={t("files.close")}>✕</button>
        </header>
        {error && <div className="transfer-error">{error}</div>}
        {session == null && !error && <div className="transfer-wait">{t("files.connecting")}</div>}
        <div className="transfer-panes">
          <Pane
            title={t("files.local")}
            listing={left}
            error={leftError}
            selected={selLeft}
            onSelect={(p, on) => setSelLeft((s) => pick(s, p, on))}
            onEnter={(p) => void loadLeft(p)}
            onUp={() => up(left, (p) => void loadLeft(p))}
            onRefresh={() => void loadLeft(left?.path ?? "")}
          />
          <div className="transfer-mid">
            <button className="primary-btn" disabled={!canUp || session == null} onClick={() => void send("up")}>
              →
            </button>
            <button className="primary-btn" disabled={!canDown || session == null} onClick={() => void send("down")}>
              ←
            </button>
            {needFolder && <div className="transfer-hint small">{t("files.needFolder")}</div>}
          </div>
          <Pane
            title={t("files.remote")}
            listing={right}
            error={rightError}
            selected={selRight}
            onSelect={(p, on) => setSelRight((s) => pick(s, p, on))}
            onEnter={(p) => void loadRight(p)}
            onUp={() => up(right, (p) => void loadRight(p))}
            onRefresh={() => void loadRight(right?.path ?? "")}
          />
        </div>
        <footer className="transfer-jobs">
          <div className="transfer-jobs-head">
            <span className="small muted">
              {live.length > 0 ? t("files.running", { n: live.length }) : t("files.idle")}
            </span>
            {jobs.some((j) => j.state !== "running" && j.state !== "paused") && (
              <button className="text-btn small" onClick={() => setJobs((l) => l.filter((j) => j.state === "running" || j.state === "paused"))}>
                {t("files.clear")}
              </button>
            )}
          </div>
          {jobs.map((j) => (
            <Job key={j.id} p={j}
              onPause={() => void act(j, "paused", () => pane.pause(j.id))}
              onResume={() => void act(j, "running", () => pane.resume(j.id))}
              onCancel={() => void act(j, "cancelled", () => pane.cancel(j.id))} />
          ))}
        </footer>
      </div>
    </div>
  );
}