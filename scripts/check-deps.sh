#!/usr/bin/env bash
# ============================================================================
# check-deps.sh —— 内部依赖方向检查（Issue #4 · T0a-2 · §4.2 / §4.3 / AC-2）
#
# 唯一数据源：`cargo metadata --no-deps --format-version 1`
#   —— 不引入任何新的检查工具（无 cargo-deny / cargo-tree / jq / python）；
#      JSON 解析用 grep + awk 完成，并做**解析自校验**（见下），自校验失败即 fail-closed。
#
# ★ 判据（断言对象 = **内部 crate**，即本 workspace 的成员）：
#   内部  = `cargo metadata` 的 workspace 成员（本仓库即 soxbot-* 六个 crate）。
#   外部  = registry / git 依赖（`path` 字段**缺失**、`source` 非 null）——
#           **不参与方向断言**，但会被显式列出（"看得见、不误报"）。
#   未分类 = `path` 依赖但不属于 workspace 成员（例如指向仓库外的独立 crate）——
#           fail-closed 上报，要求在 Issue #4 §4.2 先登记判据，不得静默放过。
#
#   ⚠️ 修复记录（S6 验收发现缺陷，业主裁定现在修正）：
#      修复前脚本把**所有依赖**（含外部 crate）都当成"内部依赖"去断言白名单：
#      给 `crates/host` 加 `serde = "1"` 会误报
#      `VIOLATION: 白名单外内部依赖：soxbot-host → serde`（exit=1），
#      且白名单机制没有登记外部依赖的途径 → T1 引入外部依赖时必然阻塞门禁。
#      修复后：方向断言**只针对 workspace 成员之间的边**；外部依赖被识别、被列出、不被断言。
#      内部方向断言**未放宽**（白名单仍是唯一允许集：注入 core → shell-tui 仍 exit=1 并指出违规边）。
#
# 断言（仅内部边）：内部边集合 **等于** 白名单（Issue #4 §4.2）：
#   soxbot-host      = []                                         （叶节点）
#   soxbot-protocol  = []                                         （叶节点）
#   soxbot-core      = [soxbot-host, soxbot-protocol]              （T5-F #169：Lang 类型下移）
#   soxbot-runtime   = [soxbot-core, soxbot-host, soxbot-protocol]
#   soxbot-shell-tui = [soxbot-protocol]
#   soxbot-cli       = [soxbot-protocol, soxbot-runtime, soxbot-shell-tui]   （T9 #81：默认启动 TUI）
#
# 违规 → 非零退出并逐条指出违规（反向边 / 跨层跳跃 / 白名单外内部依赖 /
#                缺少白名单依赖 / 白名单未登记的内部 crate / 未分类依赖）。
#
# 解析自校验（防"解析静默失败 → 假通过 / 假阴"）：
#   packages 数 == 原始 `"manifest_path":` 出现次数
#   dependencies 数 == 原始 `"req":"` 出现次数（**含外部依赖** —— "看不见依赖"会被此处拦下）
#   每条依赖的 `path`/`source` 字段必须能被解析（path 字段缺失=外部依赖，属正常；
#     解析函数返回"字段不存在"与"值"必须可区分，见 ABSENT 标记）
#   targets 解析由 gate.sh 的 probe_unit 用同样的口径自校验。
#
# bash 兼容性：本脚本只用 bash 3.2 可用的特性（macOS /bin/bash），
#             不使用关联数组、mapfile、${var,,}。
# ============================================================================
set -u -o pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
MANIFEST="${ROOT_DIR}/Cargo.toml"

WHITELIST_PKGS="soxbot-host soxbot-protocol soxbot-core soxbot-runtime soxbot-shell-tui soxbot-cli"

is_whitelisted_pkg() {
  case "$1" in
  soxbot-host | soxbot-protocol | soxbot-core | soxbot-runtime | soxbot-shell-tui | soxbot-cli)
    return 0
    ;;
  *) return 1 ;;
  esac
}

# 白名单：某内部 crate 允许的内部依赖（空格分隔、已排序）
allowed_deps_for() {
  case "$1" in
  soxbot-host | soxbot-protocol) printf '' ;;
  soxbot-core) printf 'soxbot-host soxbot-protocol' ;;
  soxbot-runtime) printf 'soxbot-core soxbot-host soxbot-protocol' ;;
  soxbot-shell-tui) printf 'soxbot-protocol' ;;
  # cli=组合根（M1a #94 f5c225c 起 run_once/TUI 会话直驱 core AgentLoop）；白名单登记于
  # 0.2.0 发布门（首次全量负例回放暴露：gate.sh all 不回放负例（Issue #87 方案 C），边早已存在）。
  soxbot-cli) printf 'soxbot-protocol soxbot-runtime soxbot-shell-tui soxbot-core' ;;
  esac
}

