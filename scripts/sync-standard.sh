#!/usr/bin/env bash
# ============================================================================
# sync-standard.sh —— 由仓库真源**单向**生成全局标准副本（仓库 → 全局）。
#
# 安全与正确性保证（#8 的 S6/S7 findings + #14 的 A2/A3/Z9 已并入）：
#   · 映射路径校验：拒绝**绝对路径**、任何 **".." 分量**、含 **TAB/换行**的值
#     （防 `dst=../x` 写穿全局目录，防第三列 TAB 吸收逃逸）——S7/B1(blocker)
#   · **两遍式**：先全量校验、再统一备份+拷贝+写清单；任一条目非法即**在写盘前**退出
#     ——S7/M2
#   · 备份目录含 `$$`，同秒多次同步不再互相覆盖；`.standard-version` 一并备份 —— S7/m1
#   · 拒绝**符号链接**真源（清单哈希会与实际拷贝内容不符）—— S7/m2
#   · 溯源写入 $AGENT_DIR/.standard-version：repo_head + 各文件**提交对象**
#     (HEAD:<path>) 的 sha256 + allow_dirty —— S6/F3
#   · 映射**末行无换行**也必须被处理（`read ... || [ -n "$src" ]`）—— S7/M1
#
# #14 新增：
#   · **A2 `--uninstall`**：只删 manifest 内文件（+ `.standard-version`），
#     manifest 外文件**逐一未动**；**未安装态幂等退出 0**；删除后清理空目录
#   · **A3 冲突拒绝**：目标文件存在、**不在上一版 manifest**、且与源不同 →
#     **拒绝（非 0）且不覆盖**（所有权判据 = 上一版 manifest 登记，业主裁定 3(a)）
#   · **Z9 差集清理**：上一版 manifest 有、本版映射无的文件 → **删除**（默认）
#     或 `--list-orphans` 仅列出并以非 0 退出；**差集清理在"无变更早退"之前执行**
#   · **B7**：去项目化替换清单见 scripts/standard-replacements.txt
#
# 用法: sync-standard.sh [--dry-run] [--allow-dirty] [--uninstall] [--list-orphans] [--allow-global-write] [--allow-untracked-sources]
#
# fail-closed：映射表缺失/无有效条目/条目非法/真源缺失/真源不在 HEAD（除非显式
#              --allow-untracked-sources）/真源为符号链接/真源有未提交改动（默认）/
#              存在外来同名文件（A3）→ 非零退出
#
# --allow-untracked-sources（本仓开源化后新增）：`docs/agents/**` 与 `.pi/agents/**`
#   已在开源化提交里被移出 Git 跟踪（.gitignore:22/61）⇒ 15 条映射中有 14 条真源不在
#   HEAD 中 ⇒ 默认口径下整个同步永久 fail-closed，只能手工 cp（无溯源、无备份、无差集清理）。
#   开启本旗标后：真源在 HEAD 中 ⇒ 清单哈希仍取 `HEAD:<src>` 提交对象（与默认口径一致）；
#   真源不在 HEAD 中 ⇒ 取工作树内容哈希，并在清单该行第 4 列标记 `worktree`，
#   同时在清单头部记 `untracked_source_files=N`，让「哪几条不可溯源」显式可见。
#   默认（不带本旗标）行为**逐字节不变**，仍拒绝未跟踪真源（负例 TC-8-7 即测此默认）。
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -euo pipefail

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
AGENT_DIR="${PI_AGENT_DIR:-$HOME/.pi/agent}"
MAP="${STANDARD_MAP:-$ROOT/scripts/standard-map.txt}"
MANIFEST="$AGENT_DIR/.standard-version"

