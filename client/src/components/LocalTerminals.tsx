// 本机查看是只读的，不占用会话，也不改变正在运行的程序看到的行列数。
import { useEffect, useLayoutEffect, useRef, useState } from "react";
import "@xterm/xterm/css/xterm.css";
import { api, type LocalTerminal } from "../lib/api";
import { t, useT } from "../lib/i18n";
import { OS } from "../lib/platform";
import { store } from "../lib/store";
import { createTerminal } from "../lib/terminal";
import { IconClose, IconTerminal, IconTrash } from "./Icons";
import { GlassSelect } from "./LiquidGlass";

export default function LocalTerminals({ terminals, onClose }: {
  terminals: LocalTerminal[];
  onClose: () => void;
}) {
  const t = useT();
  const dialog = useRef<HTMLDialogElement>(null);
  const [selected, setSelected] = useState(terminals[0].number);
  const current = terminals.find((term) => term.number === selected) ?? terminals[0];
  useLayoutEffect(() => {
    if (!dialog.current?.open) dialog.current?.showModal();
  }, []);

  return (
    <dialog ref={dialog} className="dialog local-terminals" aria-labelledby="local-term-title" onClose={onClose}>
      <header>
        <h1 className="card-title" id="local-term-title">
          <IconTerminal size={18} />{t("terminal.local")}
        </h1>
        <GlassSelect name="terminal" aria-label={t("terminal.label")} value={current.number} onChange={(e) => setSelected(Number(e.target.value))}>
          {terminals.map((term) => (
            <option key={term.number} value={term.number}>
              #{term.number} · {term.name || t("host.unknownDevice")} · {t(term.attached ? "terminal.attached" : "common.disconnected")}
            </option>
          ))}
        </GlassSelect>
        <button className="danger-ghost small" onClick={() => store.setConfirm({ kind: "endTerminal", n: current.number })}>
          <IconTrash size={16} />{t("confirm.endTerminal.ok")}
        </button>
        <button className="icon-btn" aria-label={t("session.close")} onClick={() => dialog.current?.close()}>
          <IconClose size={18} />
        </button>
      </header>
      <Output key={current.number} number={current.number} />
    </dialog>
  );
}

function Output({ number }: { number: number }) {
  const ref = useRef<HTMLDivElement>(null);
  const [failed, setFailed] = useState(false);
  useEffect(() => {
    const host = api.host!;
    const term = createTerminal(14, true);
    if (OS === "win") term.options.windowsPty = { backend: "conpty", buildNumber: 22000 };
    term.open(ref.current!);
    let stopped = false;
    let timer: number;
    let offset = 0;
    // 一次只取一块；xterm 画完了再取下一块。追上后降低频率，无人查看时不传输出。
    function schedule(ms: number) {
      if (!stopped) timer = window.setTimeout(read, ms);
    }
    async function read() {
      if (document.hidden) return schedule(500);
      try {
        const chunk = await host.readTerminal(number, offset);
        if (stopped || !chunk) return;
        setFailed(false);
        const { cols, rows } = chunk.size;
        if (term.cols !== cols || term.rows !== rows) term.resize(cols, rows);
        if (chunk.offset !== offset) {
          term.reset();
          term.writeln(t("terminal.gap"));
        }
        const data = Uint8Array.from(atob(chunk.data), (c) => c.charCodeAt(0));
        offset = chunk.offset + data.length;
        if (data.length) term.write(data, () => schedule(chunk.more ? 0 : 100));
        else schedule(200);
      } catch {
        if (!stopped) setFailed(true);
        schedule(1000);
      }
    }
    void read();
    return () => {
      stopped = true;
      clearTimeout(timer);
      term.dispose();
    };
  }, [number]);
  return (
    <>
      {failed && <p role="alert" className="field-error">{t("terminal.readFailed")}</p>}
      <div className="local-term-output" ref={ref} />
    </>
  );
}
