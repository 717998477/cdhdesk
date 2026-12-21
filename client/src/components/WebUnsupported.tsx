// 网页版用不了时的说明页。
//
// 浏览器只在安全的页面（HTTPS 或 localhost）上提供 WebCodecs、AudioWorklet、剪贴板这些功能；
// 画面在 Worker 里解码、绘制，还要 OffscreenCanvas。
// airhand-web 在同一个端口上同时支持 HTTP 和 HTTPS，所以只要把地址换成 https:// 就行。
import { api } from "../lib/api";
import { useT } from "../lib/i18n";
import { IconWarn } from "./Icons";
import { LangSwitch } from "./SettingsView";
import smoke from "./smoke.webp";

export type Unsupported = "insecure" | "noWebCodecs";

export function webUnsupported(): Unsupported | null {
  if (api.kind !== "web") return null;
  if (!window.isSecureContext) return "insecure";
  // 没有 WebCodecs 时，Wasm 仍能解 RIV 纯无损桌面。
  if (typeof OffscreenCanvas === "undefined" ||
      (typeof VideoDecoder === "undefined" && typeof WebAssembly === "undefined")) return "noWebCodecs";
  return null;
}

export function WebUnsupported({ reason }: { reason: Unsupported }) {
  const t = useT();
  const https = new URL(location.href);
  https.protocol = "https:";
  return (
    <div className="app">
      <div className="wallpaper" aria-hidden><img className="scene" src={smoke} alt="" /></div>
      <main className="main">
        <div className="home">
          <div className="home-inner">
            <section className="card notice-card">
              <div className="notice-icon">
                <IconWarn size={22} />
              </div>
              {reason === "insecure" ? (
                <>
                  <h1 className="card-title">{t("web.insecure.title")}</h1>
                  <p className="card-text">{t("web.insecure.body")}</p>
                  <a className="primary-btn large link-btn" href={https.href}>
                    {https.href}
                  </a>
                  <p className="field-hint">{t("web.insecure.cert")}</p>
                </>
              ) : (
                <>
                  <h1 className="card-title">{t("web.unsupported.title")}</h1>
                  <p className="card-text">{t("web.unsupported.body")}</p>
                </>
              )}
              <LangSwitch />
            </section>
          </div>
        </div>
      </main>
    </div>
  );
}