DRY=0
ALLOW_DIRTY=0
UNINSTALL=0
LIST_ORPHANS=0
ALLOW_UNTRACKED=0
for arg in "$@"; do
  case "$arg" in
  --dry-run) DRY=1 ;;
  --allow-dirty) ALLOW_DIRTY=1 ;;
  --uninstall) UNINSTALL=1 ;;
  --list-orphans) LIST_ORPHANS=1 ;;
  --allow-untracked-sources) ALLOW_UNTRACKED=1 ;;
  *)
    if [ "${arg}" = "--allow-global-write" ]; then continue; fi
    printf '用法: %s [--dry-run] [--allow-dirty] [--uninstall] [--list-orphans] [--allow-global-write] [--allow-untracked-sources]\n' "$0" >&2
    exit 2
    ;;
  esac
done

[ -d "$AGENT_DIR" ] || {
  printf 'ERROR: 全局目录不存在 %q\n' "$AGENT_DIR" >&2
  exit 1
}

TAB=$'\t'

# 映射值安全校验：不可逃逸 $AGENT_DIR / $ROOT
check_rel() { # $1=值 $2=字段名 $3=报错附注
  local v="$1" field="$2" note="$3"
  if [ -z "$v" ]; then
    printf 'ERROR: 映射 %s 为空（%s）\n' "$field" "$note" >&2
    return 1
  fi
  case "$v" in
  /*)
    printf 'ERROR: 映射 %s 不得为绝对路径: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  case "$v" in
  .. | ../* | */../* | */..)
    printf 'ERROR: 映射 %s 不得含 ".." 分量（路径穿越）: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  case "$v" in
  *"$TAB"* | *'
'*)
    printf 'ERROR: 映射 %s 含 TAB/换行（多余列或非法字符）: %q（%s）\n' "$field" "$v" "$note" >&2
    return 1
    ;;
  esac
  return 0
}

