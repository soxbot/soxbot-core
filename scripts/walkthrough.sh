#!/usr/bin/env bash
# scripts/walkthrough.sh —— 一键真机走查（方案A 批次视觉验收底稿，业主人眼终审）。
#   三层走查：①渲染画廊（静态底稿，离线）②缺省 fullscreen 动态一轮 ③regular 动态一轮。
#   动态轮用 mock-provider.py canned 驱动真实 TUI 管道（零 token）；--real 才用真实 HOME。
#   隔离：默认临时 HOME（不碰真实 ~/.soxbot）；--keep 保留现场供事后查 session/logs。
# 用法：
#   scripts/walkthrough.sh                  # 画廊 → fullscreen 一轮（缺省）
#   scripts/walkthrough.sh --regular        # 画廊 → regular 一轮
#   scripts/walkthrough.sh --gallery-only   # 只看画廊（离线，不启 mock）
#   scripts/walkthrough.sh --tui-only       # 跳过画廊直接进 TUI
#   scripts/walkthrough.sh --color          # 画廊用真彩豁免档（--render-gallery --color）
#   scripts/walkthrough.sh --real           # 真实 provider（用真实 HOME，会烧 token）
#   scripts/walkthrough.sh --keep           # 结束后保留临时 HOME（打印路径）
#   scripts/walkthrough.sh --no-build       # 跳过 cargo build（二进制已最新时）
#   scripts/walkthrough.sh --help
set -u -o pipefail
ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BIN="${ROOT_DIR}/target/debug/soxbot"
MOCK="${ROOT_DIR}/tests/e2e/mock-provider.py"

MODE="fullscreen"; GALLERY=1; COLOR=""; REAL=0; KEEP=0; BUILD=1
while [ $# -gt 0 ]; do
  case "$1" in
    --regular) MODE="regular" ;;
    --gallery-only) MODE="none" ;;
    --tui-only) GALLERY=0 ;;
    --color) COLOR="--color" ;;
    --real) REAL=1 ;;
    --keep) KEEP=1 ;;
    --no-build) BUILD=0 ;;
    -h|--help) sed -n '2,16p' "${BASH_SOURCE[0]}"; exit 0 ;;
    *) printf '未知参数: %s（--help 看用法）\n' "$1"; exit 2 ;;
  esac
  shift
done

# ── 0. 构建 ──
if [ "$BUILD" = 1 ]; then
  printf '▸ cargo build ...\n'
  (cd "$ROOT_DIR" && cargo build --quiet) || exit 1
fi
[ -x "$BIN" ] || { printf '缺二进制 %s（先 cargo build）\n' "$BIN"; exit 2; }

# ── 1. 渲染画廊（静态底稿）──
if [ "$GALLERY" = 1 ]; then
  printf '\n\033[1m① 渲染画廊（静态底稿；翻页用空格/q）\033[0m\n'
  OUT="$(mktemp /tmp/soxbot-gallery-XXXXXX)"
  "$BIN" --render-gallery $COLOR > "$OUT" || exit 1
  NO_COLOR=1 "$BIN" --render-gallery > "${OUT}.nc" || exit 1
  if cmp -s "$OUT" "${OUT}.nc"; then
    printf '   [OK] 缺省档 ≡ NO_COLOR 逐字节（哨兵 %s 节 / %s 行）\n' \
      "$(grep -c '^=== GALLERY' "$OUT")" "$(wc -l < "$OUT" | tr -d ' ')"
  else
    printf '   [FAIL] 缺省档 ≠ NO_COLOR（降级断言红，勿据此走查）\n'
  fi
  if [ -t 1 ]; then ${PAGER:-less -R} "$OUT"; else cat "$OUT"; fi
fi
[ "$MODE" = "none" ] && exit 0

