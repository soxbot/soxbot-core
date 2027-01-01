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
#                              （末段为 mod 时取父路径）
#   crates/<d>/src/lib.rs    ⇒ 包 = ...；`--lib`（只跑库测试，不跑集成测试文件）
#   crates/<d>/src/main.rs   ⇒ 若 Cargo.toml 有 [[bin]] path="src/main.rs" ⇒ `--bin <name>`；
#                              取不到 bin 名 ⇒ 整包（不猜）
#   crates/<d>/tests/<n>.rs  ⇒ 包 = ...；`--test <n>`
#   crates/<d>/tests/<dir>/main.rs ⇒ `--test <dir>`（嵌套集成测试入口）
#   其它 tests/ 下文件（非独立 target）⇒ 整包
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

# 超时包装（ADR-214）：`cargo test` 必须经 `run-with-timeout.sh`（**整组**回收）。
#
# 【为什么】此前这里裸跑 `cargo test`：调用方超时/取消时被杀的是 `cargo`，
#   真正在跑的测试二进制（`soxbot_cli-*` / `soxbot_runtime-*`）**孤儿化继续空转**
#   （ppid=1）。实测一次清扫抓到 17 个这种孤儿，最长存活 1 天 16 小时。
#   `run-with-timeout.sh` 用 `set -m` 让被包装命令进独立进程组、超时对 `-PGID`
#   发信号 ⇒ 孙进程一并收掉（该脚本的 TC-13-9 已钉住这条语义）。
# 预算与 `gate.sh` 同口径（GATE_CMD_TIMEOUT，缺省 1800s）；`SCOPED_CMD_TIMEOUT` 可覆盖。
SCOPED_CMD_TIMEOUT="${SCOPED_CMD_TIMEOUT:-${GATE_CMD_TIMEOUT:-1800}}"

# 跑一条 cargo 命令（超时包装 + 整组回收）。用法：run_cargo <日志文件> <cargo 参数...>
# 返回被包装命令的退出码（124 = 超时）。
run_cargo() {
  local log="$1"
  shift
  "${SCRIPT_DIR}/run-with-timeout.sh" "${SCOPED_CMD_TIMEOUT}" "$@" 2>&1 | tee "${log}"
  return "${PIPESTATUS[0]}"
}

FILES_ARG=""
FILES_GIVEN=0
DRY=0
FULL=0
SELF_TEST=0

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
  --self-test)
    SELF_TEST=1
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
  exec "${SCRIPT_DIR}/run-with-timeout.sh" "${SCOPED_CMD_TIMEOUT}" cargo test --workspace
fi