# 物理路径断言（F-2）：目标**父目录**解析（pwd -P）后必须仍在 AGENT_DIR 物理路径内
phys_agent() { (cd "$AGENT_DIR" 2>/dev/null && pwd -P); }
nlink() { # $1=文件 → 打印硬链接数（**单值整数**；macOS 用 -f %l，GNU 用 -c %h）
  # #17 F-1：**逐分支捕获**。GNU 的 `stat -f %l` 会**先向 stdout 打印文件系统状态块**再以非零退出；
  # 若写成 `stat -f %l … || stat -c %h …`，状态块会与回退输出**拼成多行**，令
  # `[ "$(nlink)" -gt 1 ]` 报 'integer expression expected'，并使硬链接守卫**静默失效（fail-open）**。
  local v
  v="$(stat -f %l "$1" 2>/dev/null)" || v="$(stat -c %h "$1" 2>/dev/null)" || v=1
  printf '%s\n' "$v"
}
assert_inside_agent() { # $1=绝对目标路径（其父目录须已存在）
  local p="$1" pa pd
  pa="$(phys_agent)" || {
    printf 'ERROR: AGENT_DIR 不可解析: %q\n' "$AGENT_DIR" >&2
    return 1
  }
  pd="$(cd "$(dirname "$p")" 2>/dev/null && pwd -P)" || {
    printf 'ERROR: 目标父目录不可解析: %q\n' "$(dirname "$p")" >&2
    return 1
  }
  case "$pd" in
  "$pa" | "$pa"/*) return 0 ;;
  esac
  printf 'ERROR: 目标父目录物理位置越出 AGENT_DIR（符号链接逃逸）: %q → %q\n' "$p" "$pd" >&2
  return 1
}

# F-2-a：mkdir -p **之前**断言「最近的已存在祖先」仍在 AGENT_DIR 内，
# 否则 mkdir 会先在 AGENT_DIR 外造出目录（外部残留空目录）。
assert_ancestor_inside() { # $1=目标绝对路径（其祖先可能尚未创建）
  local d pa pd
  pa="$(phys_agent)" || return 1
  d="$(dirname "$1")"
  while [ ! -d "$d" ] && [ "$d" != "/" ] && [ "$d" != "." ]; do
    d="$(dirname "$d")"
  done
  [ -d "$d" ] || return 1
  pd="$(cd "$d" 2>/dev/null && pwd -P)" || return 1
  case "$pd" in
  "$pa" | "$pa"/*) return 0 ;;
  esac
  printf 'ERROR: 最近的已存在祖先目录越出 AGENT_DIR（符号链接逃逸）: %q → %q\n' "$1" "$pd" >&2
  return 1
}
# 删除文件（若在 AGENT_DIR 内），并清理因此变空的目录（止于 AGENT_DIR）
rm_owned() { # $1=绝对路径
  local f="$1" d
  [ -f "$f" ] || return 0
  assert_inside_agent "$f" || return 1
  rm -f "$f"
  d="$(dirname "$f")"
  while [ "$d" != "$AGENT_DIR" ] && [ -d "$d" ]; do
    rmdir "$d" 2>/dev/null || break
    d="$(dirname "$d")"
  done
}

# 读上一版 manifest（文件列）→ 逐行输出 dst；无 manifest 则空
manifest_dsts() {
  [ -f "$MANIFEST" ] || return 0
  awk -F'\t' '$1=="file" && $2!=""{print $2}' "$MANIFEST"
}

# --------------------------------------------------------------------- A2 卸载
if [ "$UNINSTALL" -eq 1 ]; then
  if [ ! -f "$MANIFEST" ]; then
    printf '未安装（无 manifest）→ 幂等退出 0\n'
    exit 0
  fi
  n=0
  while IFS= read -r dst; do
    [ -z "$dst" ] && continue
    # F-1：manifest 条目与映射同口径守卫；非法即 fail-closed（不得静默跳过）
    check_rel "$dst" 'manifest dst' 'manifest 条目（uninstall）' || exit 1
    if [ "$DRY" -eq 1 ]; then
      printf '  - %s\n' "$dst"
    else
      rm_owned "$AGENT_DIR/$dst"
      printf '  - %s\n' "$dst"
    fi
    n=$((n + 1))
  done <<EOF
$(manifest_dsts)
EOF
  if [ "$DRY" -eq 1 ]; then
    printf '[dry-run] 待卸载 %s 个文件（含 .standard-version）；未写盘\n' "$n"
    exit 0
  fi
  rm -f "$MANIFEST"
  printf '已卸载 %s 个文件（manifest 外文件未动）\n' "$n"
  exit 0
fi

[ -f "$MAP" ] || {
  printf 'ERROR: 缺少映射表 %q\n' "$MAP" >&2
  exit 1
}

SEEN="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
TODO="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
CHANGED="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
trap 'rm -f "$TODO" "$CHANGED"' EXIT

# ---------------------------------------------------------------- 第一遍：全量校验
total=0
while IFS="$TAB" read -r src dst || [ -n "${src:-}" ]; do
  src="${src%$'\r'}"
  dst="${dst:-}"
  dst="${dst%$'\r'}"
  if [ -z "$src" ]; then continue; fi
  case "$src" in \#*) continue ;; esac
  check_rel "$src" 'src' "行: $src" || exit 1
  check_rel "$dst" 'dst' "行: $src" || exit 1
  S="$ROOT/$src"
  [ -f "$S" ] || {
    printf 'ERROR: 真源缺失 %q\n' "$src" >&2
    exit 1
  }
  git -C "$ROOT" cat-file -e "HEAD:$src" 2>/dev/null || {
    if [ "$ALLOW_UNTRACKED" -eq 0 ]; then
      printf 'ERROR: 真源不在 HEAD 中（git 无法判定：非 git 上下文，或未提交/未跟踪）→ 生成物无法溯源: %q\n' "$src" >&2
      exit 1
    fi
    # 显式豁免：真源不在 HEAD，但仍要过**工作树**侧的符号链接检查（下方 if [ -L "$S" ]），
    # 且清单里该行会标 `worktree`（不可溯源，见头部 untracked_source_files）。
  }
  mode="$(git -C "$ROOT" ls-files -s -- "$src" | awk '{print $1}')"
  if [ "$mode" = "120000" ]; then
    printf 'ERROR: 真源是符号链接 → 清单哈希与实际内容不符，拒绝同步: %q\n' "$src" >&2
    exit 1
  fi
  if [ -L "$S" ]; then
    printf 'ERROR: 真源在工作树中是符号链接 → 拒绝同步（清单哈希会与落盘内容不符）: %q\n' "$src" >&2
    exit 1
  fi
  if grep -qxF "$dst" "$SEEN"; then
    printf 'ERROR: 映射表存在重复 dst（last-wins 会掩盖映射错误）: %q\n' "$dst" >&2
    exit 1
  fi
  printf '%s\n' "$dst" >>"$SEEN"
  total=$((total + 1))
  printf '%s\t%s\n' "$src" "$dst" >>"$TODO"
done <"$MAP"

[ "$total" -gt 0 ] || {
  printf 'ERROR: 映射表无有效条目 → fail-closed\n' >&2
  exit 1
}

# ------------------------------------------- 第二遍：A3 外来文件检查 + 变更判定
changed=0
dirty_seen=0
while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  # #17 F-5：目标被**外来目录**占位时 `[ -f ]`/`[ -L ]` 皆为假而静默放过，
  # 最终 `mv -f tmp D` 会把临时文件**移进目录内**并 rc=0 谎报成功。故在写盘前 fail-closed。
  if [ -d "$D" ]; then
    printf 'ERROR: 目标路径已存在且为目录（外来目录占位）→ 拒绝覆盖: %q\n' "$dst" >&2
    exit 1
  fi
  if ! git -C "$ROOT" diff --quiet HEAD -- "$src" 2>/dev/null; then
    if [ "$ALLOW_DIRTY" -eq 0 ]; then
      printf 'ERROR: 真源有未提交改动 → 生成物无提交级溯源: %q（确需时用 --allow-dirty）\n' "$src" >&2
      exit 1
    fi
    dirty_seen=1
  fi
  # A3：目标存在、不在上一版 manifest（非本机制所有）、内容又不同于源 → 拒绝且不覆盖
  if [ -f "$D" ] && ! cmp -s "$S" "$D"; then
    if ! manifest_dsts | grep -qxF "$dst"; then
      printf 'ERROR: 目标已存在且非本机制所装（外来文件）→ 拒绝覆盖: %q\n' "$dst" >&2
      printf '  处置建议：人工确认后删除/改名该文件，或先将其登记进 manifest。\n' >&2
      exit 1
    fi
  fi
  if [ -f "$D" ] && cmp -s "$S" "$D"; then continue; fi
  changed=$((changed + 1))
  printf '%s\t%s\n' "$src" "$dst" >>"$CHANGED"
done <"$TODO"

# ------------------------------------------------------------- Z9：差集（孤儿）
ORPHANS="$(mktemp)" || {
  printf 'ERROR: mktemp 失败\n' >&2
  exit 1
}
trap 'rm -f "$TODO" "$CHANGED" "$ORPHANS" "$SEEN"' EXIT
n_orphans=0
while IFS= read -r dst; do
  [ -z "$dst" ] && continue
  check_rel "$dst" 'manifest dst' 'manifest 条目（Z9 差集）' || exit 1
  if ! awk -F'\t' -v d="$dst" '$2==d{found=1} END{exit !found}' "$TODO"; then
    printf '%s\n' "$dst" >>"$ORPHANS"
    n_orphans=$((n_orphans + 1))
  fi
done <<EOF
$(manifest_dsts)
EOF

# #17 F-4：`--list-orphans` 是**纯查询模式**——只列出差集，**不删除、不写盘**，且
# **任何情况下都必须在写盘阶段之前退出**（旧实现在"无差集"时会继续同步并写 14 个文件）。
if [ "$LIST_ORPHANS" -eq 1 ]; then
  printf 'Z9 差集（上一版 manifest 有、本版映射无）共 %s 个：\n' "$n_orphans"
  while IFS= read -r dst; do [ -n "$dst" ] && printf '  ? %s\n' "$dst"; done <"$ORPHANS"
  if [ "$n_orphans" -gt 0 ]; then
    printf 'ERROR: 存在待清理差集文件（--list-orphans 仅列出：不删除、不写盘）\n' >&2
    exit 1
  fi
  printf '无差集文件（--list-orphans 仅列出：不删除、不写盘）\n'
  exit 0
fi

# ---------------------------------------------------------------- 报告 / 提前退出
manifest_missing=0
[ -f "$MANIFEST" ] || manifest_missing=1
if [ "$changed" -eq 0 ] && [ "$n_orphans" -eq 0 ] && [ "$manifest_missing" -eq 0 ]; then
  printf '无变更（全局标准已与真源一致，共 %s 个文件）\n' "$total"
  exit 0
fi

if [ "$DRY" -eq 1 ]; then
  while IFS="$TAB" read -r src dst; do
    if [ -n "$src" ]; then printf '  ~ %s\n' "$dst"; fi
  done <"$CHANGED"
  while IFS= read -r dst; do
    if [ -n "$dst" ]; then printf '  - %s（Z9 差集）\n' "$dst"; fi
  done <"$ORPHANS"
  printf '[dry-run] 待变更 %s 个、待清理差集 %s 个（共 %s 个映射条目）；未写盘\n' "$changed" "$n_orphans" "$total"
  exit 0
fi

# ---------------------------------------------------------------- 危险上下文守卫（Issue #57）
# 语境：`AGENT_DIR` 的默认目标是**真实全局标准目录**（`$HOME/.pi/agent`，所有项目共用）；
# 在**链接工作区**（`git worktree`/submodule：`.git` 是**文件**，或 `--git-dir` ≠ `--git-common-dir`）
# 内运行的脚本副本极易**丢失 `PI_AGENT_DIR`**（#54 的 S7 实测事故）⇒ 在**任何写盘动作之前** fail-closed。
# 判据：① `PI_AGENT_DIR` 未设置/空串（判定用 `[ -z "${PI_AGENT_DIR:-}" ]`；**不用** `[ -v ]`——
#        bash 3.2 无此一元运算符；空串经 `${VAR:-}` 回落真实目录 ⇒ 视同**未设置**）；
#        ② 目标 = 真实全局目录（即 `${HOME}/.pi/agent`）；③ 处于链接工作区 / 非 git 上下文（无法判定）。
# 旁路（**显式声明意图**；S7 F-3 收紧）：环境变量**必须恰为 `1`**（`=1`；`no`/`false`/`0` 等**不**放行），或命令行 `--allow-global-write`。
# 用例：`scripts/negative-tests.sh` 的 TC-W-1（**TN-4 待补，本 Issue #57**）。
allow_global_write=0
if [ "${SYNC_ALLOW_GLOBAL_WRITE:-}" = "1" ]; then
  allow_global_write=1
fi
# 命令行旁路**就地**扫描：刻意不加进文件头部的参数解析循环（避免无谓行号漂移 → 威胁矩阵 §1 基准）
for _guard_arg in "$@"; do
  case "${_guard_arg}" in
  --allow-global-write) allow_global_write=1 ;;
  esac
done
guard_real_dir="${HOME:-}/.pi/agent"
guard_target="${AGENT_DIR}"
case "${guard_target}" in
*/) guard_target="${guard_target%/}" ;;
esac
if [ "${allow_global_write}" -eq 0 ] && [ "${guard_target}" = "${guard_real_dir}" ] &&
  { [ -z "${PI_AGENT_DIR:-}" ] || [ "${PI_AGENT_DIR:-}" = "${guard_real_dir}" ]; }; then
  guard_git_dir="$(git -C "${ROOT}" rev-parse --git-dir 2>/dev/null)" || guard_git_dir=""
  guard_common_dir="$(git -C "${ROOT}" rev-parse --git-common-dir 2>/dev/null)" || guard_common_dir=""
  guard_ctx=""
  if [ -z "${guard_git_dir}" ]; then
    guard_ctx="非 git 上下文（git rev-parse 失败 → 无法判定是否 git worktree；无法判定 ⇒ fail-closed）"
  elif [ -f "${ROOT}/.git" ] || [ "${guard_git_dir}" != "${guard_common_dir}" ]; then
    guard_ctx="链接工作区（git worktree / submodule：.git 是文件，或 git-dir ≠ git-common-dir）"
  fi
  if [ -n "${guard_ctx}" ]; then
    printf 'ERROR: 危险上下文（%s）——拒绝写入全局标准目录；请先隔离。\n' "${guard_ctx}" >&2
    printf '  目标目录   : %s\n' "${AGENT_DIR}" >&2
    printf '  判据       : PI_AGENT_DIR 未设置（或为空串）⇒ 目标回落真实全局目录 %s\n' "${guard_real_dir}" >&2
    printf '  隔离指引   : PI_AGENT_DIR="%s" bash %s   （或 HOME="%s" bash %s）\n' "\$(mktemp -d)" "$0" "\$(mktemp -d)" "$0" >&2
    printf '  确需写全局 : 显式旁路 SYNC_ALLOW_GLOBAL_WRITE=1（或 --allow-global-write）——请先确认意图\n' >&2
    exit 1
  fi
