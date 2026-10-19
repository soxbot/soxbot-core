#!/usr/bin/env bash
# ============================================================================
# gate.sh —— soxbot 门禁总入口（Issue #4 · T0a-3 · §4.3）
#
# 子命令：all | unit | coverage | conformance | smoke | perf | e2e | ci-check | standard | locale-robust
#
# 三态语义（判据唯一真相源 = Issue #4 §4.3「逐门禁『已实现』判据表」；
#           测量规格唯一真相源 = Epic #3 §4.11）：
#   ① 判据未满足（未实现） → `NOT IMPLEMENTED: <门禁名> 缺失: <判据项>` + 逐项缺失清单 → 非零
#   ② 判据满足但执行失败   → 打印失败详情 → 非零（计入 failed）
#   ③ 判据满足且执行通过   → 计入 passed → 0
#
# `gate.sh all` 汇总（固定格式，供机械解析）：
#   GATE SUMMARY  passed=N failed=M not_implemented=K
#   存在任一失败或未实现 → 退出码非零
#
# 两侧都要防：既不允许"未实现就 exit 0"（虚设门禁），也不允许"一律非零"（哑巴门禁）。
#
# 未实现门禁的探测口径（T0a 约定；对应 crate / 脚本落地时必须同步更新探测，
# 因为探测属"门禁实现"的一部分，判据本身不得放宽）：
#   conformance → crates/protocol/tests/conformance/c-{1..6}-*.rs 六个用例文件
#   smoke       → scripts/smoke.sh
#   perf        → scripts/perf.sh + bench/ 目录非空
#   e2e         → scripts/e2e.sh + tests/e2e/ 目录非空
#
# bash 兼容性：只用 bash 3.2 可用特性（macOS /bin/bash）。
# ============================================================================
set -u -o pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
cd "${ROOT_DIR}" || exit 2

GATES_ALL="unit coverage conformance smoke perf e2e ci-check standard locale-robust mapping"
# 注（#127 裁定，2026-10-05）：`contract-check` **不在** GATES_ALL —— 业主裁定「**不加**」。
#   理由：AGENTS.md §1「轻轨**不新增门禁**」；且轻轨路径已闭合（`classify-change.sh` 命中不可逆面
#   ⇒ `contract_check=1` ⇒ 按 Checkpoint 必跑 `scripts/check-contract-compat.sh`；#127 已修 fail-open）。
#   **缺口登记在此**：`gate all` **不覆盖**契约检查 ⇒ 触发点只有轻轨 `contract_check` + 发布门兜底。

# —— 覆盖率门禁阈值（Issue #69 TG-4：判据从"工具可运行"改为"阈值强制 + 缺仪器 fail-closed"）——
COV_LINE_THRESHOLD=95     # 行覆盖率下限 %（stable/nightly 均强制）
COV_BRANCH_THRESHOLD=90   # 分支覆盖率下限 %（仅 nightly：本门禁在 nightly 下加 --branch）
EXPECTED_GATE_COUNT=10

PASSED=0
FAILED=0
NOT_IMPLEMENTED=0

