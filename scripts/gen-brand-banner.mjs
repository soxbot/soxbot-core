#!/usr/bin/env node
// sox.bot 启动 banner 的 logo 像素网格生成器（TUI 启动屏 logo 的唯一真相源）。
//
// 为什么要有生成器：banner 是 `docs/design/brand/logo-mark.svg` 几何（φ-S + 点）
// 的超采样结果。手改字符会让「点」消失或碗的内孔糊掉——而所有比例断言都看不到
// 这件事（品牌规范 §2.3 的教训：比例全绿 ≠ 看得见）。
//
// 用法：
//   node scripts/gen-brand-banner.mjs            # 写 crates/cli/src/tui_banner_art.rs
//   node scripts/gen-brand-banner.mjs --check    # 校验现有文件与几何一致（不改文件）
//
// 产物：22 行 × 22 列像素区号网格（每个数字 = 该像素属于哪一笔）：
//   0 空 · 1 上碗 · 2 45° 斜段 · 3 下碗 · 4 点
// Rust 侧把相邻两行像素压成 1 个半块字符（`▀`/`▄`/`█`），并按区号上色
// （配色与降级在 Rust 侧，随主题明暗变）。
import { readFileSync, writeFileSync } from "node:fs";
import { fileURLToPath } from "node:url";
import { dirname, join } from "node:path";

const HERE = dirname(fileURLToPath(import.meta.url));
const ROOT = join(HERE, "..");
const OUT = join(ROOT, "crates/cli/src/tui_banner_art.rs");
const TXT = join(ROOT, "crates/cli/src/tui_banner_art.txt");

// ── 几何：照 `logo-mark.svg` 的原始坐标（viewBox 0 0 585.4102 623.6068）──
const R1 = 161.8034; // 上碗半径
const R2 = 100; // 下碗半径
const T = 100; // 笔画宽
const C_UP_X = 211.8034;
const C_UP_Y = 211.8034; // 上碗圆心（上半圆）
const C_LO_X = 211.8034;
const C_LO_Y = 473.6068; // 下碗圆心（下半圆）
const DX1 = 50;
const DY1 = 211.8034; // 斜段起点
const DX2 = 311.8034;
const DY2 = 473.6068; // 斜段终点
const DOT_X = 535.4102;
const DOT_Y = 573.6068;
const DOT_R = 50;
const W = 585.4102;
const H = 623.6068;

function segDist(px, py, ax, ay, bx, by) {
  const dx = bx - ax;
  const dy = by - ay;
  const l2 = dx * dx + dy * dy;
  let s = ((px - ax) * dx + (py - ay) * dy) / l2;
  s = Math.max(0, Math.min(1, s));
  return Math.hypot(px - (ax + s * dx), py - (ay + s * dy));
}

// 像素落在哪一笔（0 空 / 1 上碗 / 2 斜段 / 3 下碗 / 4 点）
function regionAt(x, y) {
  if (Math.hypot(x - DOT_X, y - DOT_Y) <= DOT_R) return 4;
  if (y <= C_UP_Y && Math.abs(Math.hypot(x - C_UP_X, y - C_UP_Y) - R1) <= T / 2) return 1;
  if (y >= C_LO_Y && Math.abs(Math.hypot(x - C_LO_X, y - C_LO_Y) - R2) <= T / 2) return 3;
  if (segDist(x, y, DX1, DY1, DX2, DY2) <= T / 2) return 2;
  return 0;
}

const COLS = 22; // 像素列 = 字符列
const ROWS = 22; // 像素行（半块字符 ⇒ 11 字符行）
const SS = 4; // 每像素 4×4 超采样

function buildGrid() {
  const grid = [];
  for (let r = 0; r < ROWS; r++) {
    const row = [];
    for (let c = 0; c < COLS; c++) {
      const votes = [0, 0, 0, 0, 0];
      for (let sy = 0; sy < SS; sy++) {
        for (let sx = 0; sx < SS; sx++) {
          const gx = ((c + (sx + 0.5) / SS) / COLS) * W;
          const gy = ((r + (sy + 0.5) / SS) / ROWS) * H;
          votes[regionAt(gx, gy)]++;
        }
      }
      let best = 0;
      let bestN = votes[0];
      for (let k = 1; k < votes.length; k++) {
        if (votes[k] > bestN) {
          best = k;
          bestN = votes[k];
        }
      }
      row.push(bestN / (SS * SS) >= 0.5 ? best : 0);
    }
    grid.push(row);
  }
  return grid;
}

function emitRust(grid) {
  const rows = grid.map((r) => "    [" + r.join(", ") + "],").join("\n");
  return `// sox.bot 启动 banner 的 logo 像素网格 —— 由 scripts/gen-brand-banner.mjs 生成（勿手改）。
//
// 几何来源：docs/design/brand/logo-mark.svg（φ-S + 点）。每个数字 = 该像素属于哪一笔：
//   0 空 · 1 上碗 · 2 45° 斜段 · 3 下碗 · 4 点
// 22 行 × 22 列像素；Rust 侧把相邻两行压成一个半块字符（\`▀\`/\`▄\`/\`█\`）并按区号上色。

/// 22 行 × 22 列像素区号网格（半块字符 ⇒ 11 行字符 × 22 列）。
pub(crate) const BANNER_PIXELS: [[u8; 22]; 22] = [
${rows}
];
`;
}

const grid = buildGrid();
const want = emitRust(grid);
const wantTxt = grid.map((r) => r.join("")).join("\n") + "\n";

if (process.argv.includes("--check")) {
  let have;
  try {
    have = readFileSync(OUT, "utf8");
  } catch {
    console.error("BANNER CHECK FAIL：文件缺失：" + OUT);
    process.exit(1);
  }
  if (have !== want) {
    console.error("BANNER CHECK FAIL：现有字符画与品牌几何不一致（请重跑本脚本）");
    process.exit(1);
  }
  // 可见性断言（品牌规范 §2.3）：「点」必须出现；三笔都要有像素。
  const flat = grid.flat().join("");
  for (const [name, ch] of [["点", "4"], ["上碗", "1"], ["斜段", "2"], ["下碗", "3"]]) {
    if (!flat.includes(ch)) {
      console.error(`BANNER CHECK FAIL：「${name}」在字符画里不可见`);
      process.exit(1);
    }
  }
  console.log("BANNER CHECK OK：像素网格与品牌几何一致");
} else {
  writeFileSync(OUT, want);
  writeFileSync(TXT, wantTxt);
  console.log("已生成：" + OUT);
  // 人眼复核（按区号画一份纯字符草图）
  for (let r = 0; r + 1 < ROWS; r += 2) {
    let s = "";
    for (let c = 0; c < COLS; c++) {
      const t = grid[r][c] !== 0;
      const b = grid[r + 1][c] !== 0;
      s += t && b ? "█" : t ? "▀" : b ? "▄" : " ";
    }
    console.log("|" + s.replace(/\s+$/, "") + "|");
  }
}