fi

# ---------------------------------------------------------------- 备份（先全部备份）
# Issue #23：`backup_used` 记录**本次是否真的产生了备份**。
# 只有**确有内容**时才在清单里记 `backup_dir`；否则记**空值**并注明「本次无需备份」——
# 避免记录一个**从未创建**的目录（否则 §5 的回滚指引会指向悬空路径，Q9 同类失实）。
ts="$(date +%Y%m%d-%H%M%S)"
backup="$AGENT_DIR/.standard-backup-$ts-$$"
backup_used=0
while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  D="$AGENT_DIR/$dst"
  if [ -f "$D" ]; then
    mkdir -p "$backup/$(dirname "$dst")"
    cp "$D" "$backup/$dst"
    backup_used=1
  fi
done <"$CHANGED"
while IFS= read -r dst; do
  if [ -z "$dst" ]; then continue; fi
  check_rel "$dst" 'manifest dst' 'manifest 条目（备份·孤儿）' || exit 1
  D="$AGENT_DIR/$dst"
  if [ -f "$D" ]; then
    assert_inside_agent "$D" || exit 1
    mkdir -p "$backup/$(dirname "$dst")"
    cp "$D" "$backup/$dst"
    backup_used=1
  fi
done <"$ORPHANS"
if [ -f "$MANIFEST" ]; then
  mkdir -p "$backup"
  cp "$MANIFEST" "$backup/.standard-version"
  backup_used=1
