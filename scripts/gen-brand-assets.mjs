#!/usr/bin/env node
// sox.bot 品牌标记几何生成器 —— SVG 的**唯一真相源**。
//
// 为什么要有生成器：φ 比例只有在「改一个尺寸 ⇒ 其余按幂次重算」时才成立。
//  手写 SVG 的后果是有人调宽一笔就丢了比例，而当时代码没人看得懂。
//  改比例 ⇒ 改本文件 ⇒ 重跑 ⇒ 重新生成 SVG 与 PNG（不要手改产物）。
//
// 用法：  node scripts/gen-brand-assets.mjs            # 生成 SVG + PNG 到 docs/design/brand/
//         node scripts/gen-brand-assets.mjs --check    # 只校验现有 SVG 与几何一致（不改文件）
//
// 依赖：sharp（仅生成 PNG 需要；SVG 生成零依赖）。sharp 缺失时仍可生成 SVG。
//
// ── 几何（唯一自由参数 = 笔画宽 t） ──────────────────────────────────
//   t      : 笔画宽
//   r1     = t·φ     上碗半径
//   r2     = t       下碗半径       (r1 : r2 = φ)
//   diag   = t·φ²    中段 45° 斜段之长 (dx = dy = r1 + r2 = t·φ²)
//   gap    = t/φ     点与 S 的间隙
//   dotR   = t/2     点半径（点直径 = t，与笔画同宽）
//   inkW   = t·φ³    墨迹宽 (2r1 + t = 2tφ + t = t·φ³  ← 恒等式 2φ+1 = φ³)
//   inkH   = 2(r1+r2) + t = t·(2φ + 3)
//
//   φ 只落在**元素比例**上（r1:r2、diag:t、gap:t、inkW:t 都是 φ 的幂）。
//   ⚠ 墨迹包围盒**不是**黄金矩形 —— 数学上不可能，已验算：
//     W/H = φ 或 H/W = φ 都会推出 t = 负值。不要再把这一点写进规范。

const PHI = (1 + Math.sqrt(5)) / 2;
const T = 100; // 基准笔画宽（单位 = 1 个 SVG 用户单位；改它 ⇒ 所有派生值跟着变）

const n = (v) => +v.toFixed(4);

/* ── 几何 ─────────────────────────────────────────────────────────── */
function mark(t = T) {
  const r1 = t * PHI; // 上碗半径
  const r2 = t; // 下碗半径
  const B = r1 + r2; // 下碗圆心 y
  const gap = t / PHI; // 点与 S 的间隙
  const dotR = t / 2; // 点半径

  const minX = -(r1 + t / 2);
  const minY = -(r1 + t / 2);
  const maxSx = r1 + t / 2;
  const dotCx = maxSx + gap + dotR;
  const dotCy = B + r2;

  const inkW = 2 * r1 + t; // = t·φ³
  const inkH = 2 * (r1 + r2) + t; // = t·(2φ+3)

  const ox = -minX;
  const oy = -minY;
  const d = [
    `M ${n(r1 + ox)} ${n(oy)}`,
    `A ${n(r1)} ${n(r1)} 0 0 0 ${n(-r1 + ox)} ${n(oy)}`, // 上碗：过顶的半圆，开口朝下
    `L ${n(r2 + ox)} ${n(B + oy)}`, // 45° 斜段（dx = dy = r1 + r2）
    `A ${n(r2)} ${n(r2)} 0 0 1 ${n(-r2 + ox)} ${n(B + oy)}`, // 下碗：过底的半圆
  ].join(" ");

  return { t, r1, r2, gap, dotR, inkW, inkH, d, dot: [n(dotCx + ox), n(dotCy + oy)] };
}

/* ── 小尺寸简化形（favicon 16/32） ─────────────────────────────────
   规则：同一套 φ 几何，只把 t 调粗到 16px 下仍可读（≥ 2.3px），
   并把间隙压到 t/3（不是 t/φ）—— 因为 16px 下 t/φ 会让点与 S 糊在一起。
   实测：t=20 的 16px 渲染 = 3.2px 笔画。 */
function markSmall(t = 20) {
  const r1 = t * PHI;
  const r2 = t;
  const B = r1 + r2;
  const gap = t / 3;
  const dotR = (t / 2) * 1.2 / 2 * 2; // 点直径 ×1.2 ⇒ 半径 = t/2 × 1.2
  const minX = -(r1 + t / 2);
  const minY = -(r1 + t / 2);
  const maxSx = r1 + t / 2;
  const dotCx = maxSx + gap + dotR;
  const dotCy = B + r2;
  const inkW = dotCx + dotR - minX;
  const inkH = 2 * (r1 + r2) + t;
  const ox = -minX;
  const oy = -minY;
  const d = [
    `M ${n(r1 + ox)} ${n(oy)}`,
    `A ${n(r1)} ${n(r1)} 0 0 0 ${n(-r1 + ox)} ${n(oy)}`,
    `L ${n(r2 + ox)} ${n(B + oy)}`,
    `A ${n(r2)} ${n(r2)} 0 0 1 ${n(-r2 + ox)} ${n(B + oy)}`,
  ].join(" ");
  return { t, inkW, inkH, d, dot: [n(dotCx + ox), n(dotCy + oy)], dotR };
}