usage() {
  cat <<'USAGE'
用法: scripts/gate.sh <子命令>

  all          跑全部门禁 → 输出 GATE SUMMARY（有失败/未实现则退出码非零）
  unit         cargo test --workspace（判据：存在 ≥1 测试目标）
  coverage     cargo llvm-cov 产出报告到 target/coverage/（判据：行覆盖 ≥95%，nightly 另加分支 ≥90%；缺仪器/缺数值 fail-closed）
  conformance  协议一致性用例集 C-1~C-6（T1 起）
  smoke        冒烟脚本 + Epic §4.11 断言点（T13 起）
  perf         Epic §4.11 四类指标测量 harness（T11/T2 起）
  e2e          端到端脚本 + 目标文件 diff 断言（T13 起）
  ci-check     7 类已知 CI 路径不存在（R1）+ allow 清单检查
  standard     全局标准副本与仓库真源无漂移（Issue #8；scripts/check-standard-drift.sh）
  locale-robust 脚本中「$VAR 紧邻非 ASCII 字符」零命中 + 负例非恒真（Issue #43；scripts/check-locale-robust.sh）

  （轻轨注，Issue #87 方案 C）negative（全量负例回放 scripts/negative-tests.sh）**不是本脚本的子命令**：
    轻轨轨道由 classify-change.sh 对 scripts/** 变更条件触发（**不进** all 集合，GATE 全量计数维持 10）；
    发布门第 4 步另有全量 TC 回放；该套件有干净树守卫 ⇒ 触发时须在已提交树上跑。

判据表（唯一真相源）: Issue #4 §4.3；测量规格: Epic #3 §4.11
allow 清单强制模式: GATE_ALLOW_LIST_STRICT=1 scripts/gate.sh ci-check
USAGE
}

# ---------------------------------------------------------------- 判据（§4.3）
gate_criteria() {
  case "$1" in
  unit) printf 'cargo test --workspace 可运行（存在 ≥1 测试目标）' ;;
  coverage) printf '行覆盖 ≥%s%%（nightly 另加分支 ≥%s%%）+ 扫描面 ⊆ git ls-files crates/*/src/*.rs；缺仪器 fail-closed' "$COV_LINE_THRESHOLD" "$COV_BRANCH_THRESHOLD" ;;
  ci-check) printf 'gate.sh 自带，无需外部产物' ;;
  conformance) printf '一致性用例集 C-1~C-6 全部存在（T1 起）' ;;
  smoke) printf '冒烟脚本 + Epic §4.11 的断言点齐备（T13 起）' ;;
  perf) printf 'Epic §4.11 的四类指标测量 harness 齐备（T11/T2 起）' ;;
  e2e) printf '端到端脚本 + 目标文件 diff 断言（T13 起）' ;;
  standard) printf '映射表 + 漂移检查脚本可运行（scripts/standard-map.txt + scripts/check-standard-drift.sh）+ 静态守卫 scripts/check-no-global-writes.sh（#57）' ;;
  locale-robust) printf 'scripts/check-locale-robust.sh 可运行且 violations=0（扫描器含自身、负例通过）' ;;
  mapping) printf 'AC↔TC 映射机械核验：每个 AC ≥1 用例 + 编号一致 + 负例自检（T11 #84，AC-9-2）' ;;
  *) printf '未登记的判据' ;;
  esac
}

count_occurrences() { # $1=文本 $2=固定子串
  { printf '%s' "$1" | grep -o -F "$2" || true; } | wc -l | tr -d '[:space:]'
}

dir_has_files() { # $1=目录（相对 ROOT_DIR）
  [ -d "${ROOT_DIR}/$1" ] || return 1
  [ -n "$(find "${ROOT_DIR}/$1" -type f -not -name '.gitkeep' -not -name 'README.md' 2>/dev/null | head -n 1)" ]
}

# -------------------------------------------------------------- probe / run 对
probe_unit() {
  local meta targets doctests test_targets
  if ! meta="$(cargo metadata --no-deps --format-version 1 --manifest-path "${ROOT_DIR}/Cargo.toml" 2>/dev/null)"; then
    printf 'cargo metadata 不可用，无法判定「存在 ≥1 测试目标」（数据源：cargo metadata --no-deps）\n'
    return 1
  fi
  targets="$(count_occurrences "$meta" '"kind":[')"
  doctests="$(count_occurrences "$meta" '"doctest":')"
  test_targets="$(count_occurrences "$meta" '"test":true')"
  if [ "$targets" -eq 0 ] || [ "$targets" -ne "$doctests" ]; then
    printf 'cargo metadata 解析自校验失败（targets=%s，doctest=%s）→ fail-closed\n' "$targets" "$doctests"
    return 1
  fi
  if [ "$test_targets" -ge 1 ]; then
    printf 'cargo metadata：targets=%s，其中 test=true 的 target=%s\n' "$targets" "$test_targets"
    return 0
  fi
  printf '存在 ≥1 测试目标（判据：cargo metadata targets[].test=true）：当前 test=true 的 target=%s（targets=%s）\n' \
    "$test_targets" "$targets"
  return 1
}

run_unit() {
  cargo test --workspace
}

probe_coverage() {
  if ! command -v cargo-llvm-cov >/dev/null 2>&1; then
    printf 'cargo-llvm-cov 未安装 → 安装指引：rustup component add llvm-tools-preview && cargo install cargo-llvm-cov\n'
    return 1
  fi
  if command -v rustup >/dev/null 2>&1; then
    if ! rustup component list --installed 2>/dev/null | grep -q '^llvm-tools'; then
      printf 'llvm-tools-preview 组件缺失 → rustup component add llvm-tools-preview\n'
      return 1
    fi
  else
    printf '提示：未检测到 rustup，跳过 llvm-tools-preview 组件检查（cargo-llvm-cov 若失败请先补装该组件）\n'
  fi
  local cov_ver
  cov_ver="$(cargo llvm-cov --version 2>/dev/null | awk '{print $2}')" || cov_ver=""
  printf 'cargo-llvm-cov %s；llvm-tools 组件已安装\n' "${cov_ver:-未知}"
  return 0
}

coverage_ignore_regex() {
  # 有效行 = 去掉空行与 '#' 注释行（Issue #4 §4.4：每行一个正则）
  # TG-5（**唯一构造点**）：空分支守卫。旧实现 `tr '\n' '|' | sed 's/|*$//'` **只清洗末位**，
  # 行首含 '|'（如 `|foo/`）或行内尾部带 '|' 再拼下一行时会产生**空分支**（如 `|foo/|bar/`、`a||b`）
  # —— 空分支匹配**空串** ⇒ `--ignore-filename-regex` 会排除**全部**文件 ⇒ 覆盖率**假绿**（最危险的失效形态）。
  # 因此：逐行累积 + 逐行判空；构造出空分支即 **fail-closed**（不静默修补、不放过）。
  local out="" line body
  if [ -f "${SCRIPT_DIR}/coverage-ignore.txt" ]; then
    while IFS= read -r line || [ -n "$line" ]; do
      body="${line#"${line%%[![:space:]]*}"}"        # 仅用于判定：去前导空白
      case "$body" in '' | '#'*) continue ;; esac        # 空行 / 注释行跳过（与 Issue #4 §4.4 一致）
      case "$out" in '' ) out="$line" ;; * ) out="${out}|${line}" ;; esac
    done <"${SCRIPT_DIR}/coverage-ignore.txt"
  fi
  # 空分支守卫：前导 / 末位 / 连续 '|' 均使正则匹配空串 ⇒ 一律 fail-closed
  case "$out" in
    '') : ;;                                            # 空集：交调用方按「不传该参数」处理
    '|'* | *'|' | *'||'*)
      printf 'coverage: **fail-closed**：排除清单构造出**空分支**正则 → [%s]（前导/末位/连续 '\''|'\'' 均匹配空串 ⇒ 会排除全部文件）\n' "$out" >&2
      return 1 ;;
    *)
      printf '%s' "$out" ;;
  esac
  return 0
}

coverage_enforce_thresholds() {
  # TG-4：覆盖率门禁判据 = 阈值强制 + 缺仪器 fail-closed（Issue #69 §9 第 1 号失效点）
  # 返回 0 = 通过；非 0 = FAIL。任何"取不到数值/取不到扫描面"的情形一律 FAIL（fail-closed）。
  # $1 = 排除正则（可选；#94：与 HTML 报告同源——排除清单必须同样作用于阈值数据源，
  #      否则 HTML 与 JSON 判定口径分裂，排除清单形同虚设）。
  local want_regex="${1:-}" json totals nightly=0 pct_lines pct_branch bcount scanned git_files bad n_git n_scan
  rustc --version 2>/dev/null | grep -q nightly && nightly=1
  # 数据源选 JSON totals（不用文本表：--summary-only 下分支列会被裁掉 ⇒ 取不到分支覆盖）
  # ⚠ 用 `cargo llvm-cov --workspace --json` 而非 `cargo llvm-cov report --json`：
  #    report 子命令读默认 target/ 的 stale profraw（与 --workspace 步骤的 target/llvm-cov-target/ 不同源）；
  #    --workspace --lib --tests 会重跑测试生成 fresh profraw（与 HTML 步骤同源），确保排除清单生效。
  #    用 --lib --tests 排除 --bins（soxbot 二进制在无 tty 下启动失败）。
  #    代价：多跑一次测试（~2min），但正确性优先（R3：不伪造门禁）。
  if [ -n "$want_regex" ]; then
    json="$(cargo llvm-cov --workspace --lib --tests --json --summary-only --ignore-filename-regex "$want_regex" 2>/dev/null)" || json=""
  else
    json="$(cargo llvm-cov --workspace --lib --tests --json --summary-only 2>/dev/null)" || json=""
  fi
  if [ -z "$json" ]; then
    printf 'coverage: **fail-closed**：取不到 JSON 汇总（缺仪器/缺报告）→ FAIL\n'
    return 1
  fi
  # AC-9-1：报告落盘（target/coverage/coverage.json 非空断言——T11 #84）
  mkdir -p "${ROOT_DIR}/target/coverage"
  printf '%s' "$json" > "${ROOT_DIR}/target/coverage/coverage.json"
  if [ ! -s "${ROOT_DIR}/target/coverage/coverage.json" ]; then
    printf 'coverage: **fail-closed**：报告落盘失败（coverage.json 为空）→ FAIL\n'
    return 1
  fi
  totals="$(printf '%s' "$json" | grep -o '"totals":{.*' | grep -o '"lines":{[^}]*}' | head -1)"
  pct_lines="$(printf '%s' "$totals" | grep -o '"percent":[0-9.]*' | cut -d: -f2)"
  case "$pct_lines" in
    '' | *[!0-9.]*) printf 'coverage: **fail-closed**：行覆盖数值不可解析 → FAIL\n'; return 1 ;;
  esac
  if ! awk -v v="$pct_lines" -v m="$COV_LINE_THRESHOLD" 'BEGIN { exit !(v + 0 >= m + 0) }'; then
    printf 'coverage: **行覆盖 %.2f%% < 下限 %s%% → FAIL**\n' "$pct_lines" "$COV_LINE_THRESHOLD"
    return 1
  fi
  printf 'coverage: 行覆盖 %.2f%%（下限 %s%%）✓\n' "$pct_lines" "$COV_LINE_THRESHOLD"
  totals="$(printf '%s' "$json" | grep -o '"totals":{.*' | grep -o '"branches":{[^}]*}' | head -1)"
  pct_branch="$(printf '%s' "$totals" | grep -o '"percent":[0-9.]*' | cut -d: -f2)"
  bcount="$(printf '%s' "$totals" | grep -o '"count":[0-9]*' | cut -d: -f2)"
  if [ "$nightly" -eq 1 ]; then
    if [ "${bcount:-0}" -lt 1 ] || [ -z "$pct_branch" ]; then
      printf 'coverage: **fail-closed**：nightly 模式分支仪器缺失（branches.count=%s）→ FAIL\n' "${bcount:-0}"
      return 1
    fi
    if ! awk -v v="$pct_branch" -v m="$COV_BRANCH_THRESHOLD" 'BEGIN { exit !(v + 0 >= m + 0) }'; then
      printf 'coverage: **分支覆盖 %.2f%% < 下限 %s%% → FAIL**\n' "$pct_branch" "$COV_BRANCH_THRESHOLD"
      return 1
    fi
    printf 'coverage: 分支覆盖 %.2f%%（下限 %s%%）✓\n' "$pct_branch" "$COV_BRANCH_THRESHOLD"
  else
    printf 'coverage: 提示：非 nightly ⇒ 分支阈值 %s%% 未评估（已知边界，见 Issue #69 §10-8）\n' "$COV_BRANCH_THRESHOLD"
  fi
  # 扫描面断言：llvm-cov 计入的 .rs 集合 ⊆ git 跟踪的 crates/*/src/*.rs
  git_files="$(git -C "$ROOT_DIR" ls-files 'crates/*/src/*.rs' | LC_ALL=C sort -u)"
  n_git="$(printf '%s\n' "$git_files" | grep -c . || true)"
  if [ "${n_git:-0}" -lt 1 ]; then
    printf 'coverage: **fail-closed**：扫描面基准为空（git ls-files crates/*/src/*.rs）→ FAIL\n'
    return 1
  fi
  scanned="$(printf '%s' "$json" | grep -o '"filename":"[^"]*[.]rs"' |
    sed -e 's/.*"filename":"//' -e 's/"$//' -e 's|.*/crates/|crates/|' | LC_ALL=C sort -u)"
  if [ -z "$scanned" ]; then
    printf 'coverage: **fail-closed**：取不到计入文件面（report --json 失败）→ FAIL\n'
    return 1
  fi
  bad="$(LC_ALL=C comm -23 <(printf '%s\n' "$scanned") <(printf '%s\n' "$git_files"))"
  if [ -n "$bad" ]; then
    printf 'coverage: **扫描面断言失败**：下列计入文件不在 git 跟踪的 crates/*/src/*.rs 内 → FAIL\n'
    printf '%s\n' "$bad" | sed 's/^/          /'
    return 1
  fi
  n_scan="$(printf '%s\n' "$scanned" | grep -c .)"
  printf 'coverage: 扫描面断言 ✓（计入 %s 个 .rs ⊆ git 跟踪 %s 个）\n' "$n_scan" "$n_git"
  return 0
}

