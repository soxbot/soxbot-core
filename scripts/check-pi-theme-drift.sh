#!/usr/bin/env bash
# ============================================================================
# check-pi-theme-drift.sh —— 检查**本仓 vendor 的 pi 主题表**是否与**已安装的 pi**
#   的 dark.json / light.json 逐 token 一致。
#
# 为什么需要它：`crates/cli/src/pi_theme.rs` 把 pi 的 `dark.json`/`light.json`
#   （56 token + 8 vars × 2 张表）**机制性复制**进本仓，作为"配色方案 = pi"的唯一真源。
#   复制就有漂移风险：pi 改版（改色值 / 增删 token）后本仓不会自动跟上，且**无任何
#   信号**。本脚本是该风险的机械断言（fail-closed）。
#
# 判定口径：
#   · 逐 token 比对**解析别名后**的最终色值（`vars` 引用要展开——pi 的 JSON 与
#     本仓的表都允许存 `"violet"` 这种别名，语义等价 ⇒ 不得误报）
#   · token 名集合必须**相等**（缺 = 本仓落后；多 = 本仓乱加）
#   · `vars` 8 项也必须一致
#
# 环境：
#   · 未安装 pi（找不到 pi-tui/pi-coding-agent 的 theme 目录）⇒ 打印 SKIP 并 **exit 0**
#     （不制造假红；真机/CI 若有 pi 则真查）
#   · 可用 PI_THEME_DIR 直接指定主题目录（覆盖探测）
#
# 退出码：0 = 一致（或 SKIP）；1 = 有漂移；2 = 用法/环境错误
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
RS="$ROOT/crates/cli/src/pi_theme.rs"

[ -f "$RS" ] || {
  printf 'ERROR: 缺少 %q\n' "$RS" >&2
  exit 2
}

# ── 探测 pi 的主题目录 ──
THEME_DIR="${PI_THEME_DIR:-}"
if [ -z "$THEME_DIR" ]; then
  for cand in \
    "$HOME"/.pi/agent/install/releases/*/node_modules/@earendil-works/pi-coding-agent/dist/modes/interactive/theme \
    "$HOME"/.pi/agent/npm/node_modules/@earendil-works/pi-coding-agent/dist/modes/interactive/theme; do
    if [ -f "$cand/dark.json" ] && [ -f "$cand/light.json" ]; then
      THEME_DIR="$cand"
      break
    fi
  done
fi

if [ -z "$THEME_DIR" ] || [ ! -f "$THEME_DIR/dark.json" ]; then
  printf 'SKIP: 未找到已安装 pi 的主题目录（设 PI_THEME_DIR 可指定）——无法比对，非绿非红\n'
  exit 0
fi

python3 - "$THEME_DIR" "$RS" <<'PY'
import json, re, sys
theme_dir, rs_path = sys.argv[1], sys.argv[2]
src = open(rs_path, encoding='utf-8').read()

def block(name):
    m = re.search(r'const %s: \[\(&str, ?&str\); (\d+)\] = \[(.*?)\n\];' % name, src, re.S)
    if not m:
        sys.exit('ERROR: 在 %s 里找不到表 %s' % (rs_path, name))
    return dict(re.findall(r'\("([A-Za-z]+)",\s*"([^"]*)"\)', m.group(2)))

def load_json(name):
    return json.load(open('%s/%s' % (theme_dir, name), encoding='utf-8'))

bad = 0
for label, jname, vars_name, colors_name in [
    ('dark', 'dark.json', 'VARS_DARK', 'COLORS_DARK'),
    ('light', 'light.json', 'VARS_LIGHT', 'COLORS_LIGHT'),
]:
    pi = load_json(jname)
    vend_vars, vend_colors = block(vars_name), block(colors_name)
    # 两侧都展开别名后比对最终色值。
    vend = {k: vend_vars.get(v, v) for k, v in vend_colors.items()}
    exp = {k: pi['vars'].get(v, v) for k, v in pi['colors'].items()}
    missing = sorted(k for k in exp if k not in vend)
    extra = sorted(k for k in vend if k not in exp)
    diff = [(k, exp[k], vend[k]) for k in sorted(exp) if k in vend and exp[k] != vend[k]]
    vdiff = [(k, pi['vars'][k], vend_vars.get(k)) for k in pi['vars'] if vend_vars.get(k) != pi['vars'][k]]
    if missing or extra or diff or vdiff:
        bad = 1
        print('DRIFT: [%s] 与已安装 pi 不一致' % label)
        if missing:
            print('  缺 token（本仓落后）: %s' % missing)
        if extra:
            print('  多 token（本仓自行添加）: %s' % extra)
        for k, want, got in diff:
            print('  值不一致 %-22s pi=%s  本仓=%s' % (k, want, got))
        for k, want, got in vdiff:
            print('  vars 不一致 %-20s pi=%s  本仓=%s' % (k, want, got))
    else:
        print('OK: [%s] %d token + %d vars 逐位一致（%s）' % (label, len(exp), len(pi['vars']), jname))

if bad:
    print('→ 修法：同步 crates/cli/src/pi_theme.rs 的 VARS_/COLORS_ 表（别名也要跟着改）')
    sys.exit(1)
PY
rc=$?
exit $rc