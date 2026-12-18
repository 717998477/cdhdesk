import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { localImage } from "../src/lib/local-image.ts";
import { desktopWallpaper, WALLPAPERS, wallpaperBytes } from "../src/lib/wallpaper.ts";

test("重建桌面窗口：预设名、WebP 和不支持 WebP 时的 PNG 都能从保存的字节恢复", async () => {
  for (const preset of WALLPAPERS) {
    assert.equal(desktopWallpaper(await wallpaperBytes(preset)), preset);
  }
  for (const [path, type] of [
    ["../src/components/smoke.webp", "image/webp"],
    ["../src-tauri/icons/32x32.png", "image/png"],
  ]) {
    const bytes = readFileSync(new URL(path, import.meta.url));
    const restored = desktopWallpaper(await wallpaperBytes(new Blob([bytes], { type })));
    assert.ok(restored instanceof Blob);
    assert.equal(restored.type, type);
    assert.deepEqual(Buffer.from(await restored.arrayBuffer()), bytes);
  }
});

test("背景和防窥图片：解码前拒绝非位图和超过 32 MB 的文件", async () => {
  let decoded = false;
  globalThis.createImageBitmap = async () => { decoded = true; throw new Error(); };
  await assert.rejects(localImage(new File(["<svg/>"], "photo.svg", { type: "image/svg+xml" }), "image/webp"));
  await assert.rejects(localImage({ type: "image/png", size: 32 * 1024 * 1024 + 1 } as File, "image/png"));
  assert.equal(decoded, false);
});

test("图片按比例缩放、重新编码，防窥仍输出 PNG，绘制失败也释放位图", async () => {
  const source = new File(["original"], "photo.jpg", { type: "image/jpeg" });
  let closed = 0;
  const bitmap = { width: 7680, height: 4320, close: () => ++closed };
  globalThis.createImageBitmap = async () => bitmap as ImageBitmap;
  let fail = false;
  const canvas = {
    width: 0, height: 0,
    getContext: () => ({
      drawImage(input: unknown, x: number, y: number, width: number, height: number) {
        if (fail) throw new Error("draw");
        assert.equal(input, bitmap);
        assert.deepEqual([x, y, width, height], [0, 0, 3840, 2160]);
      },
    }),
    toBlob(done: (result: Blob) => void, type: string) { done(new Blob(["pixels"], { type })); },
  };
  globalThis.document = { createElement: () => canvas } as unknown as Document;
  for (const format of ["image/webp", "image/png"] as const) {
    const image = await localImage(source, format);
    assert.equal(image.type, format);
    assert.equal(await image.text(), "pixels");
  }
  fail = true;
  await assert.rejects(localImage(source, "image/png"), /draw/);
  assert.equal(closed, 3);
});