run_coverage() {
  local out_dir="${ROOT_DIR}/target/coverage"
  local regex
  # TG-5：构造失败（空分支）必须**阻断门禁**，不得落入「空集」分支而继续（那会把假绿当通过）
  regex="$(coverage_ignore_regex)" || {
    printf 'coverage: **fail-closed**：排除清单非法（见上）→ FAIL\n'
    return 1
  }
  rm -rf "$out_dir"
  mkdir -p "$out_dir"
  printf 'coverage: 排除清单有效正则 = [%s]（载体 scripts/coverage-ignore.txt；Issue #4 §4.4）\n' "${regex:-<空>}"
  if [ -n "$regex" ]; then
    cargo llvm-cov --workspace --lib --tests --html --output-dir "$out_dir" --ignore-filename-regex "$regex" || return 1
  else
    printf 'coverage: 排除清单为空集 → 不传 --ignore-filename-regex（避免空正则匹配全部文件）\n'
    cargo llvm-cov --workspace --lib --tests --html --output-dir "$out_dir" || return 1
  fi
  if [ ! -f "${out_dir}/html/index.html" ]; then
    printf 'coverage: 报告未落盘（期望 %s/html/index.html）\n' "$out_dir"
    return 1
  fi
  printf 'coverage: 报告已落盘 target/coverage/html/index.html\n'
  # 汇总数字打印（用 --workspace --lib --tests 确保与阈值数据同源；report 读 stale profraw）
  cargo llvm-cov --workspace --lib --tests report --summary-only 2>/dev/null || printf 'coverage: 警告：汇总数字打印失败\n'
  # TG-4：阈值强制 + 缺仪器 fail-closed（取代原"报告落盘即通过"）
  coverage_enforce_thresholds "$regex" || return 1
  if rustc --version 2>/dev/null | grep -q nightly; then
    printf 'coverage: 工具链为 nightly，可用 --branch 取分支覆盖（本门禁默认不加该参数）\n'
  else
    printf 'coverage: 提示：当前工具链非 nightly，**分支覆盖数据不可用**（-Z coverage-options=branch 仅 nightly）\n'
    printf '          → 本门禁只产出 行/区域/函数 覆盖；分支阈值口径待业主裁定（Issue #4 风险记录）\n'
  fi
  "${SCRIPT_DIR}/check-coverage-ignore.sh" || return 1
  return 0
}