fi

# ---------------------------------------------------------------- Z9 清理 + 拷贝
while IFS= read -r dst; do
  if [ -z "$dst" ]; then continue; fi
  check_rel "$dst" 'manifest dst' 'manifest 条目（Z9 清理）' || exit 1
  rm_owned "$AGENT_DIR/$dst" || exit 1
  printf '  - %s（Z9 差集已清理）\n' "$dst"
done <"$ORPHANS"

while IFS="$TAB" read -r src dst; do
  if [ -z "$src" ]; then continue; fi
  S="$ROOT/$src"
  D="$AGENT_DIR/$dst"
  if [ -L "$D" ]; then
    printf 'ERROR: 目标已存在且为符号链接（可能被替换）→ 拒绝覆盖: %q\n' "$dst" >&2
    exit 1
  fi
  if [ -d "$D" ]; then # #17 F-5：写入前复检（收窄 TOCTOU）
    printf 'ERROR: 目标已存在且为目录（写入前复检）→ 拒绝覆盖: %q\n' "$dst" >&2
    exit 1
  fi
  if [ -f "$D" ] && [ "$(nlink "$D")" -gt 1 ]; then
    printf 'ERROR: 目标已存在且为硬链接（链接数 %s）→ 拒绝覆盖（防写穿共享 inode）: %q\n' "$(nlink "$D")" "$dst" >&2
    exit 1
  fi
  assert_ancestor_inside "$D" || exit 1
  mkdir -p "$(dirname "$D")"
  assert_inside_agent "$D" || exit 1
  # 写入改用 **临时文件 + rename**：rename 只替换目录项、不写穿 inode，
  # 因此即使目标在断言与写入之间被换成链接，也不会损坏外部文件（收窄 TOCTOU），
  # 且单个文件写入变为原子（不再有"部分写入"的中间态）。
  # #17 F-8：临时名改用 `mktemp`（O_EXCL 唯一名、不可预测），不再用可预测的 PID 拼接名。
  tmp="$(mktemp "$(dirname "$D")/.sync-tmp.XXXXXXXX")" || {
    printf 'ERROR: 无法创建临时文件（mktemp）: %q\n' "$(dirname "$D")" >&2
    exit 1
  }
  if ! cp "$S" "$tmp"; then
    printf 'ERROR: 写入临时文件失败: %q\n' "$tmp" >&2
    rm -f "$tmp"
    exit 1
  fi
  mv -f "$tmp" "$D"
  printf '  ~ %s\n' "$dst"