# `--self-test`：反假守卫（R3）。做法 = 用 `--dry-run` 重入本脚本，断言映射结果。
#   不做 cargo（秒级）。正反成对：正例断言「收窄到了哪一档」，反例断言「不该收窄的
#   仍回落整包」——只有正例会被「一律整包」的实现蒙过。
if [ "${SELF_TEST}" -eq 1 ]; then
  st_pass=0
  st_fail=0
  st_ok() {
    printf '[PASS] %s\n' "${1}"
    st_pass=$((st_pass + 1))
  }
  st_bad() {
    printf '[FAIL] %s\n' "${1}"
    st_fail=$((st_fail + 1))
  }
  # $1=例名 $2=改动文件 $3=期望出现在 dry-run 输出里的子串
  st_expect() {
    local out
    out="$(bash "$0" --dry-run --files "$2" 2>&1)"
    case "${out}" in
    *"$3"*) st_ok "$1" ;;
    *) st_bad "$1：期望含「$3」，实得「${out}」" ;;
    esac
  }
  st_expect '①模块级过滤串（notify.rs ⇒ project::notify）' \
    'crates/core/src/project/notify.rs' 'cargo test -p soxbot-core project::notify'
  st_expect '②lib.rs ⇒ 收窄到 --lib' \
    'crates/core/src/lib.rs' 'cargo test -p soxbot-core --lib'
  st_expect '③main.rs ⇒ 收窄到 --bin soxbot' \
    'crates/cli/src/main.rs' 'cargo test -p soxbot-cli --bin soxbot'
  st_expect '④tests/<name>.rs ⇒ --test <name>' \
    'crates/core/tests/issue229_negative.rs' 'cargo test -p soxbot-core --test issue229_negative'
  st_expect '⑤tests/<dir>/main.rs ⇒ --test <dir>' \
    'crates/protocol/tests/conformance/main.rs' 'cargo test -p soxbot-protocol --test conformance'
  st_expect '⑥反向对照：Cargo.toml 改动 ⇒ 回落全量（不静默收窄）' \
    'Cargo.toml' 'DRY-RUN: cargo test --workspace'
  st_expect '⑦反向对照：非 Rust 改动 ⇒ 不跑任何测试' \
    'docs/README.md' '无需跑'
  st_expect '⑧反向对照：tests/<dir>/<other>.rs 非独立 target ⇒ 回落整包' \
    'crates/protocol/tests/conformance/c-1-version-and-envelope.rs' 'cargo test -p soxbot-protocol（整包'
  printf 'test-scoped self-test: passed=%s failed=%s\n' "${st_pass}" "${st_fail}"
  [ "${st_fail}" -eq 0 ] || exit 1
  exit 0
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
    target=""
    case "${mod}" in
    *::mod) mod="${mod%::mod}" ;;
    lib)
      mod=""
      # `src/lib.rs` 是库根 ⇒ 无模块过滤串；收窄到 `--lib`（只跑库测试，
      # 不跑各集成测试文件）。比整包少一大截。
      target="--lib"
      ;;
    main)
      mod=""
      # `src/main.rs` 是 crate 根 ⇒ 无模块过滤串；若它是 [[bin]] 入口则收窄到该 bin，
      # 否则只能整包（取不到 bin 名 ⇒ 空串 ⇒ 回落整包，不猜）。
      bin="$(bin_name_of "${crate_dir}")"
      if [ -n "${bin}" ]; then
        target="--bin ${bin}"
      fi
      ;;
    esac
    printf '%s|%s|%s\n' "${pkg}" "${mod}" "${target}" >>"${JOBS}"
    ;;
  crates/*/tests/*)
    crate_dir="${f%%/tests/*}"
    pkg="$(pkg_name_of "${crate_dir}")"
    if [ -z "${pkg}" ]; then
      printf 'ERROR: 取不到包名（%s）→ fail-closed\n' "${crate_dir}" >&2
      exit 2
    fi
    # 集成测试 target 名：`tests/<name>.rs` ⇒ `<name>`；嵌套 `tests/<dir>/main.rs` ⇒ `<dir>`。
    # 其余（`tests/<dir>/<other>.rs`、`tests/data/*`）不是独立 target ⇒ 空串 ⇒ 整包（不猜）。
    rel="${f#*/tests/}"
    tname=""
    case "${rel}" in
    */main.rs)
      # 嵌套目录的集成测试入口（`tests/conformance/main.rs` ⇒ target 名 `conformance`）
      tname="${rel%/main.rs}"
      case "${tname}" in
      */*) tname="" ;;
      esac
      ;;
    */*)
      # 嵌套目录里的其它 .rs 属于某个集成测试 target 的模块，不是独立 target ⇒ 整包
      tname=""
      ;;
    *.rs)
      tname="${rel%.rs}"
      ;;
    esac
    if [ -n "${tname}" ]; then
      printf '%s|%s|%s\n' "${pkg}" "" "--test ${tname}" >>"${JOBS}"
    else
      printf '%s||\n' "${pkg}" >>"${JOBS}"
    fi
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
  exec "${SCRIPT_DIR}/run-with-timeout.sh" "${SCOPED_CMD_TIMEOUT}" cargo test --workspace