probe_conformance() {
  local missing=0 case_dir="${ROOT_DIR}/crates/protocol/tests/conformance" n
  for n in 1 2 3 4 5 6; do
    if ! find "$case_dir" -type f -name "c-${n}-*.rs" 2>/dev/null | head -n 1 | grep -q .; then
      printf '一致性用例 C-%s 缺失（约定路径：crates/protocol/tests/conformance/c-%s-*.rs）\n' "$n" "$n"
      missing=1
    fi
  done
  [ "$missing" -eq 0 ] || return 1
  printf '一致性用例集 C-1~C-6 齐备（crates/protocol/tests/conformance/）\n'
  return 0
}

run_conformance() {
  cargo test --workspace --test conformance
}

probe_smoke() {
  if [ -x "${SCRIPT_DIR}/smoke.sh" ]; then
    printf '冒烟脚本存在：scripts/smoke.sh\n'
    return 0
  fi
  printf '冒烟脚本缺失：scripts/smoke.sh（须实现 Epic §4.11 的冒烟断言点）\n'
  return 1
}

run_smoke() {
  "${SCRIPT_DIR}/smoke.sh"
}

probe_perf() {
  local missing=0
  if [ ! -x "${SCRIPT_DIR}/perf.sh" ]; then
    printf '测量 harness 入口缺失：scripts/perf.sh\n'
    missing=1
  fi
  if ! dir_has_files "bench"; then
    printf '四类指标 harness 目录缺失或为空：bench/（首事件延迟 / 事件吞吐 / 取消时效 / 并发客户端，Epic §4.11）\n'
    missing=1
  fi
  [ "$missing" -eq 0 ] || return 1
  printf '测量 harness 齐备：scripts/perf.sh + bench/\n'
  return 0
}