done <"$CHANGED"

# ---------------------------------------------------------------- 溯源清单
{
  printf '# 由 scripts/sync-standard.sh 生成，供溯源；勿手工编辑。\n'
  printf 'repo_head=%s\n' "$(git -C "$ROOT" rev-parse HEAD)"
  printf 'synced_at=%s\n' "$(date -u +%Y-%m-%dT%H:%M:%SZ)"
  if [ "$backup_used" -eq 1 ]; then
    printf 'backup_dir=%s\n' "$backup"
  else
    # 本次无任何文件被覆盖 → **不记路径**（记空值）并显式说明，避免回滚指引悬空
    printf 'backup_dir=\n'
    printf 'backup_note=本次无需备份（无目标文件被覆盖，且无既有 manifest）\n'
  fi
  printf 'allow_dirty=%s\n' "$ALLOW_DIRTY"
  printf 'working_tree_dirty=%s\n' "$dirty_seen"
  printf 'orphans_removed=%s\n' "$n_orphans"
  # 不可溯源条数（仅 --allow-untracked-sources 下可能非 0）：显式可见，不静默。
  untracked_sources=0
  while IFS="$TAB" read -r src dst; do
    if [ -z "$src" ]; then continue; fi
    if git -C "$ROOT" cat-file -e "HEAD:$src" 2>/dev/null; then
      continue
    fi
    untracked_sources=$((untracked_sources + 1))
  done <"$TODO"
  printf 'untracked_source_files=%s\n' "$untracked_sources"
  while IFS="$TAB" read -r src dst; do
    if [ -z "$src" ]; then continue; fi
    if git -C "$ROOT" cat-file -e "HEAD:$src" 2>/dev/null; then
      printf 'file\t%s\t%s\n' "$dst" "$(git -C "$ROOT" show "HEAD:$src" | shasum -a 256 | awk '{print $1}')"
    else
      # 第 4 列 `worktree`：本行哈希取自**工作树**而非提交对象 ⇒ 不可提交级溯源。
      printf 'file\t%s\t%s\tworktree\n' "$dst" "$(shasum -a 256 "$ROOT/$src" | awk '{print $1}')"
    fi
  done <"$TODO"
} >"$MANIFEST"

if [ "$manifest_missing" -eq 1 ] && [ "$changed" -eq 0 ] && [ "$n_orphans" -eq 0 ]; then
  printf '注：manifest 缺失（所有权已丢失）→ 已按本版映射**重建 manifest**\n'
fi
if [ "$backup_used" -eq 1 ]; then
  printf '已同步 %s/%s 个文件；清理差集 %s 个；备份: %s\n' "$changed" "$total" "$n_orphans" "$backup"
else
  # 摘要与清单口径一致（AC-BK-3）：未创建备份目录时**不得**声称「备份: <路径>」
  printf '已同步 %s/%s 个文件；清理差集 %s 个；本次无需备份（无文件被覆盖）\n' "$changed" "$total" "$n_orphans"
fi
if [ "$dirty_seen" -eq 1 ]; then
  printf '警告: 真源含未提交改动（--allow-dirty）→ 生成物溯源可能不准确\n' >&2
fi