contains_word() { # $1=空格分隔集合 $2=待查词
  local w
  for w in $1; do
    [ "$w" = "$2" ] && return 0
  done
  return 1
}

sorted_words() { # 空格分隔集合 → 去重排序后的空格分隔集合
  printf '%s\n' $1 | grep -v '^$' | sort | tr '\n' ' ' | sed -e 's/[[:space:]]*$//'
}

count_occurrences() { # $1=文本 $2=固定子串
  { printf '%s' "$1" | grep -o -F "$2" || true; } | wc -l | tr -d '[:space:]'
}

count_lines() { # $1=文件
  { wc -l <"$1" || true; } | tr -d '[:space:]'
}

internal_deps_of() { # $1=包名 → 该包的内部依赖（空格分隔、已排序）
  sorted_words "$(awk -F'\t' -v p="$1" '$1 == p { print $2 }' "$INTERNAL_FILE" | tr '\n' ' ')"
}

VIOLATIONS=0
report_violation() {
  VIOLATIONS=$((VIOLATIONS + 1))
  printf 'VIOLATION: %s\n' "$1"
}

# ---------------------------------------------------------------- 取 metadata
ERR_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.err.XXXXXX")"
PARSED_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.parsed.XXXXXX")"
DEP_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.deps.XXXXXX")"
INTERNAL_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.internal.XXXXXX")"
EXTERNAL_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.external.XXXXXX")"
UNCLASSIFIED_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.unclassified.XXXXXX")"
trap 'rm -f "$ERR_FILE" "$PARSED_FILE" "$DEP_FILE" "$INTERNAL_FILE" "$EXTERNAL_FILE" "$UNCLASSIFIED_FILE"' EXIT

if ! METADATA="$(cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST" 2>"$ERR_FILE")"; then
  printf 'check-deps: ERROR 无法获取 cargo metadata（数据源：cargo metadata --no-deps）\n'
  cat "$ERR_FILE"
  exit 2
fi