run_perf() {
  "${SCRIPT_DIR}/perf.sh"
}

probe_e2e() {
  local missing=0
  if [ ! -x "${SCRIPT_DIR}/e2e.sh" ]; then
    printf '端到端脚本缺失：scripts/e2e.sh\n'
    missing=1
  fi
  if ! dir_has_files "tests/e2e"; then
    printf '端到端用例目录缺失或为空：tests/e2e/（须含目标文件 diff 断言）\n'
    missing=1
  fi
  [ "$missing" -eq 0 ] || return 1
  printf '端到端资产齐备：scripts/e2e.sh + tests/e2e/\n'
  return 0
}

run_e2e() {
  "${SCRIPT_DIR}/e2e.sh"
}

probe_ci_check() {
  printf '无需外部产物（gate.sh 自带固定检查）\n'
  return 0
}

run_ci_check() {
  local rc=0 spec path label spec_list
  printf 'ci-check: 7 类已知 CI 路径逐一断言不存在（Issue #4 AC-5 / R1）\n'
  spec_list=".github/workflows|1/7 .gitlab-ci.yml|2/7 .circleci|3/7 .travis.yml|4/7 azure-pipelines.yml|5/7 .buildkite|6/7 Jenkinsfile|7/7 .azure-pipelines.yml|变体"
  for spec in $spec_list; do
    path="${spec%%|*}"
    label="${spec##*|}"
    if [ -e "${ROOT_DIR}/${path}" ]; then
      printf '  [FAIL] 存在 CI 配置：%s（%s）→ 违反 R1（禁止 GitHub Actions / 任何托管 CI）\n' "$path" "$label"
      rc=1
    else
      printf '  [ OK ] 不存在：%s（%s）\n' "$path" "$label"
    fi
  done

  printf 'allow 清单检查（Issue #4 §4.5：骨架期允许，M1a 收口时必须为空）\n'
  local rs_files allow_count=0 todo_count=0 unpaired=0 f has_allow has_todo
  rs_files="$(git ls-files -co --exclude-standard -- '*.rs' 2>/dev/null | sort)"
  if [ -z "$rs_files" ]; then
    rs_files="$(find . -name '*.rs' -not -path './target/*' -not -path './.git/*' -not -path './.pi/*' 2>/dev/null | sed -e 's|^\./||' | sort)"
  fi
  # S7 finding #1（minor）修复：两级来源皆空 → fail-closed（防 strict 模式空转假绿）
  if [ -z "$rs_files" ]; then
    printf '  [FAIL] 未发现任何 .rs 文件（清单来源异常：git ls-files 与 find 均为空）→ fail-closed\n'
    rc=1
  fi
  while IFS= read -r f; do
    [ -n "$f" ] || continue
    has_allow=0
    has_todo=0
    # 属性侧：**锚定为真实属性行**（Issue #67 · TT-5 修法；§18 假阳回归锁）。
    #   原实现用**未锚定子串** `grep -q -F` ⇒ **文档注释里“提到”该字符串**也会被当成真属性。
    #   实测假阳：`crates/protocol/src/lib.rs:9` 的注释（TT-2 删属性时留下的说明）⇒ has_allow=1
    #   而无 TODO ⇒ 误判“标注不成对” ⇒ 干净树上 ci-check rc=1（§18 已登记）。
    grep -qE '^[[:space:]]*#!\[allow\(dead_code\)\]' "$f" && has_allow=1
    # TODO 侧：**保持子串匹配（故意不锚定）** —— `TODO(remove-allow)` 本身就是**注释约定**，
    #   其载体是任意注释形式（`//` / `//!` / `///` 前缀 + 续行），不构成可锚定的代码构造；
    #   硬把两侧做成“对称锚定”会**漏检**合法的配对标记 ⇒ 削弱 M1a 收口判据。
    grep -q -F 'TODO(remove-allow)' "$f" && has_todo=1
    if [ "$has_allow" -eq 1 ]; then
      allow_count=$((allow_count + 1))
      printf '  ALLOW-LIST  %s\n' "$f"
    fi
    [ "$has_todo" -eq 1 ] && todo_count=$((todo_count + 1))
    if [ "$has_allow" -ne "$has_todo" ]; then
      unpaired=$((unpaired + 1))
      printf '  [FAIL] 标注不成对：%s（#![allow(dead_code)]=%s / TODO(remove-allow)=%s）\n' "$f" "$has_allow" "$has_todo"
      rc=1
    fi
  done <<EOF
${rs_files}
EOF
  printf '  ALLOW-LIST  files=%s  todo_marker=%s  unpaired=%s\n' "$allow_count" "$todo_count" "$unpaired"
  if [ "${GATE_ALLOW_LIST_STRICT:-0}" = "1" ] && [ "$allow_count" -ne 0 ]; then
    printf '  [FAIL] GATE_ALLOW_LIST_STRICT=1：allow 清单必须为空（M1a 收口判据，Issue #4 §4.5）\n'
    rc=1
  else
    printf '  ALLOW-LIST  status=informational（设 GATE_ALLOW_LIST_STRICT=1 可强制为空）\n'
  fi
  return "$rc"
}