# ── 走查清单 ──
checklist() {
  cat <<'CHK'

走查清单（逐项打勾；异常记「按键序列 + 现象 + 模式」）:
  [ ] 多行输入: Ctrl+J 插入换行，敲 2-3 行（混中文）→ 各行同屏
  [ ] ↑/↓ 跨行: 光标跨逻辑行、列按字符数保持；短行落尾
  [ ] 边界回落: 顶行再↑ / 末行再↓ → 翻历史（不滚输入）
  [ ] 思考块头: 「思考 (Reasoning)」斜体灰无背景；Ctrl+T 折叠/展开
  [ ] 工具名高亮: 调用行首 token 紫色 accent（bash 连 $）；折行不断色
  [ ] 块间距: 块间恰好 1 空行；user 框边界无 3 连视觉空行
CHK
  if [ "$MODE" = "fullscreen" ]; then
    cat <<'CHK'
  [ ] 折叠即时生效: Ctrl+O 工具块折叠/展开（fullscreen 历史可重排）
  [ ] 退出转录: Ctrl+C 退出后主屏有完整转录 dump
CHK
  else
    cat <<'CHK'
  [ ] 原生 scrollback: 块定稿进终端滚回区（定稿不可重排 = D-14）
  [ ] 活动区: 底部每帧重绘不闪烁；「↑ N more」提示正常
CHK
  fi
  printf '\n'
}

# ── 2. 动态轮 ──
if [ "$REAL" = 1 ]; then
  checklist
  printf '\033[1m② 真实 provider 一轮（真实 HOME，会烧 token）— %s\033[0m\n' "$MODE"
  if [ "$MODE" = "regular" ]; then
    LC_ALL=zh_CN.UTF-8 "$BIN" --tui-mode regular
  else
    LC_ALL=zh_CN.UTF-8 "$BIN"
  fi
  exit 0
fi

TMP="$(mktemp -d /tmp/soxbot-walk-XXXXXX)"
MOCK_PID=""
cleanup() {
  [ -n "$MOCK_PID" ] && kill "$MOCK_PID" 2>/dev/null
  if [ "$KEEP" = 1 ]; then printf '\n[keep] 临时 HOME 保留: %s\n' "$TMP"; else rm -rf "$TMP"; fi
}
trap cleanup EXIT

PORT=$((21000 + RANDOM % 20000))
python3 "$MOCK" canned "$PORT" > "$TMP/mock.log" 2>&1 &
MOCK_PID=$!
for _ in $(seq 1 50); do
  grep -q READY "$TMP/mock.log" 2>/dev/null && break
  sleep 0.1
done
grep -q READY "$TMP/mock.log" || { printf 'mock 启动失败:\n'; cat "$TMP/mock.log"; exit 2; }

HOME_W="$TMP/home"
mkdir -p "$HOME_W/sessions" "$HOME_W/logs"
cat > "$HOME_W/config.json" <<CFG
{"schema_version":1,"defaultProvider":"mock","defaultModel":"m1","defaultThinkingLevel":"off","sessionDir":"$HOME_W/sessions","approval":{"mode":"ask"},"concurrency":{"max_concurrent_runs":1,"per_session_max":1,"queue_policy":"fifo"},"logging":{"level":"info","dir":"$HOME_W/logs"}}
CFG
cat > "$HOME_W/models.json" <<MODELS
{"providers":{"mock":{"api":"openai-completions","baseUrl":"http://127.0.0.1:$PORT","models":{"m1":{"reasoning":false,"contextWindow":32768,"maxTokens":4096}}}}}
MODELS

checklist
printf '\033[1m② %s 动态一轮（mock canned，隔离 HOME=%s）\033[0m\n' "$MODE" "$HOME_W"
if [ "$MODE" = "regular" ]; then
  SOXBOT_HOME="$HOME_W" LC_ALL=zh_CN.UTF-8 "$BIN" --tui-mode regular
else
  SOXBOT_HOME="$HOME_W" LC_ALL=zh_CN.UTF-8 "$BIN"
fi
printf '\n[done] 会话转录: %s/sessions\n' "$HOME_W"
