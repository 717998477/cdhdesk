// Windows 版是 x64；conpty.dll 按 Windows 内核的架构选 x64/ 或 arm64/ 下的 OpenConsole.exe。
// 和运行时共用清单。只下载已固定的 NuGet 包，只解出指定的几个文件，不运行包里的安装脚本。
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { fileURLToPath } from "node:url";

const windows = join(dirname(fileURLToPath(import.meta.url)), "../src-tauri/windows");
const { version, sha256, files } = JSON.parse(readFileSync(join(windows, "conpty.json"), "utf8"));
const dir = join(windows, "conpty");
const url = `https://api.nuget.org/v3-flatcontainer/microsoft.windows.console.conpty/${version}/microsoft.windows.console.conpty.${version}.nupkg`;
const digest = (data) => createHash("sha256").update(data).digest("hex");

async function download() {
  for (let attempt = 1; ; attempt++) {
    try {
      const res = await fetch(url, { signal: AbortSignal.timeout(60_000) });
      if (!res.ok) throw new Error(`HTTP ${res.status} ${res.statusText}`);
      return Buffer.from(await res.arrayBuffer());
    } catch (e) {
      if (attempt === 3) throw e;
      console.warn(`ConPTY: download attempt ${attempt} failed: ${e.message}`);
    }
  }
}

// DLL 优先查找同目录下的 OpenConsole.exe，不能让旧文件覆盖按架构选择的版本。
if (existsSync(join(dir, "OpenConsole.exe"))) throw new Error(`Remove unexpected ${dir}/OpenConsole.exe`);
const missing = Object.entries(files).filter(([name, file]) => {
  const path = join(dir, name);
  return !existsSync(path) || digest(readFileSync(path)) !== file.sha256;
});
if (missing.length) {
  console.log(`ConPTY ${version}: downloading ${url}`);
  const data = await download();
  if (digest(data) !== sha256) throw new Error("ConPTY: NuGet package SHA-256 mismatch");
  const tar = process.platform === "win32" ? join(process.env.SystemRoot, "System32/tar.exe") : "bsdtar";
  for (const [name, file] of missing) {
    const bytes = execFileSync(tar, ["-xOf", "-", file.source], { input: data, maxBuffer: 4 * 1024 * 1024 });
    if (digest(bytes) !== file.sha256) throw new Error(`ConPTY: ${name} SHA-256 mismatch`);
    const path = join(dir, name);
    mkdirSync(dirname(path), { recursive: true });
    writeFileSync(path, bytes);
  }
}
console.log(`ConPTY ${version}: verified`);
