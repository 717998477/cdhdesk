// 桌面版由 Rust 直接解 RIV，不加载 Wasm。只有浏览器需要 riv-web。
import { isTauri } from "@tauri-apps/api/core";

export type RivBackend = "native" | WebAssembly.Module;

async function backend(): Promise<RivBackend | null> {
  if (isTauri()) return "native";
  if (typeof document === "undefined" || typeof WebAssembly === "undefined") return null;
  if (import.meta.env.AIRHAND_DESKTOP) return null;
  // 桌面开发时文件可以不存在；即使本机有网页构建缓存，桌面打包也能移除这条动态导入。
  const assets = import.meta.glob<string>("./riv_web.wasm", { import: "default", query: "?url" });
  try {
    const load = assets["./riv_web.wasm"];
    if (!load) throw new Error("missing RIV browser decoder");
    const res = await fetch(await load(), { signal: AbortSignal.timeout(5000) });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await WebAssembly.compile(await res.arrayBuffer());
  } catch (error) {
    console.warn("RIV decoder unavailable", error);
    return null;
  }
}

export const rivBackend = backend();
