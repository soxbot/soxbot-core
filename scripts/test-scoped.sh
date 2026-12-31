#!/usr/bin/env bash
# ============================================================================
# test-scoped.sh —— 开发期局部测试（轻轨默认门禁 `scoped`）
#
# 背景（业主 2026-12 裁定）：轻轨每次改动都跑全量 `cargo test --workspace` +
#   全量 llvm-cov 插桩，把开发时间的大头耗在等测试上。裁定：**开发阶段只覆盖
#   改动的文件 / 模块的测试**；全量测试交由**专用测试机 24 小时跑**，发布门恢复
#   硬阈值（`gate.sh all` / `release-gate.sh` 不变）。
#
# 本脚本做三件事：
#   ① 从 git 推导本次改动文件（与 classify-change.sh 同源：已提交 + 工作区 + 未跟踪）；
#   ② 把改动文件映射到「cargo 包 + 模块过滤串」；
#   ③ 逐包跑 `cargo test -p <包> <过滤串>`；**过滤串命中 0 个测试 ⇒ 回落整包**
#      （fail-closed：过滤串打不中不能算通过，否则门禁被静默弱化）。
#
# 用法：
#   test-scoped.sh [--files "a b c"] [--dry-run] [--full]
#     --files    显式给改动文件列表（默认从 git 推导）
#     --dry-run  只打印「会跑什么」，不执行 cargo（秒级自检用）
#     --full     跑全量 `cargo test --workspace`（等价旧行为；专用测试机 / 发布门用）
#
# 映射规则：
#   crates/<d>/src/<a/b>.rs  ⇒ 包 = crates/<d> 的 package.name；过滤串 = a::b
#                              （末段为 lib / main / mod 时取父路径；父路径为空 ⇒ 整包）
#   crates/<d>/tests/<n>.rs  ⇒ 包 = crates/<d> 的 package.name；整包（集成测试文件整跑）
#   Cargo.toml / Cargo.lock  ⇒ 依赖面变更，影响全仓 ⇒ 回落全量 `cargo test --workspace`
#   其余（docs/ scripts/ 等）⇒ 无 Rust 测试要跑
#
# 退出码：0 = 全部绿（或无需跑）；非零 = 有测试失败；2 = 前置不满足
#
# bash 兼容性：仅 bash 3.2 可用特性（macOS /bin/bash）；全量 `${VAR}` 书写（locale 门禁）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

FILES_ARG=""
FILES_GIVEN=0
DRY=0
FULL=0

while [ "$#" -gt 0 ]; do
  case "$1" in
  --files)
    if [ "$#" -lt 2 ]; then
      printf 'ERROR: --files 缺少参数\n' >&2
      exit 2
    fi
    FILES_ARG="$2"
    FILES_GIVEN=1
    shift 2
    ;;
  --dry-run)
    DRY=1
    shift
    ;;
  --full)
    FULL=1
    shift
    ;;
  -h | --help)
    sed -n '2,36p' "$0"
    exit 0
    ;;
  *)
    printf 'ERROR: 未知参数 %s（--help 查看用法）\n' "$1" >&2
    exit 2
    ;;
  esac
done

if [ "${FULL}" -eq 1 ]; then
  printf 'test-scoped: --full ⇒ cargo test --workspace（全量；轻轨默认不跑）\n'
  exec cargo test --workspace
fi

# $1=换行分隔的改动文件列表 ⇒ 打印本次改动的文件（与 classify-change.sh 的 collect_git_files 同源）
changed_files() {
  if [ "${FILES_GIVEN}" -eq 1 ]; then
    printf '%s\n' "${FILES_ARG}" | tr ' ' '\n' | sed '/^$/d' | sort -u
    return 0
  fi
  {
    git diff --name-only HEAD 2>/dev/null || true
    git ls-files --others --exclude-standard 2>/dev/null || true
  } | sed '/^$/d' | sort -u
}

# $1=crates/<dir> ⇒ 打印该 crate 的 package.name（取不到 ⇒ 空串，调用方 fail-closed）
pkg_name_of() {
  sed -n 's/^name[[:space:]]*=[[:space:]]*"\(.*\)".*/\1/p' "$1/Cargo.toml" 2>/dev/null | head -n 1
}

