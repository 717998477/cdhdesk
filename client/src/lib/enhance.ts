// 控制台的 Worker：缩小时做抗混叠重采样，打开增强后还会按亮度做自适应锐化。
// 都在本机的显卡上做，不增加带宽，也不经过 CPU。
//
// * 缩小：按缩小倍数加宽 Lanczos3 滤波核，先横后纵。关闭增强时直接输出，不锐化；
// * 放大：Catmull-Rom（9 次双线性采样拼出 4×4 的三次插值），结果限制在最近 4 个像素的范围内，
//   放大不产生振铃（文字旁边的白边、黑边）；
// * 锐化：思路同 AMD FidelityFX CAS——周围反差已经很大的地方少锐化，不会过冲。只改亮度：
//   色度在 4:2:0 里本来就只有一半的分辨率，锐化它只会放大色边；
// * 用一个 WebGL2 的 OffscreenCanvas（Worker 里所有画面共用，同一时刻只有正在操作的那个会话用到）：
//   VideoFrame 上传成纹理 → 重采样到显示大小（1:1 时跳过）→ 可选锐化，再把这个 canvas 直接画到会话自己的
//   2D canvas 上（都在显卡上；先 transferToImageBitmap 再画要多等约 2 ms）；
// * 浏览器不支持 WebGL2、上下文丢了、连续出错：退回 2D canvas 的高质量缩放（不锐化），见 video.ts。
import { fitSize } from "./fit.ts";

export type EnhanceLevel = "off" | "low" | "medium" | "high";
export const ENHANCE_LEVELS: EnhanceLevel[] = ["off", "low", "medium", "high"];

/**
 * 锐化的强度：CAS 的 peak（反差很小的地方，中心像素比四邻平均多出的部分放大 4|p|/(1+4p) 倍）。
 * 弱 ≈ 0.3 倍、中 ≈ 0.7 倍、强 ≈ 1.3 倍；CAS 本身是 -0.125 ~ -0.2，对压缩过的画面太强
 */
const PEAK: Record<EnhanceLevel, number> = { off: 0, low: -0.06, medium: -0.1, high: -0.14 };

/** 显示区域（设备像素） */
export interface Area {
  w: number;
  h: number;
  /** 固定倍率缩小、独立应用窗口：已是最终宽高，不再按宽高比拟合一次。 */
  fixed?: true;
}

/**
 * 画面 `fw`×`fh` 在 `area`（设备像素；null = 原尺寸）里怎么画。enhance 表示走显卡处理：
 * 缩小时即使不锐化也按显示大小重采样，避免浏览器再插值。缩略图不传 area。
 */
export function renderPlan(fw: number, fh: number, area: Area | null, level: EnhanceLevel): { w: number; h: number; enhance: boolean } {
  if (!(fw > 0 && fh > 0)) return { w: fw, h: fh, enhance: false };
  const size = area && area.w > 0 && area.h > 0
    ? area.fixed ? area : fitSize(fw, fh, area.w, area.h)
    : { w: fw, h: fh };
  if (level === "off" && size.w >= fw && size.h >= fh) return { w: fw, h: fh, enhance: false };
  return { w: size.w, h: size.h, enhance: true };
}

const VERTEX = `#version 300 es
void main() {
  // 盖住整个画面的一个三角形
  vec2 p = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2));
  gl_Position = vec4(p * 2.0 - 1.0, 0.0, 1.0);
}`;