# -------------------------------------------------------------------- 调度器
probe_standard() {
  local map="${STANDARD_MAP:-${ROOT_DIR}/scripts/standard-map.txt}" chk="${ROOT_DIR}/scripts/check-standard-drift.sh" n
  [ -f "$map" ] || {
    printf '缺少映射表 scripts/standard-map.txt\n'
    return 1
  }
  [ -s "$map" ] || {
    printf '映射表为空 scripts/standard-map.txt\n'
    return 1
  }
  [ -x "$chk" ] || {
    printf '漂移检查脚本不可执行 scripts/check-standard-drift.sh\n'
    return 1
  }
  # #57 AC-4：静态守卫必须存在且可执行（防静默删除）
  [ -x "${ROOT_DIR}/scripts/check-no-global-writes.sh" ] || {
    printf '静态守卫不可执行 scripts/check-no-global-writes.sh（#57 AC-4）\n'
    return 1
  }
  n="$(grep -cvE '^[[:space:]]*(#|$)' "$map" || true)"
  if [ "${n:-0}" -lt 1 ]; then
    printf '映射表无有效条目 → fail-closed\n'
    return 1
  fi
  printf '映射条目 %s 条；全局目录 %s\n' "$n" "${PI_AGENT_DIR:-$HOME/.pi/agent}"
  return 0
}

