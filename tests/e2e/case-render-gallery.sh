#!/usr/bin/env bash
# e2e 用例：渲染画廊（--render-gallery，业主 2026-10-28：每种段落真实渲染一遍供人眼验证）。
#   断言面（画廊是纯 stdout 直出，无需 PTY/备用屏）：
#     A1 结构：18 个分节头 `=== GALLERY nn/18: <id> ===`，序号连续、id 互异；
#     A2 各节锚点（与 render_gallery 单测同源哨兵）：markdown 全结构 / 思考头行 /
#        折叠标签 / user badge / bash keep-tail / diff / patch 计数 / git 尾注 /
#        invalid arg / MCP 五态 / 执行中读数 / 错误正文可见 / 展开态无提示；
#     A3 降级红线：默认输出与 NO_COLOR=1 输出逐字节一致；且默认输出无真彩前景
#        `38;2;`、无背景 `48;`（结构斜体 \x1b[3m 豁免——与生产 NO_COLOR 行为一致）；
#     A4 --color 豁免档：真彩前景与背景必须出现（测试模式豁免，业主拍板）；
#     A5 宽度纪律：所有行可见列宽 ≤ 82（宽 80 + 分节头容差；宽字符按 2 列；
#        ESC/OSC 序列剥除后计列——与生产 wrap_ansi 的可见宽同口径）。
#   可重复、幂等、零依赖（python3 标准库；无 mock/无网络——纯直出）。
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"

fails=0
assert() { # assert <描述> <条件结果(0/1)>
  if [ "$2" -eq 0 ]; then
    printf '  ok: %s\n' "$1"
  else
    printf '  FAIL: %s\n' "$1"
    fails=$((fails + 1))
  fi
}

[ -x "${BIN}" ] || { printf 'gallery: 二进制缺失（先 cargo build）\n'; exit 2; }

TMPDIR_G="$(mktemp -d /tmp/soxbot-gallery-XXXX)"
cleanup() { rm -rf "${TMPDIR_G}"; }
trap cleanup EXIT

# ── 采集三档 ──
"${BIN}" --render-gallery > "${TMPDIR_G}/default.txt" 2>"${TMPDIR_G}/err1" || { printf 'gallery: 默认档退出码非 0\n'; exit 2; }
NO_COLOR=1 "${BIN}" --render-gallery > "${TMPDIR_G}/nocolor.txt" 2>/dev/null
"${BIN}" --render-gallery --color > "${TMPDIR_G}/color.txt" 2>/dev/null

# ── A1 结构：18 节、序号连续、id 互异 ──
N_HEAD=$(grep -c '^=== GALLERY [0-9][0-9]/18: [a-z_-]* ===$' "${TMPDIR_G}/default.txt")
assert "18 个分节头（实测 ${N_HEAD}）" "$([ "${N_HEAD}" -eq 18 ] && echo 0 || echo 1)"
SEQ_OK=$(python3 - "$TMPDIR_G/default.txt" <<'PY'
import re, sys
lines = [l for l in open(sys.argv[1]) if l.startswith('=== GALLERY')]
ns = [int(m.group(1)) for l in lines if (m := re.match(r'=== GALLERY (\d+)/18', l))]
ids = [l.split(': ')[1].rstrip('=\n ') for l in lines]
print(0 if ns == list(range(1, 19)) and len(set(ids)) == 18 else 1)
PY
)
assert "序号连续 1..18 且 id 互异" "${SEQ_OK}"