// 纹理的第 0 行是画面的最上面一行（上传时不翻转），画进中间纹理时也一样：都按"y 向下"的画面坐标算
const UPSCALE = `#version 300 es
precision highp float;
uniform sampler2D src;
uniform vec2 srcSize;
uniform vec2 ratio;
out vec4 color;
void main() {
  vec2 pos = gl_FragCoord.xy * ratio;
  vec2 t1 = floor(pos - 0.5) + 0.5;
  vec2 f = pos - t1;
  vec2 w0 = f * (-0.5 + f * (1.0 - 0.5 * f));
  vec2 w1 = 1.0 + f * f * (-2.5 + 1.5 * f);
  vec2 w2 = f * (0.5 + f * (2.0 - 1.5 * f));
  vec2 w3 = f * f * (-0.5 + 0.5 * f);
  vec2 w12 = w1 + w2;
  vec2 t0 = (t1 - 1.0) / srcSize;
  vec2 t3 = (t1 + 2.0) / srcSize;
  vec2 t12 = (t1 + w2 / w12) / srcSize;
  vec3 c =
      (texture(src, vec2(t0.x, t0.y)).rgb * w0.x + texture(src, vec2(t12.x, t0.y)).rgb * w12.x
        + texture(src, vec2(t3.x, t0.y)).rgb * w3.x) * w0.y
    + (texture(src, vec2(t0.x, t12.y)).rgb * w0.x + texture(src, vec2(t12.x, t12.y)).rgb * w12.x
        + texture(src, vec2(t3.x, t12.y)).rgb * w3.x) * w12.y
    + (texture(src, vec2(t0.x, t3.y)).rgb * w0.x + texture(src, vec2(t12.x, t3.y)).rgb * w12.x
        + texture(src, vec2(t3.x, t3.y)).rgb * w3.x) * w3.y;
  // 不超出最近 4 个像素的范围：不产生振铃
  ivec2 i = ivec2(floor(t1));
  ivec2 m = ivec2(srcSize) - 1;
  vec3 a = texelFetch(src, clamp(i, ivec2(0), m), 0).rgb;
  vec3 b = texelFetch(src, clamp(i + ivec2(1, 0), ivec2(0), m), 0).rgb;
  vec3 d = texelFetch(src, clamp(i + ivec2(0, 1), ivec2(0), m), 0).rgb;
  vec3 e = texelFetch(src, clamp(i + ivec2(1, 1), ivec2(0), m), 0).rgb;
  color = vec4(clamp(c, min(min(a, b), min(d, e)), max(max(a, b), max(d, e))), 1.0);
}`;

// 一个输出像素覆盖 ratio 个输入像素。固定 4×4 插值会漏采细线，尤其是 4K 缩到小窗口时。
// 分两遍做一维卷积，工作量随输入像素数增长。边缘只取图内的样本、重新归一化，负瓣不能产生新的极值。
const DOWNSCALE = `#version 300 es
precision highp float;
uniform sampler2D src;
uniform bool vertical;
uniform float ratio;
uniform float flipHeight;
out vec4 color;
void main() {
  vec2 p = gl_FragCoord.xy;
  if (flipHeight > 0.0) p.y = flipHeight - p.y;
  ivec2 size = textureSize(src, 0);
  float center = (vertical ? p.y : p.x) * ratio - 0.5;
  float scale = max(ratio, 1.0);
  int first = max(0, int(ceil(center - 3.0 * scale)));
  int last = min((vertical ? size.y : size.x) - 1, int(floor(center + 3.0 * scale)));
  vec3 sum = vec3(0.0), lo = vec3(1.0), hi = vec3(0.0);
  float weight = 0.0;
  for (int i = first; i <= last; ++i) {
    float x = abs(float(i) - center) / scale;
    vec3 c = texelFetch(src, vertical ? ivec2(int(p.x), i) : ivec2(i, int(p.y)), 0).rgb;
    // Lanczos3 = sinc(x) * sinc(x / 3)，中心的极限是 1。
    float u = 3.14159265359 * x;
    float k = x < 0.00001 ? 1.0 : 3.0 * sin(u) * sin(u / 3.0) / (u * u);
    if (x < 1.0) {
      lo = min(lo, c);
      hi = max(hi, c);
    }
    sum += c * k;
    weight += k;
  }
  color = vec4(clamp(sum / weight, lo, hi), 1.0);
}`;

// 画到 canvas 上（canvas 的 y 向上）
const SHARPEN = `#version 300 es
precision highp float;
uniform sampler2D img;
uniform float peak;
uniform bool downscaled;
out vec4 color;
const vec3 Y = vec3(0.2126, 0.7152, 0.0722);
ivec2 m;
float luma(ivec2 p) { return dot(texelFetch(img, clamp(p, ivec2(0), m), 0).rgb, Y); }
void main() {
  ivec2 size = textureSize(img, 0);
  m = size - 1;
  ivec2 p = ivec2(int(gl_FragCoord.x), size.y - 1 - int(gl_FragCoord.y));
  vec3 rgb = texelFetch(img, p, 0).rgb;
  float e = dot(rgb, Y);
  float a = luma(p + ivec2(-1, -1)), b = luma(p + ivec2(0, -1)), c = luma(p + ivec2(1, -1));
  float d = luma(p + ivec2(-1, 0)), f = luma(p + ivec2(1, 0));
  float g = luma(p + ivec2(-1, 1)), h = luma(p + ivec2(0, 1)), i = luma(p + ivec2(1, 1));
  // 十字和 3×3 的最小、最大值加在一起（0 ~ 2）：离 0 或 2 越近，反差已经越大，越少锐化
  float mn = min(min(min(d, e), min(f, b)), h);
  mn += min(mn, min(min(a, c), min(g, i)));
  float mx = max(max(max(d, e), max(f, b)), h);
  mx += max(mx, max(max(a, c), max(g, i)));
  float amp = sqrt(clamp(min(mn, 2.0 - mx) / max(mx, 1e-5), 0.0, 1.0));
  // 白底黑字缩小后，笔画可能只剩一个灰色像素。邻域有纯白就完全不锐化会丢掉这些笔画的对比度；
  // 按中心像素离黑白两端的余量补一点，纯黑、纯白本身不动。
  if (downscaled) amp = max(amp, sqrt(max(0.0, min(e, 1.0 - e))));
  float w = amp * peak;
  float l = (e + w * (b + d + f + h)) / (1.0 + 4.0 * w);
  color = vec4(clamp(rgb + (l - e), 0.0, 1.0), 1.0);
}`;

