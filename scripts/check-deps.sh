#!/usr/bin/env bash
# ============================================================================
# check-deps.sh —— 内部依赖方向检查（Issue #4 · T0a-2 · §4.2 / §4.3 / AC-2）
#
# 唯一数据源：`cargo metadata --no-deps --format-version 1`
#   —— 不引入任何新的检查工具（无 cargo-deny / cargo-tree / jq / python）；
#      JSON 解析用 grep + awk 完成，并做**解析自校验**（见下），自校验失败即 fail-closed。
#
# 断言：6 个内部 crate 之间的依赖边集合 **等于** 白名单（Issue #4 §4.2）：
#   soxbot-host      = []                                         （叶节点）
#   soxbot-protocol  = []                                         （叶节点）
#   soxbot-core      = [soxbot-host]
#   soxbot-runtime   = [soxbot-core, soxbot-host, soxbot-protocol]
#   soxbot-shell-tui = [soxbot-protocol]
#   soxbot-cli       = [soxbot-protocol, soxbot-runtime]
#
# 违规 → 非零退出并逐条指出违规边（反向边 / 跨层跳跃 / 白名单外内部依赖 /
#                缺少白名单依赖 / 白名单未登记的内部 crate）。
#
# 解析自校验（防"解析静默失败 → 假通过"）：
#   packages 数 == 原始 `"manifest_path":` 出现次数
#   dependencies 数 == 原始 `"req":"` 出现次数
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

# 白名单：某 crate 允许的内部依赖（空格分隔、已排序）
allowed_deps_for() {
  case "$1" in
    soxbot-host | soxbot-protocol) printf '' ;;
    soxbot-core) printf 'soxbot-host' ;;
    soxbot-runtime) printf 'soxbot-core soxbot-host soxbot-protocol' ;;
    soxbot-shell-tui) printf 'soxbot-protocol' ;;
    soxbot-cli) printf 'soxbot-protocol soxbot-runtime' ;;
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

VIOLATIONS=0
report_violation() {
  VIOLATIONS=$((VIOLATIONS + 1))
  printf 'VIOLATION: %s\n' "$1"
}

# ---------------------------------------------------------------- 取 metadata
ERR_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.err.XXXXXX")"
PARSED_FILE="$(mktemp "${TMPDIR:-/tmp}/check-deps.parsed.XXXXXX")"
trap 'rm -f "$ERR_FILE" "$PARSED_FILE"' EXIT

if ! METADATA="$(cargo metadata --no-deps --format-version 1 --manifest-path "$MANIFEST" 2>"$ERR_FILE")"; then
  printf 'check-deps: ERROR 无法获取 cargo metadata（数据源：cargo metadata --no-deps）\n'
  cat "$ERR_FILE"
  exit 2
fi

# ------------------------------------------------- 解析 packages / dependencies
# 输出三种行（TAB 分隔）：
#   PKG <包名> <manifest_path>
#   DEP <包名> <依赖包名> <path|null>
#   ERR <说明>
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
      if (cur == "") {
        printf "ERR\t缺少 package 上下文（dependency: %s）\n", dep
      } else {
        printf "DEP\t%s\t%s\t%s\n", cur, dep, val(after, "\"path\":")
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

# --------------------------------------------------------------- 逐 crate 断言白名单
printf '内部依赖图（cargo metadata --no-deps）：\n'
grep '^PKG' "$PARSED_FILE" | cut -f2,3 | sort | while IFS="$(printf '\t')" read -r pkg manifest_path; do
  printf '  %-18s -> %s\n' "$pkg" "$(sorted_words "$(grep '^DEP' "$PARSED_FILE" | awk -F'\t' -v p="$pkg" '$2 == p { print $3 }' | tr '\n' ' ')")"
done

# 白名单登记的 crate 必须都存在（防"删/改名后检查空转"）
for expected_pkg in $WHITELIST_PKGS; do
  if ! grep -q "^PKG	${expected_pkg}	" "$PARSED_FILE"; then
    report_violation "白名单登记的 crate 不存在：${expected_pkg}"
  fi
done

while IFS="$(printf '\t')" read -r _tag pkg manifest_path; do
  expected="$(allowed_deps_for "$pkg")"
  actual="$(grep '^DEP' "$PARSED_FILE" | awk -F'\t' -v p="$pkg" '$2 == p { print $3 }' | tr '\n' ' ')"
  actual="$(sorted_words "$actual")"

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
  printf 'check-deps: FAIL 违规边 %s 条（白名单见 Issue #4 §4.2）\n' "$VIOLATIONS"
  exit 1
fi

printf 'check-deps: OK 6 个 crate 的内部依赖边与白名单完全一致（Issue #4 §4.2）\n'
exit 0