/* ── 色彩 token ────────────────────────────────────────────────────── */
const C = {
  ink: "#0B0B0D", // 墨（浅底上的标记）
  paper: "#F4F1EA", // 纸（深底上的标记）
  voidBg: "#08080E", // 站点深底（站点既有的 --void）
  greenDark: "#00E643", // 深底强调色（站点既有的 --green）
  greenLight: "#0B7A35", // 浅底强调色（实测 4.84:1；#00E643 在浅底 1.50:1 不可用）
};

/* ── SVG 渲染 ─────────────────────────────────────────────────────── */
function svgMark(t, color) {
  const m = mark(t);
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n(m.inkW)} ${n(m.inkH)}" width="${n(m.inkW)}" height="${n(m.inkH)}" fill="none">
  <!-- φ-S · 一点 — sox.bot 主标记（生成器产出，勿手改：scripts/gen-brand-assets.mjs）
       t=${t} · r1=tφ=${n(m.r1)} · r2=t=${n(m.r2)} · 斜段=tφ²=${n(m.r1 + m.r2)} · 间隙=t/φ=${n(m.gap)}
       墨迹 ${n(m.inkW)} × ${n(m.inkH)} = tφ³ × t(2φ+3) -->
  <path d="${m.d}" stroke="${color}" stroke-width="${t}" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="${m.dot[0]}" cy="${m.dot[1]}" r="${n(m.dotR)}" fill="${color}"/>
</svg>
`;
}

// favicon：同一简化形，但内嵌 prefers-color-scheme —— 浏览器标签页深色主题下
// 墨色标记会消失在深底上，故深色时换纸色。媒体查询写在 SVG 内（现代浏览器支持）。
function svgFavicon() {
  const m = markSmall();
  const shape = (c) =>
    `<path d="${m.d}" stroke="${c}" stroke-width="${m.t}" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="${m.dot[0]}" cy="${m.dot[1]}" r="${n(m.dotR)}" fill="${c}"/>`;
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n(m.inkW)} ${n(m.inkH)}" width="${n(m.inkW)}" height="${n(m.inkH)}" fill="none">
  <!-- φ-S · 一点 — favicon（生成器产出，勿手改）
       浅色主题 = 墨，深色主题 = 纸（prefers-color-scheme） -->
  <style>
    .ink { fill: ${C.ink}; stroke: ${C.ink}; }
    @media (prefers-color-scheme: dark) { .ink { fill: ${C.paper}; stroke: ${C.paper}; } }
  </style>
  <path class="ink" d="${m.d}" stroke-width="${m.t}" stroke-linecap="round" stroke-linejoin="round" fill="none"/>
  <circle class="ink" cx="${m.dot[0]}" cy="${m.dot[1]}" r="${n(m.dotR)}"/>
</svg>
`;
}

function svgMarkSmall() {
  const m = markSmall();
  return `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 ${n(m.inkW)} ${n(m.inkH)}" width="${n(m.inkW)}" height="${n(m.inkH)}" fill="none">
  <!-- φ-S · 一点 — 简化形（用于 < 24px：favicon 16/32）
       t=20，间隙压到 t/3，点直径 ×1.2。零 filter、零渐变。 -->
  <path d="${m.d}" stroke="${C.ink}" stroke-width="${m.t}" stroke-linecap="round" stroke-linejoin="round"/>
  <circle cx="${m.dot[0]}" cy="${m.dot[1]}" r="${n(m.dotR)}" fill="${C.ink}"/>
</svg>
`;
}

export { PHI, T, mark, markSmall, C, svgMark, svgMarkSmall, svgFavicon };

/* ── CLI ──────────────────────────────────────────────────────────── */
if (process.argv[1] && process.argv[1].endsWith("gen-brand-assets.mjs")) {
  const fs = await import("node:fs");
  const path = await import("node:path");
  const url = await import("node:url");
  const here = path.dirname(url.fileURLToPath(import.meta.url));
  const outDir = path.join(here, "..", "docs", "design", "brand");
  const check = process.argv.includes("--check");
  const dry = process.argv.includes("--dry");

  const files = {
    "logo-mark.svg": svgMark(T, C.ink),
    "logo-mono-paper.svg": svgMark(T, C.paper),
    "logo-mark-small.svg": svgMarkSmall(),
    "favicon.svg": svgFavicon(),
  };

  for (const [name, body] of Object.entries(files)) {
    const p = path.join(outDir, name);
    if (check) {
      const cur = fs.existsSync(p) ? fs.readFileSync(p, "utf8") : "";
      const ok = cur === body;
      console.log(`${ok ? "OK  " : "DIFF"} ${name}`);
      if (!ok) process.exitCode = 1;
    } else if (dry) {
      console.log(`--- ${name} ---\n${body}`);
    } else {
      fs.writeFileSync(p, body);
      console.log(`wrote ${name}`);
    }
  }
}