# ── A2 各节锚点 ──
sec() { sed -n "/=== GALLERY [0-9][0-9]\/18: $1 ===/,/^=== GALLERY/p" "${TMPDIR_G}/default.txt" | sed '$d'; }
assert "G1 markdown 全结构（表格/围栏/引用/链接）" "$(sec text-markdown-full | grep -q 'GALLERY-TBL' && sec text-markdown-full | grep -q 'GALLERY-FENCE' && sec text-markdown-full | grep -q 'GALLERY-QUOTE' && sec text-markdown-full | grep -q 'GALLERY-LINK' && echo 0 || echo 1)"
assert "G3 思考块头行 ×2（业主诉求②）" "$(sec thinking-visible | grep -c '思考 (Reasoning)' | grep -q '^2$' && echo 0 || echo 1)"
assert "G4 折叠标签两态 + 正文不显" "$(sec thinking-hidden-labels | grep -q '思考 (1.2s)' && ! sec thinking-hidden-labels | grep -q '折叠档正文' && echo 0 || echo 1)"
assert "G5 user badge（降级唯一块信号）" "$(sec user-block | grep -q '❯' && echo 0 || echo 1)"
assert "G6 bash keep-tail（earlier 提示）" "$(sec tool-bash | grep -q 'earlier lines, ctrl+o to expand' && echo 0 || echo 1)"
assert "G9/G10 diff 面（-旧/+新、fs_patch 计数）" "$(sec tool-fs_edit | grep -q -- '-GALLERY-OLD' && sec tool-fs_patch | grep -q 'fs_patch 2 处' && echo 0 || echo 1)"
assert "G14 grep 折叠截断（more lines 提示）" "$(sec tool-search_grep | grep -q 'more lines, ctrl+o to expand' && echo 0 || echo 1)"
assert "G15 git 路径尾注" "$(sec tool-git | grep -q 'git log --oneline (docs)' && echo 0 || echo 1)"
assert "G17 invalid arg 字面 + MCP 五态" "$(sec tool-generic-mcp | grep -q '\[invalid arg\]' && sec tool-generic-mcp | grep -q 'mcp_noargs' && sec tool-generic-mcp | grep -q 'args=\[' && echo 0 || echo 1)"
assert "G18 执行中读数 + 错误正文可见" "$(sec tool-state-matrix | grep -q '已运行 1m 5s' && sec tool-state-matrix | grep -q 'GALLERY-ERR' && echo 0 || echo 1)"
assert "G18 展开态：全量可见且无溢出提示" "$(sec tool-state-matrix | grep -q 'GALLERY-MATRIX-19' && ! sec tool-state-matrix | grep -q 'more lines' && echo 0 || echo 1)"

# ── A3 降级红线 ──
if cmp -s "${TMPDIR_G}/default.txt" "${TMPDIR_G}/nocolor.txt"; then
  assert "默认档 ≡ NO_COLOR 档（逐字节）" 0
else
  assert "默认档 ≡ NO_COLOR 档（逐字节）" 1
fi
TC_BG=$(grep -c '38;2;\|48;' "${TMPDIR_G}/default.txt")
assert "默认档零真彩前景/背景码（实测 ${TC_BG} 行）" "$([ "${TC_BG}" -eq 0 ] && echo 0 || echo 1)"

# ── A4 --color 豁免档 ──
assert "--color 档真彩前景出现" "$(grep -q '38;2;' "${TMPDIR_G}/color.txt" && echo 0 || echo 1)"
assert "--color 档背景色出现" "$(grep -q '48;' "${TMPDIR_G}/color.txt" && echo 0 || echo 1)"

# ── A5 宽度纪律（宽字符按 2 列；每行 ≤ 82 = 80 + 分节头容差）──
W_OVER=$(python3 - "$TMPDIR_G/default.txt" <<'PY'
import re, sys, unicodedata
over = 0
for l in open(sys.argv[1]):
    l = l.rstrip('\n')
    l = re.sub(r'\x1b\][^\x07]*\x07', '', l)    # OSC：不计列
    l = re.sub(r'\x1b\[[0-9;]*[A-Za-z]', '', l)  # CSI（SGR/ED/EL/CUP 等）：不计列
    w = sum(2 if unicodedata.east_asian_width(c) in 'WF' else 1 for c in l)
    if w > 82:
        over += 1
print(over)
PY
)
assert "无超宽行（实测 ${W_OVER} 行 >82 列）" "$([ "${W_OVER}" -eq 0 ] && echo 0 || echo 1)"

printf '[e2e] case-render-gallery.sh: fails=%s\n' "${fails}"
[ "${fails}" -eq 0 ]