# $1=crates/<dir> ⇒ 若 `src/main.rs` 是该 crate 的 [[bin]] 入口，打印该 bin 名（否则空串）。
# 用于把 `crates/*/src/main.rs` 的改动收窄到 `--bin <name>`：main.rs 是 crate 根，
# 没有模块过滤串可用；不收窄就退化成跑**整个包**（实测 `soxbot-cli` 全包 700+ 测试，
# 而 `main.rs` 自己只有 3 个）——这是「改一行 CLI 也要等很久」的第三个耗时来源。
bin_name_of() {
  [ -f "$1/Cargo.toml" ] || return 0
  awk '
    /^\[\[bin\]\]/ { inbin = 1; name = ""; path = ""; next }
    /^\[/ { if (inbin) { if (path == "src/main.rs") print name; inbin = 0 } }
    inbin && /^[[:space:]]*name[[:space:]]*=/ {
      sub(/^[^"]*"/, ""); sub(/".*$/, ""); name = $0
    }
    inbin && /^[[:space:]]*path[[:space:]]*=/ {
      sub(/^[^"]*"/, ""); sub(/".*$/, ""); path = $0
    }
    END { if (inbin && path == "src/main.rs") print name }
  ' "$1/Cargo.toml" 2>/dev/null | head -n 1
}

JOBS="$(mktemp)" || exit 2
trap 'rm -f "${JOBS}"' EXIT

FULL_FALLBACK=0
while IFS= read -r f; do
  [ -n "${f}" ] || continue
  case "${f}" in
  crates/*/src/*.rs)
    crate_dir="${f%%/src/*}"
    rel="${f#*/src/}"
    pkg="$(pkg_name_of "${crate_dir}")"
    if [ -z "${pkg}" ]; then
      printf 'ERROR: 取不到包名（%s）→ fail-closed\n' "${crate_dir}" >&2
      exit 2
    fi
    mod="${rel%.rs}"
    mod="${mod//\//::}"
    bin=""
    case "${mod}" in
    *::mod) mod="${mod%::mod}" ;;
    lib) mod="" ;;
    main)
      mod=""
      # `src/main.rs` 是 crate 根 ⇒ 无模块过滤串；若它是 [[bin]] 入口则收窄到该 bin，
      # 否则只能整包（取不到 bin 名 ⇒ 空串 ⇒ 回落整包，不猜）。
      bin="$(bin_name_of "${crate_dir}")"
      ;;
    esac
    printf '%s|%s|%s\n' "${pkg}" "${mod}" "${bin}" >>"${JOBS}"
    ;;
  crates/*/tests/*.rs)
    crate_dir="${f%%/tests/*}"
    pkg="$(pkg_name_of "${crate_dir}")"
    if [ -z "${pkg}" ]; then
      printf 'ERROR: 取不到包名（%s）→ fail-closed\n' "${crate_dir}" >&2
      exit 2
    fi
    printf '%s||\n' "${pkg}" >>"${JOBS}"
    ;;
  Cargo.toml | Cargo.lock)
    FULL_FALLBACK=1
    ;;
  esac
done <<EOF
$(changed_files)
EOF

if [ "${FULL_FALLBACK}" -eq 1 ]; then
  printf 'test-scoped: Cargo.toml / Cargo.lock 改动 ⇒ 依赖面影响全仓，回落全量\n'
  if [ "${DRY}" -eq 1 ]; then
    printf 'DRY-RUN: cargo test --workspace\n'
    exit 0
  fi
  exec cargo test --workspace
fi

sort -u "${JOBS}" -o "${JOBS}"
if [ ! -s "${JOBS}" ]; then
  printf 'test-scoped: 本次改动无 Rust 测试面（无 crates/**/src 或 crates/**/tests）⇒ 无需跑\n'
  exit 0
fi

PKGS="$(cut -d'|' -f1 "${JOBS}" | sort -u)"
rc_all=0

for pkg in ${PKGS}; do
  # 第三列是 bin 名（只有 `src/main.rs` 改动且该 crate 声明了 [[bin]] 时非空）。
  # 三元组去重后逐个跑：`--bin <name>` 只跑该 bin 的测试（不收窄就是整个包）。
  jobs_of_pkg="$(awk -F'|' -v p="${pkg}" '$1 == p { print $2 "|" $3 }' "${JOBS}" | sort -u)"
  while IFS='|' read -r one_filter one_bin; do
    [ -n "${one_filter}${one_bin}" ] || continue
    if [ -n "${one_bin}" ]; then
      printf 'test-scoped: cargo test -p %s --bin %s\n' "${pkg}" "${one_bin}"
    else
      printf 'test-scoped: cargo test -p %s %s\n' "${pkg}" "${one_filter}"
    fi
    if [ "${DRY}" -eq 1 ]; then
      continue
    fi
    log="$(mktemp)" || exit 2
    if [ -n "${one_bin}" ]; then
      cargo test -p "${pkg}" --bin "${one_bin}" 2>&1 | tee "${log}"
    else
      cargo test -p "${pkg}" "${one_filter}" 2>&1 | tee "${log}"
    fi
    rc=${PIPESTATUS[0]}
    if [ "${rc}" -ne 0 ]; then
      rc_all=1
    elif ! grep -qE 'test result: ok\. [1-9][0-9]* passed' "${log}"; then
      # fail-closed：过滤串命中 0 个测试 ⇒ 回落整包（不能算通过）
      printf 'test-scoped: 过滤串 %s 命中 0 个测试 ⇒ 回落整包 cargo test -p %s\n' "${one_filter}" "${pkg}"
      cargo test -p "${pkg}" || rc_all=1
    fi
    rm -f "${log}"
  done <<EOF
${jobs_of_pkg}
EOF

  # 整包面（`lib.rs` / `tests/*.rs` 改动：三元组第二、三列都空）⇒ 整包必须跑一次。
  if printf '%s\n' "${jobs_of_pkg}" | grep -qx '|'; then
    printf 'test-scoped: cargo test -p %s（整包；无模块过滤串）\n' "${pkg}"
    if [ "${DRY}" -eq 1 ]; then
      continue
    fi
    cargo test -p "${pkg}" || rc_all=1
  fi
done

if [ "${rc_all}" -ne 0 ]; then
  printf 'test-scoped: FAIL（局部测试有失败）\n'
  exit 1
fi
printf 'test-scoped: PASS（局部测试全绿）\n'
exit 0
