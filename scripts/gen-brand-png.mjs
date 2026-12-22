#!/usr/bin/env node
// 从 docs/design/brand/*.svg 生成 PNG 位图产物（favicon / touch icon / maskable / og）。
// 单独一个脚本的理由：PNG 只是 SVG 的**派生产物**，两者不该混在一个脚本里
//   —— 改了 SVG 几何后重跑本脚本即可，不必碰几何代码。
//
// 用法：node scripts/gen-brand-png.mjs
// 依赖：sharp（www.sox.bot 的 node_modules 里已有；用 REQUIRE_PATH 覆盖）
//
// 输出到 docs/design/brand/png/（本仓），再由 build 步骤拷进站点 public/。

import fs from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { createRequire } from "node:module";

const here = path.dirname(fileURLToPath(import.meta.url));
const brandDir = path.join(here, "..", "docs", "design", "brand");
const pngDir = path.join(brandDir, "png");
const sharpPath =
  process.env.SHARP_PATH ||
  "/Users/liangbo/Development/onedotnet/www.sox.bot/node_modules/sharp";
const require = createRequire(import.meta.url);
const sharp = require(sharpPath);

const INK = "#0B0B0D";
const PAPER = "#F4F1EA";
const VOID = "#08080E";
const GREEN = "#00E643";

const mark = fs.readFileSync(path.join(brandDir, "logo-mark.svg"), "utf8");
const markPaper = fs.readFileSync(path.join(brandDir, "logo-mono-paper.svg"), "utf8");
const markSmall = fs.readFileSync(path.join(brandDir, "logo-mark-small.svg"), "utf8");

/** 把一个 svg 回填到指定底色的正方形画布上，标记本身保持等比居中、四周留 pad 比例 */
async function tile({ svg, size, bg, padPct, out }) {
  const inner = Math.round(size * (1 - 2 * padPct));
  const buf = await sharp(Buffer.from(svg), { density: Math.max(300, inner * 4) })
    .resize({ width: inner, height: inner, fit: "contain", background: { r: 0, g: 0, b: 0, alpha: 0 } })
    .png()
    .toBuffer();
  await sharp({
    create: { width: size, height: size, channels: 4, background: bg },
  })
    .composite([{ input: buf, gravity: "center" }])
    .png()
    .toFile(path.join(pngDir, out));
  console.log(`wrote ${out} (${size}px, bg ${typeof bg === 'string' ? bg : 'transparent'}, pad ${padPct})`);
}

fs.mkdirSync(pngDir, { recursive: true });

// favicon：透明底 + 墨色简化形（浏览器标签页深色/浅色都会自己处理）
for (const size of [16, 32, 48]) {
  await tile({ svg: markSmall, size, bg: { r: 0, g: 0, b: 0, alpha: 0 }, padPct: 0.06, out: `favicon-${size}.png` });
}
// apple-touch-icon：iOS 不显示透明，必须实底色；用纸色底 + 墨色标记
await tile({ svg: mark, size: 180, bg: PAPER, padPct: 0.18, out: "apple-touch-icon-180.png" });
// maskable：Android 会裁圆，安全区必须 ≥ 20%；深底 + 纸色标记
await tile({ svg: markPaper, size: 512, bg: VOID, padPct: 0.24, out: "maskable-512.png" });
// 站点深底上的独立标记（页头 / 文档配图）
await tile({ svg: markPaper, size: 512, bg: VOID, padPct: 0.14, out: "mark-on-void-512.png" });

// og 图：1200×630，深底 + 纸色标记 + 纸色 wordmark
{
  const markW = 220;
  const m = await sharp(Buffer.from(markPaper)).resize({ width: markW }).png().toBuffer();
  const text = `<svg xmlns="http://www.w3.org/2000/svg" width="760" height="160">
    <text x="0" y="106" font-family="'Plus Jakarta Sans', -apple-system, sans-serif"
      font-weight="600" font-size="112" letter-spacing="-3" fill="${PAPER}">sox.bot</text>
  </svg>`;
  const t = await sharp(Buffer.from(text)).resize({ width: 760 }).png().toBuffer();
  await sharp({ create: { width: 1200, height: 630, channels: 4, background: VOID } })
    .composite([
      { input: m, left: 96, top: 216 },
      { input: t, left: 400, top: 236 },

    ])
    .png()
    .toFile(path.join(pngDir, "og-1200x630.png"));
  console.log("wrote og-1200x630.png");
}
