export const WALLPAPERS = ["smoke", "aurora", "iris"] as const;
export type WallpaperPreset = typeof WALLPAPERS[number];
export type Wallpaper = WallpaperPreset | Blob;

/** 桌面版只传预设名或 localImage 重新编码后的位图，不传原始文件或路径。 */
export async function wallpaperBytes(value: Wallpaper): Promise<ArrayBuffer> {
  return typeof value === "string" ? new TextEncoder().encode(value).buffer : value.arrayBuffer();
}

/** Rust 已检查大小和文件签名。部分 WebView 不支持输出 WebP，canvas 会改用 PNG。 */
export function desktopWallpaper(data: ArrayBuffer): Wallpaper {
  const bytes = new Uint8Array(data);
  if (bytes[0] === 0x89) return new Blob([bytes], { type: "image/png" });
  if (bytes[0] === 0x52) return new Blob([bytes], { type: "image/webp" }); // RIFF
  const name = new TextDecoder().decode(bytes);
  return WALLPAPERS.find((p) => p === name) ?? "smoke";
}

/** 网页版继续使用原来的 IndexedDB，切回内置背景即覆盖照片。 */
export async function browserWallpaper(next?: Wallpaper): Promise<Wallpaper> {
  const db = await new Promise<IDBDatabase>((resolve, reject) => {
    const request = indexedDB.open("airhand.appearance", 1);
    request.onupgradeneeded = () => request.result.createObjectStore("wallpaper");
    request.onsuccess = () => resolve(request.result);
    request.onerror = () => reject(request.error);
  });
  try {
    return await new Promise<Wallpaper>((resolve, reject) => {
      const tx = db.transaction("wallpaper", next ? "readwrite" : "readonly");
      const store = tx.objectStore("wallpaper");
      const request = next ? store.put(next, "active") : store.get("active");
      tx.onabort = () => reject(tx.error);
      tx.oncomplete = () => {
        const value = next ?? request.result;
        const isImage = value instanceof Blob && (value.type === "image/webp" || value.type === "image/png");
        resolve(isImage || WALLPAPERS.includes(value) ? value : "smoke");
      };
    });
  } finally {
    db.close();
  }
}