# ------------------------------------------------- 解析 packages / dependencies
# 输出三种行（TAB 分隔）：
#   PKG <包名> <manifest_path>
#   DEP <包名> <依赖包名> <path|ABSENT> <source|ABSENT>
#   ERR <说明>
# 说明：registry 依赖**没有** path 字段（不是 null），因此必须区分
#       "字段不存在"（ABSENT → 外部依赖）与 "值为 null"，否则无法正确分类。
printf '%s' "$METADATA" | awk '
function val(line, key,   a, b) {
  # 取 key 之后的值：key 形如 \"k\":，值可能是 "字符串" 或 null/true/false
  # （split 会把值前的双引号变成一个空字段，故 b[1] 为空时取 b[2]）
  if (index(line, key) == 0) return ""
  split(line, a, key)
  split(a[2], b, "\"")
  if (b[1] == "") return b[2]
  return b[1]
}
function field(obj, key,   v) {
  # 字段不存在 → ABSENT；字段存在 → 其值（字符串或 null）
  if (index(obj, key) == 0) return "ABSENT"
  v = val(obj, key)
  if (v == "") return "ABSENT"
  return v
}
{
  # 归一化对象边界："},{" → "}\n{"（只改边界标记，不改任何 JSON 值）
  gsub(/\},\{/, "}\n{")
  n = split($0, obj, "\n")
  cur = ""
  for (i = 1; i <= n; i++) {
    line = obj[i]
    # package 起始："name":"<pkg>","version":（依赖对象是 "name":"<dep>","source":，可精确区分）
    if (match(line, /\{"name":"[^"]+","version":/) > 0) {
      cur = substr(line, RSTART, RLENGTH)
      sub(/^\{"name":"/, "", cur)
      sub(/","version":$/, "", cur)
    }
    # package 结束行（manifest_path 在对象尾部）
    if (index(line, "\"manifest_path\":") > 0) {
      printf "PKG\t%s\t%s\n", cur, val(line, "\"manifest_path\":")
    }
    # dependency 对象：形如 {"name":"<dep>","source":...
    rest = line
    while (match(rest, /\{"name":"[^"]+","source":/) > 0) {
      tok = substr(rest, RSTART, RLENGTH)
      dep = tok
      sub(/^\{"name":"/, "", dep)
      sub(/","source":$/, "", dep)
      after = substr(rest, RSTART + RLENGTH)
      # 该依赖对象自身的文本（含其 source / path 字段）
      dobj = tok "" after
      if (cur == "") {
        printf "ERR\t缺少 package 上下文（dependency: %s）\n", dep
      } else {
        printf "DEP\t%s\t%s\t%s\t%s\n", cur, dep, field(dobj, "\"path\":"), field(dobj, "\"source\":")
      }
      rest = after
    }
  }
}' >"$PARSED_FILE"

RAW_PKGS="$(count_occurrences "$METADATA" '"manifest_path":')"
RAW_DEP_OBJS="$(count_occurrences "$METADATA" '"req":"')"
PARSED_PKGS="$(grep -c '^PKG' "$PARSED_FILE" || true)"
PARSED_DEPS="$(grep -c '^DEP' "$PARSED_FILE" || true)"
PARSED_ERRS="$(grep -c '^ERR' "$PARSED_FILE" || true)"

# ------------------------------------------------------------ 解析自校验（fail-closed）
if [ "$PARSED_ERRS" -ne 0 ] || [ "$PARSED_PKGS" -ne "$RAW_PKGS" ] || [ "$PARSED_DEPS" -ne "$RAW_DEP_OBJS" ]; then
  printf 'check-deps: ERROR 解析自校验失败（fail-closed）\n'
  printf '  packages 解析=%s 原始=%s / dependencies 解析=%s 原始=%s / 解析错误=%s\n' \
    "$PARSED_PKGS" "$RAW_PKGS" "$PARSED_DEPS" "$RAW_DEP_OBJS" "$PARSED_ERRS"
  grep '^ERR' "$PARSED_FILE" || true
  exit 2
fi
if [ "$RAW_PKGS" -eq 0 ]; then
  printf 'check-deps: ERROR 未解析到任何 package（fail-closed）\n'
  exit 2
fi

# --------------------------------- 依赖分类：内部 / 非内部 / 未分类（fail-closed）
# 内部 = metadata 的 workspace 成员集合（--no-deps 下 packages 即成员）；不靠名字前缀猜测。
MEMBER_NAMES="$(grep '^PKG' "$PARSED_FILE" | cut -f2 | sort | tr '\n' ' ' | sed -e 's/[[:space:]]*$//')"

grep '^DEP' "$PARSED_FILE" >"$DEP_FILE" || true
: >"$INTERNAL_FILE"
: >"$EXTERNAL_FILE"
: >"$UNCLASSIFIED_FILE"

CLASSIFY_ERRS=0
while IFS="$(printf '\t')" read -r _tag pkg dep dep_path dep_source; do
  [ -n "${pkg:-}" ] || continue
  if [ -z "$dep_path" ] || [ -z "$dep_source" ]; then
    printf 'check-deps: ERROR 依赖字段解析为空（%s → %s）→ fail-closed\n' "$pkg" "$dep"
    CLASSIFY_ERRS=$((CLASSIFY_ERRS + 1))
    continue
  fi
  has_path=0
  [ "$dep_path" != "ABSENT" ] && [ "$dep_path" != "null" ] && has_path=1
  has_external_source=0
  [ "$dep_source" != "ABSENT" ] && [ "$dep_source" != "null" ] && has_external_source=1

  if contains_word "$MEMBER_NAMES" "$dep"; then
    if [ "$has_path" -ne 1 ]; then
      # workspace 成员之间的依赖必然有 path；否则分类前提不成立 → fail-closed
      printf 'check-deps: ERROR workspace 成员的依赖缺少 path（%s → %s，path=%s）→ fail-closed\n' \
        "$pkg" "$dep" "$dep_path"
      CLASSIFY_ERRS=$((CLASSIFY_ERRS + 1))
      continue
    fi
    printf '%s\t%s\n' "$pkg" "$dep" >>"$INTERNAL_FILE"
  elif [ "$has_path" -eq 1 ]; then
    # path 依赖但不是 workspace 成员（如指向仓库外的独立 crate）：无法归类 → fail-closed 上报
    printf '%s\t%s\t%s\n' "$pkg" "$dep" "$dep_path" >>"$UNCLASSIFIED_FILE"
  elif [ "$has_external_source" -eq 1 ]; then
    # 外部依赖（registry / git）：不参与方向断言，仅列出
    printf '%s\t%s\t%s\n' "$pkg" "$dep" "$dep_source" >>"$EXTERNAL_FILE"
  else
    # 既非成员、无 path、也无外部 source → 无法归类 → fail-closed 上报
    printf '%s\t%s\tpath=%s source=%s\n' "$pkg" "$dep" "$dep_path" "$dep_source" >>"$UNCLASSIFIED_FILE"
  fi
done <"$DEP_FILE"

if [ "$CLASSIFY_ERRS" -ne 0 ]; then
  printf 'check-deps: ERROR 依赖分类失败 %s 条（fail-closed）\n' "$CLASSIFY_ERRS"
  exit 2
fi

INTERNAL_EDGES="$(count_lines "$INTERNAL_FILE")"
EXTERNAL_DEPS="$(count_lines "$EXTERNAL_FILE")"
UNCLASSIFIED_DEPS="$(count_lines "$UNCLASSIFIED_FILE")"

# ------------------------------------------------- 输出"看得见的"依赖分类结果
printf '内部依赖图（cargo metadata --no-deps；仅 workspace 成员的内部边）：\n'
grep '^PKG' "$PARSED_FILE" | cut -f2,3 | sort | while IFS="$(printf '\t')" read -r pkg _manifest_path; do
  printf '  %-18s -> %s\n' "$pkg" "$(internal_deps_of "$pkg")"
done

if [ "$EXTERNAL_DEPS" -eq 0 ]; then
  printf '非内部依赖（外部 crate：registry / git；不参与方向断言）：无\n'
else
  printf '非内部依赖（外部 crate：registry / git；不参与方向断言）：\n'
  sort "$EXTERNAL_FILE" | while IFS="$(printf '\t')" read -r pkg dep dep_source; do
    printf '  %-18s -> %-24s [%s]\n' "$pkg" "$dep" "$dep_source"
  done
fi
if [ "$UNCLASSIFIED_DEPS" -ne 0 ]; then
  printf '未分类依赖（path 依赖但非 workspace 成员；fail-closed）：\n'
  sort "$UNCLASSIFIED_FILE" | while IFS="$(printf '\t')" read -r pkg dep dep_path; do
    printf '  %-18s -> %-24s [%s]\n' "$pkg" "$dep" "$dep_path"
  done
fi

printf 'check-deps: 解析自校验 OK packages=%s dependencies=%s（内部边=%s 非内部依赖=%s 未分类=%s）\n' \
  "$PARSED_PKGS" "$PARSED_DEPS" "$INTERNAL_EDGES" "$EXTERNAL_DEPS" "$UNCLASSIFIED_DEPS"

# --------------------------------------------------------------- 分类异常上报
while IFS="$(printf '\t')" read -r pkg dep dep_path; do
  [ -n "${pkg:-}" ] || continue
  report_violation "未分类依赖（path 依赖但非 workspace 成员）：${pkg} → ${dep}（${dep_path}）——若属内部 crate 需加入 workspace 成员并在 Issue #4 §4.2 登记"
done <"$UNCLASSIFIED_FILE"

# 白名单登记的 crate 必须都存在（防"删/改名后检查空转"）
for expected_pkg in $WHITELIST_PKGS; do
  if ! grep -q "^PKG	${expected_pkg}	" "$PARSED_FILE"; then
    report_violation "白名单登记的 crate 不存在：${expected_pkg}"
  fi
done

# ------------------------------------------------- 逐内部 crate 断言白名单（仅内部边）
while IFS="$(printf '\t')" read -r _tag pkg manifest_path; do
  expected="$(allowed_deps_for "$pkg")"
  actual="$(internal_deps_of "$pkg")"

  if ! is_whitelisted_pkg "$pkg"; then
    report_violation "白名单未登记的内部 crate：${pkg}（${manifest_path}）——新增 crate 必须先在 Issue #4 §4.2 登记"
  fi

  # 反向边 / 跨层跳跃 / 白名单外内部依赖
  for dep in $actual; do
    if ! contains_word "$expected" "$dep"; then
      report_violation "白名单外内部依赖：${pkg} → ${dep}（${manifest_path}；${pkg} 允许 [${expected:-空}]）"
    fi
  done
  # 缺少白名单依赖（白名单是"允许集且必须等值"）
  for dep in $expected; do
    if ! contains_word "$actual" "$dep"; then
      report_violation "缺少白名单依赖：${pkg} → ${dep}（${manifest_path}）"
    fi
  done
done < <(grep '^PKG' "$PARSED_FILE" | sort)

if [ "$VIOLATIONS" -ne 0 ]; then
  printf 'check-deps: FAIL 违规 %s 条（白名单见 Issue #4 §4.2）\n' "$VIOLATIONS"
  exit 1
fi

printf 'check-deps: OK %s 个内部 crate 的内部依赖边与白名单完全一致（Issue #4 §4.2；外部依赖 %s 个不参与断言）\n' \
  "$PARSED_PKGS" "$EXTERNAL_DEPS"
exit 0
