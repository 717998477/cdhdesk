import { defineConfig } from "vite";
import react from "@vitejs/plugin-react";

// Tauri 的构建钩子设置 TAURI_ENV_PLATFORM。桌面版用原生解码器，只有网页控制台需要 Wasm。
const desktop = !!process.env.TAURI_ENV_PLATFORM;
if (!desktop) await import("./scripts/build-riv-web.mjs");

export default defineConfig({
  plugins: [react()],
  define: { "import.meta.env.AIRHAND_DESKTOP": desktop },
  // 相对路径：网页版放在反向代理的子路径下（例如 https://example.com/airhand/）也能用
  base: "./",
  clearScreen: false,
  server: {
    // Tauri 期望固定端口
    port: 1420,
    strictPort: true,
    watch: { ignored: ["**/src-tauri/**"] },
    // 在浏览器里打开开发服务器 = 网页版：WebSocket 转给本机运行的 airhand-web（见 README"开发"一节）
    proxy: { "/ws": { target: "http://127.0.0.1:8080", ws: true } },
  },
  build: {
    // WebView2 基于最新 Chromium；网页版也只支持有 WebCodecs 的新浏览器
    target: "es2023",
    assetsInlineLimit: 0,
    chunkSizeWarningLimit: 800,
  },
  worker: {
    format: "es",
    // libopus-wasm 只在 Node 环境才动态导入它，浏览器的 Worker 不需要打包占位模块。
    rolldownOptions: { external: ["node:module"] },
  },
});