/** 连续出错这么多次就不再用（退回 2D canvas） */
const MAX_FAILURES = 3;

interface Target {
  texture: WebGLTexture;
  fbo: WebGLFramebuffer;
  w: number;
  h: number;
}

class Enhancer {
  private readonly canvas: OffscreenCanvas;
  private readonly gl: WebGL2RenderingContext;
  private readonly upscale: WebGLProgram;
  private readonly downscale: WebGLProgram;
  private readonly sharpen: WebGLProgram;
  private readonly src: WebGLTexture;
  private readonly rows: Target;
  private readonly mid: Target;
  private readonly maxSize: number;
  private readonly u: {
    src: WebGLUniformLocation | null;
    srcSize: WebGLUniformLocation | null;
    ratio: WebGLUniformLocation | null;
    vertical: WebGLUniformLocation | null;
    downRatio: WebGLUniformLocation | null;
    flipHeight: WebGLUniformLocation | null;
    img: WebGLUniformLocation | null;
    peak: WebGLUniformLocation | null;
    downscaled: WebGLUniformLocation | null;
  };

  constructor() {
    this.canvas = new OffscreenCanvas(16, 16);
    const gl = this.canvas.getContext("webgl2", {
      alpha: false,
      antialias: false,
      depth: false,
      stencil: false,
      premultipliedAlpha: false,
      preserveDrawingBuffer: false,
      failIfMajorPerformanceCaveat: true,
    });
    if (!gl) throw new Error("no WebGL2");
    this.gl = gl;
    this.upscale = program(gl, UPSCALE);
    this.downscale = program(gl, DOWNSCALE);
    this.sharpen = program(gl, SHARPEN);
    this.u = {
      src: gl.getUniformLocation(this.upscale, "src"),
      srcSize: gl.getUniformLocation(this.upscale, "srcSize"),
      ratio: gl.getUniformLocation(this.upscale, "ratio"),
      vertical: gl.getUniformLocation(this.downscale, "vertical"),
      downRatio: gl.getUniformLocation(this.downscale, "ratio"),
      flipHeight: gl.getUniformLocation(this.downscale, "flipHeight"),
      img: gl.getUniformLocation(this.sharpen, "img"),
      peak: gl.getUniformLocation(this.sharpen, "peak"),
      downscaled: gl.getUniformLocation(this.sharpen, "downscaled"),
    };
    this.src = texture(gl, gl.LINEAR);
    const target = (): Target => ({ texture: texture(gl, gl.NEAREST), fbo: gl.createFramebuffer()!, w: 0, h: 0 });
    this.rows = target();
    this.mid = target();
    this.maxSize = Math.min(gl.getParameter(gl.MAX_TEXTURE_SIZE) as number, gl.getParameter(gl.MAX_RENDERBUFFER_SIZE) as number);
    gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, false);
    gl.pixelStorei(gl.UNPACK_PREMULTIPLY_ALPHA_WEBGL, false);
    // 不需要顶点数据（见 VERTEX），但有的实现要求绑着一个顶点数组
    gl.bindVertexArray(gl.createVertexArray());
  }

  get lost(): boolean {
    return this.gl.isContextLost();
  }

  /** 中间纹理只在尺寸变了时分配。最后一遍直接画到 canvas（target = null）。 */
  private pass(src: WebGLTexture, target: Target | null, w: number, h: number) {
    const gl = this.gl;
    gl.bindFramebuffer(gl.FRAMEBUFFER, target?.fbo ?? null);
    if (target && (target.w !== w || target.h !== h)) {
      gl.bindTexture(gl.TEXTURE_2D, target.texture);
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, target.texture, 0);
      target.w = w;
      target.h = h;
    }
    gl.viewport(0, 0, w, h);
    gl.bindTexture(gl.TEXTURE_2D, src);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
  }

  /** 把 `frame` 缩放到 `w`×`h` 并按需锐化。放不下（超过显卡的纹理上限）返回 null；出错时抛出 */
  render(frame: VideoFrame, w: number, h: number, level: EnhanceLevel): OffscreenCanvas | null {
    const gl = this.gl;
    const fw = frame.displayWidth;
    const fh = frame.displayHeight;
    const downscaled = w < fw || h < fh;
    if (!downscaled && level === "off") return null;
    if (w > this.maxSize || h > this.maxSize || fw > this.maxSize || fh > this.maxSize) return null;
    if (this.canvas.width !== w || this.canvas.height !== h) {
      this.canvas.width = w;
      this.canvas.height = h;
    }
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.src);
    gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, gl.RGBA, gl.UNSIGNED_BYTE, frame);

    const resize = w !== fw || h !== fh;
    if (downscaled) {
      gl.useProgram(this.downscale);
      gl.uniform1i(this.u.vertical, 0);
      gl.uniform1f(this.u.downRatio, fw / w);
      gl.uniform1f(this.u.flipHeight, 0);
      this.pass(this.src, this.rows, w, fh);
      // 只有直接画到 canvas 时才翻转 y；否则由最后的锐化完成。
      gl.uniform1i(this.u.vertical, 1);
      gl.uniform1f(this.u.downRatio, fh / h);
      gl.uniform1f(this.u.flipHeight, level === "off" ? h : 0);
      this.pass(this.rows.texture, level === "off" ? null : this.mid, w, h);
    } else if (resize) {
      gl.useProgram(this.upscale);
      gl.uniform1i(this.u.src, 0);
      gl.uniform2f(this.u.srcSize, fw, fh);
      gl.uniform2f(this.u.ratio, fw / w, fh / h);
      this.pass(this.src, this.mid, w, h);
    }

    if (level !== "off") {
      gl.useProgram(this.sharpen);
      gl.uniform1i(this.u.img, 0);
      gl.uniform1f(this.u.peak, PEAK[level]);
      gl.uniform1i(this.u.downscaled, downscaled ? 1 : 0);
      this.pass(resize ? this.mid.texture : this.src, null, w, h);
    }
    if (gl.isContextLost()) throw new Error("WebGL context lost");
    return this.canvas;
  }
}

