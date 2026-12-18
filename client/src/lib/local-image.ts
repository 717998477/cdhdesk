/** 仅在当前用户的 WebView 内解码、缩放成静态图。原文件路径和元数据不随图片保存。 */
export async function localImage(file: File, type: "image/png" | "image/webp"): Promise<Blob> {
  const limit = 32 * 1024 * 1024;
  if (file.size > limit || !["image/png", "image/jpeg", "image/webp"].includes(file.type)) throw new Error();
  const bitmap = await createImageBitmap(file);
  const canvas = document.createElement("canvas");
  try {
    const { width, height } = bitmap;
    const scale = Math.min(1, 3840 / Math.max(width, height), Math.sqrt((3840 * 2160) / (width * height)));
    canvas.width = Math.max(1, Math.floor(width * scale));
    canvas.height = Math.max(1, Math.floor(height * scale));
    const ctx = canvas.getContext("2d");
    if (!ctx) throw new Error();
    ctx.drawImage(bitmap, 0, 0, canvas.width, canvas.height);
  } finally {
    bitmap.close();
  }
  const image = await new Promise<Blob | null>((resolve) => canvas.toBlob(resolve, type, 0.92));
  if (!image || image.size > limit) throw new Error();
  return image;
}
