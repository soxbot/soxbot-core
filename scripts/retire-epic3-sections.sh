#!/usr/bin/env bash
# ============================================================================
# retire-epic3-sections.sh —— Epic #3 正文的「锚点整行替换」退役工具（**幂等**）
#
# 依据：Issue #35 §2.3(a) 值表 + §4.4（先取最新正文 → 仅锚点整行替换 → 发布后校验发布产物）。
#
# 把下列 4 节**整体**替换为一行引用（指向唯一真源 docs/tasks/issue-3.md）：
#   ## 6. 任务拆分            → 引用 §3
#   ### 6.1 波次与子 Issue 映射 → 引用 §3
#   ### 6.2 需回写的文档（F16） → 引用 §10.1
#   ## 8. 评分与 Checklist     → 引用 §7 + §10.2
# 并修正正文中 4 处因退役而失去目标的「见 §8」→「见 docs/tasks/issue-3.md §7」。
#
# **幂等**：已退役的正文中不再存在上述 4 个锚点，且「见 §8」已改写 → 重复执行**不产生**
# 第二条引用行（AC-Y-11 第二半句；由 TC-Y-6 负例固化）。
#
# 用法：
#   scripts/retire-epic3-sections.sh --in BODY.md --out OUT.md
# （本工具**不改远端**；发布由调用方执行 `gh issue edit 3 --body-file OUT.md`）
# 退出码：0 成功；2 前置不满足。
#
# bash 兼容性：仅 bash 3.2 可用特性（awk 为 POSIX 用法）。
# ============================================================================
set -u -o pipefail

IN=""; OUT=""
while [ $# -gt 0 ]; do
  case "$1" in
    --in)  shift; IN="$1" ;;
    --out) shift; OUT="$1" ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) printf '未知参数: %s\n' "$1" >&2; exit 2 ;;
  esac
  shift
done
[ -n "$IN" ] && [ -f "$IN" ] || { printf '前置不满足：--in 文件不存在（%s）\n' "$IN" >&2; exit 2; }
[ -n "$OUT" ] || { printf '前置不满足：需 --out 输出路径\n' >&2; exit 2; }

awk '
BEGIN {
  ref6  = "> **任务台账（唯一真源）**：见 docs/tasks/issue-3.md §3（负责人 / 验收人 / 状态 / critical / 粒度例外）。";
  ref61 = "> **波次与子 Issue 创建策略**：见 docs/tasks/issue-3.md §3（含「每波开工时创建该波全部子 Issue」与「全部子 Issue 终态后 Epic 才可关闭」）。";
  ref62 = "> **需回写的文档（写作清单）**：见 docs/tasks/issue-3.md §10.1。";
  ref8  = "> **评分与 Checklist**：见 docs/tasks/issue-3.md §7（评分台账）与 §10.2（Checklist）。";
  skip = 0;
}
{
  line = $0;
  sub(/\r$/, "", line);            # 容错：去掉可能存在的 CR

  if (skip == 1) {
    if (line ~ /^#{2,3} /) { skip = 0 } else { next }
  }
  if (line == "## 6. 任务拆分")                  { print ref6;  skip = 1; next }
  if (line == "### 6.1 波次与子 Issue 映射")      { print ref61; skip = 1; next }
  if (line == "### 6.2 需回写的文档（F16）")      { print ref62; skip = 1; next }
  if (line == "## 8. 评分与 Checklist")           { print ref8;  skip = 1; next }

  gsub(/见 §8/, "见 docs/tasks/issue-3.md §7");   # 退役后失去目标的 4 处引用（幂等）
  print;
}
' "$IN" >"$OUT" || { printf '失败：awk 处理出错\n' >&2; exit 2; }

printf '已退役：%s → %s（4 节替换 + 「见 §8」改写）\n' "$IN" "$OUT"