run_standard() {
  # M1（S7）：漂移检查的覆盖数必须等于映射条目数，否则 fail-closed
  # （防"末行被静默跳过 → probe 说有 N 条、实际只查 N-1 个"的假绿）
  local map expect out rc got
  map="${STANDARD_MAP:-${ROOT_DIR}/scripts/standard-map.txt}"
  expect="$(grep -cvE '^[[:space:]]*(#|$)' "$map" || true)"
  out="$("${ROOT_DIR}/scripts/check-standard-drift.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  [ "$rc" -eq 0 ] || return "$rc"
  got="$(printf '%s\n' "$out" | sed -n 's/.*OK（\([0-9]*\) 个文件.*/\1/p')"
  if [ "${got:-}" != "${expect:-}" ]; then
    printf '  [FAIL] 覆盖数不一致：映射条目 %s，实际检查 %s → fail-closed\n' "${expect:-?}" "${got:-?}"
    return 1
  fi
  # #57 AC-4：静态守卫（不写全局标准目录）——退出码语义 0/1/2，任一非 0 即门禁失败
  out="$("${ROOT_DIR}/scripts/check-no-global-writes.sh" 2>&1)"
  rc=$?
  printf '%s\n' "$out"
  [ "$rc" -eq 0 ] || return "$rc"
  return 0
}