function program(gl: WebGL2RenderingContext, fragment: string): WebGLProgram {
  const p = gl.createProgram()!;
  for (const [type, src] of [[gl.VERTEX_SHADER, VERTEX], [gl.FRAGMENT_SHADER, fragment]] as const) {
    const s = gl.createShader(type)!;
    gl.shaderSource(s, src);
    gl.compileShader(s);
    if (!gl.getShaderParameter(s, gl.COMPILE_STATUS) && !gl.isContextLost()) {
      throw new Error(`shader: ${gl.getShaderInfoLog(s)}`);
    }
    gl.attachShader(p, s);
  }
  gl.linkProgram(p);
  if (!gl.getProgramParameter(p, gl.LINK_STATUS) && !gl.isContextLost()) {
    throw new Error(`program: ${gl.getProgramInfoLog(p)}`);
  }
  return p;
}

function texture(gl: WebGL2RenderingContext, filter: number): WebGLTexture {
  const t = gl.createTexture()!;
  gl.bindTexture(gl.TEXTURE_2D, t);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, filter);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, filter);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
  gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);
  return t;
}

// Worker 里共用一个（WebGL 上下文的个数有限）
let shared: Enhancer | null = null;
let failures = 0;

/**
 * 把 `frame` 缩放到 `w`×`h` 并按需锐化，返回画好的 canvas（共用的：马上画走，下一次调用会覆盖它）。
 * 不支持、放不下、出错时返回 null，调用的一方照原来的方法画
 */
export function enhance(frame: VideoFrame, w: number, h: number, level: EnhanceLevel): OffscreenCanvas | null {
  if (failures >= MAX_FAILURES || typeof OffscreenCanvas === "undefined") return null;
  try {
    if (!shared || shared.lost) shared = new Enhancer();
    const out = shared.render(frame, w, h, level);
    failures = 0;
    return out;
  } catch (e) {
    shared = null;
    if (++failures >= MAX_FAILURES) console.warn("picture enhancement unavailable, using the browser's scaling", e);
    return null;
  }
}