fi

# 本脚本自身改动 ⇒ 先跑自检（`--self-test` 是秒级、不跑 cargo）。
# 没有这一步，改 `test-scoped.sh` 会走下面的「无 Rust 测试面 ⇒ 无需跑」直接 0，
# 等于「改了判据没有任何验证」（同 doc-flags 族 ADR-198/199）。
if printf '%s\n' "$(changed_files)" | grep -qx 'scripts/test-scoped.sh'; then
  if [ "${DRY}" -eq 1 ]; then
    printf 'DRY-RUN: bash scripts/test-scoped.sh --self-test\n'
  else
    bash "$0" --self-test || exit 1
  fi
fi

sort -u "${JOBS}" -o "${JOBS}"
if [ ! -s "${JOBS}" ]; then
  printf 'test-scoped: 本次改动无 Rust 测试面（无 crates/**/src 或 crates/**/tests）⇒ 无需跑\n'
  exit 0
fi

PKGS="$(cut -d'|' -f1 "${JOBS}" | sort -u)"
rc_all=0

for pkg in ${PKGS}; do
  # 第三列是 cargo target 选择（`--lib` / `--bin <name>` / `--test <name>`，无则空串）。
  # 三元组去重后逐个跑：`--bin`/`--test` 只跑那个 target 的测试（不收窄就是整个包）。
  jobs_of_pkg="$(awk -F'|' -v p="${pkg}" '$1 == p { print $2 "|" $3 }' "${JOBS}" | sort -u)"
  while IFS='|' read -r one_filter one_target; do
    [ -n "${one_filter}${one_target}" ] || continue
    if [ -n "${one_target}" ]; then
      printf 'test-scoped: cargo test -p %s %s\n' "${pkg}" "${one_target}"
    else
      printf 'test-scoped: cargo test -p %s %s\n' "${pkg}" "${one_filter}"
    fi
    if [ "${DRY}" -eq 1 ]; then
      continue
    fi
    log="$(mktemp)" || exit 2
    if [ -n "${one_target}" ]; then
      # target 选择可能是 `--bin x`（两词）或 `--lib`（一词）⇒ 不加引号做词分割。
      # shellcheck disable=SC2086
      run_cargo "${log}" cargo test -p "${pkg}" ${one_target}
    else
      run_cargo "${log}" cargo test -p "${pkg}" "${one_filter}"
    fi
    rc=${PIPESTATUS[0]}
    if [ "${rc}" -ne 0 ]; then
      rc_all=1
    elif ! grep -qE 'test result: ok\. [1-9][0-9]* passed' "${log}"; then
      # fail-closed：过滤串/target 命中 0 个测试 ⇒ 回落整包（不能算通过）
      printf 'test-scoped: %s 命中 0 个测试 ⇒ 回落整包 cargo test -p %s\n' \
        "${one_target:-${one_filter}}" "${pkg}"
      run_cargo "${log}" cargo test -p "${pkg}" || rc_all=1
    fi
    rm -f "${log}"
  done <<EOF
${jobs_of_pkg}
EOF

  # 整包面（三元组第二、三列都空：`tests/<dir>/<other>.rs` 等非独立 target）⇒ 整包必须跑一次。
  if printf '%s\n' "${jobs_of_pkg}" | grep -qx '|'; then
    printf 'test-scoped: cargo test -p %s（整包；无可收窄的 target/过滤串）\n' "${pkg}"
    if [ "${DRY}" -eq 1 ]; then
      continue
    fi
    "${SCRIPT_DIR}/run-with-timeout.sh" "${SCOPED_CMD_TIMEOUT}" cargo test -p "${pkg}" || rc_all=1
  fi
done

if [ "${rc_all}" -ne 0 ]; then
  printf 'test-scoped: FAIL（局部测试有失败）\n'
  exit 1
fi
printf 'test-scoped: PASS（局部测试全绿）\n'
exit 0