probe_locale_robust() {
  local s="${SCRIPT_DIR}/check-locale-robust.sh"
  if [ ! -f "$s" ]; then
    printf '门禁脚本缺失：scripts/check-locale-robust.sh（Issue #43；须含扫描器 + 负例，且自身在扫描范围内）\n'
    return 1
  fi
  printf '门禁脚本就绪：scripts/check-locale-robust.sh（扫描器含自身、不豁免；含负例自测）\n'
  return 0
}

run_locale_robust() {
  bash "${SCRIPT_DIR}/check-locale-robust.sh"
}

probe_mapping() {
  local s="${SCRIPT_DIR}/check-ac-tc-mapping.sh"
  if [ ! -f "$s" ]; then
    printf '门禁脚本缺失：scripts/check-ac-tc-mapping.sh（T11 #84；AC-9-2）\n'
    return 1
  fi
  printf '门禁脚本就绪：scripts/check-ac-tc-mapping.sh（每 AC ≥1 用例 + 负例自检）\n'
  return 0
}

run_mapping() {
  bash "${SCRIPT_DIR}/check-ac-tc-mapping.sh"
}

execute_gate() {
  local gate="$1" fn_id probe_out probe_rc
  fn_id="${gate//-/_}"
  probe_out="$(probe_${fn_id})"
  probe_rc=$?

  if [ "$probe_rc" -ne 0 ]; then
    NOT_IMPLEMENTED=$((NOT_IMPLEMENTED + 1))
    printf 'NOT IMPLEMENTED: %s 缺失: %s\n' "$gate" "$(gate_criteria "$gate")"
    if [ -n "$probe_out" ]; then
      printf '%s\n' "$probe_out" | while IFS= read -r line; do
        printf '  - 缺失项: %s\n' "$line"
      done
    fi
    printf '  判据来源: Issue #4 §4.3；测量规格唯一真相源: Epic #3 §4.11\n'
    return 1
  fi

  if [ -n "$probe_out" ]; then
    printf '%s\n' "$probe_out" | while IFS= read -r line; do
      printf '  · %s\n' "$line"
    done
  fi
  printf '[RUN ] %s（判据已满足）\n' "$gate"
  if "run_${fn_id}"; then
    PASSED=$((PASSED + 1))
    printf '[PASS] %s\n' "$gate"
    return 0
  fi
  FAILED=$((FAILED + 1))
  printf '[FAIL] %s（判据已满足但执行失败，与 not_implemented 区分）\n' "$gate"
  return 1
}

print_summary() {
  printf 'GATE SUMMARY  passed=%s failed=%s not_implemented=%s\n' "$PASSED" "$FAILED" "$NOT_IMPLEMENTED"
}

summary_exit_code() {
  if [ "$FAILED" -ne 0 ] || [ "$NOT_IMPLEMENTED" -ne 0 ]; then
    return 1
  fi
  return 0
}

run_all() {
  local gate total
  for gate in $GATES_ALL; do
    execute_gate "$gate"
  done
  total=$((PASSED + FAILED + NOT_IMPLEMENTED))
  if [ "$total" -ne "$EXPECTED_GATE_COUNT" ]; then
    printf 'gate.sh 内部一致性失败：实际执行 %s 个门禁，期望 %s 个 → fail-closed\n' "$total" "$EXPECTED_GATE_COUNT"
    print_summary
    return 2
  fi
  print_summary
  summary_exit_code
}

run_one() {
  execute_gate "$1"
  print_summary
  summary_exit_code
}

case "${1:-}" in
all)
  run_all
  exit $?
  ;;
unit | coverage | conformance | smoke | perf | e2e | ci-check | standard | locale-robust)
  run_one "$1"
  exit $?
  ;;
'' | -h | --help)
  usage
  exit 2
  ;;
*)
  printf 'gate.sh: 未知子命令: %s\n\n' "$1"
  usage
  exit 2
  ;;
esac
