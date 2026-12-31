#!/usr/bin/env bash
# e2e gate 入口（T13 #85）：端到端用例聚合 + 目标文件 diff 断言。
#   无参 / --self-check：静态校验用例登记齐备（gate 用，零成本，不调云）
#   --real              ：真云执行（需 SOXBOT_API_KEY；每用例独立 SOXBOT_HOME 隔离）
# 用例目录：tests/e2e/（登记与步骤：tests/e2e/README.md）
set -u -o pipefail
SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "${SCRIPT_DIR}/.." && pwd)"
CASES_DIR="${ROOT_DIR}/tests/e2e"

self_check() {
  local fails=0
  # 用例登记齐备
  [ -f "${CASES_DIR}/README.md" ] || { printf 'e2e: 缺 tests/e2e/README.md（用例登记）\n'; fails=1; }
  [ -f "${CASES_DIR}/case-tc-ac7-2-init-usable.sh" ] || { printf 'e2e: 缺 TC-AC7-2 用例（--init 可用）\n'; fails=1; }
  [ -f "${CASES_DIR}/case-file-edit-diff.sh" ] || { printf 'e2e: 缺文件委托用例（目标文件 diff 断言）\n'; fails=1; }
  # #152 T6：mock-hang 四面用例 + 注入器在位
  [ -f "${CASES_DIR}/case-tc-ac12-mock-hang.sh" ] || { printf 'e2e: 缺 TC-AC12-1 用例（mock-hang 四面）\n'; fails=1; }
  [ -f "${CASES_DIR}/mock-provider.py" ] || { printf 'e2e: 缺 mock-provider.py（异常网关注入器）\n'; fails=1; }
  # ADR-030：provenance 边界 e2e 用例 + 工具调用 mock 在位
  [ -f "${CASES_DIR}/case-adr030-provenance.sh" ] || { printf 'e2e: 缺 ADR-030 provenance 用例（工具输出包边界）\n'; fails=1; }
  [ -f "${CASES_DIR}/mock-tool-call.py" ] || { printf 'e2e: 缺 mock-tool-call.py（工具调用场景注入器）\n'; fails=1; }
  # ADR-031 TC-5：bash_bg 后台任务端到端唤醒 e2e + mock bg-task 在位
  [ -f "${CASES_DIR}/case-tc5-bg-wake.sh" ] || { printf 'e2e: 缺 TC-5 用例（bash_bg 后台唤醒）\n'; fails=1; }
  [ -f "${CASES_DIR}/mock-bg-task.py" ] || { printf 'e2e: 缺 mock-bg-task.py（bash_bg 场景注入器）\n'; fails=1; }
  # 方案A item 4：fullscreen 虚拟终端 e2e + vt100 回放器 + mock canned 场景在位
  [ -f "${CASES_DIR}/case-tui-fullscreen-vt100.sh" ] || { printf 'e2e: 缺 fullscreen vt100 用例（方案A item 4）\n'; fails=1; }
  [ -f "${CASES_DIR}/vt100-replay.py" ] || { printf 'e2e: 缺 vt100-replay.py（虚拟终端回放器）\n'; fails=1; }
  grep -q 'canned' "${CASES_DIR}/mock-provider.py" 2>/dev/null || { printf 'e2e: mock-provider.py 缺 canned 场景\n'; fails=1; }
  # 渲染画廊（业主 2026-10-28：每种段落真实渲染一遍供人眼验证 + 机械锚点防退化）
  [ -f "${CASES_DIR}/case-render-gallery.sh" ] || { printf 'e2e: 缺渲染画廊用例（--render-gallery）\n'; fails=1; }
  # onboard 向导（plan-onboard-provider-login S1）：PTY 三步 + 非交互拒绝
  [ -f "${CASES_DIR}/case-onboard-pty.sh" ] || { printf 'e2e: 缺 onboard 向导用例（case-onboard-pty.sh）\n'; fails=1; }
  # 首跑引导（S6）：裸 soxbot 自动进向导 → 直接进 TUI；取消不闪屏不写盘
  [ -f "${CASES_DIR}/case-s6-first-run-onboard.sh" ] || { printf 'e2e: 缺首跑引导用例（case-s6-first-run-onboard.sh）\n'; fails=1; }
  # 审批面板（业主 2026-12）：输入框上方横排三按钮（vt100 回放断言）
  [ -f "${CASES_DIR}/case-approval-panel-vt100.sh" ] || { printf 'e2e: 缺审批面板用例（case-approval-panel-vt100.sh）\n'; fails=1; }
  # **#232 AC-7**：执行核在 daemon 进程内（客户端被杀不影响 —— attach 路径 e2e）
  [ -f "${CASES_DIR}/case-tc-ac7-1-daemon-core.sh" ] || { printf 'e2e: 缺 TC-AC7-1 用例（执行核在 daemon 内）\n'; fails=1; }
  # **#232 M4**：`--runtime-mode protocol` 下 TUI 经 daemon 跑通一轮（PTY + 会话库断言）
  [ -f "${CASES_DIR}/case-tc-ac7-2-tui-protocol-mode.sh" ] || { printf 'e2e: 缺 TC-AC7-2 用例（protocol 模式 TUI）\n'; fails=1; }
  # **#232 AC-7 另一半**：杀 TUI 后 run 在 daemon 内继续到终态
  [ -f "${CASES_DIR}/case-tc-ac7-3-kill-tui-run-continues.sh" ] || { printf 'e2e: 缺 TC-AC7-3 用例（杀 TUI run 继续）\n'; fails=1; }
  # **#232 AC-7 第三句**：重开客户端经 `EventsResume` 补齐（真 daemon 集成测试，非 shell 用例）
  [ -f "${ROOT_DIR}/crates/cli/tests/ac7_events_resume_backfill.rs" ] || { printf 'e2e: 缺 TC-AC7-4 用例（重开客户端 EventsResume 补齐）\n'; fails=1; }
  # **#232 AC-7 第三句的 e2e 形态**：杀 TUI 后重开 TUI，屏上能看到那一轮
  [ -f "${CASES_DIR}/case-tc-ac7-4-reopen-tui-shows-history.sh" ] || { printf 'e2e: 缺 TC-AC7-4 e2e 用例（重开 TUI 显示那一轮）\n'; fails=1; }
  # diff 断言结构：文件委托用例必须含「目标文件 diff」断言标记
  if [ -f "${CASES_DIR}/case-file-edit-diff.sh" ] && ! grep -q 'E2E_ASSERT_FILE_DIFF' "${CASES_DIR}/case-file-edit-diff.sh"; then
    printf 'e2e: case-file-edit-diff.sh 缺 E2E_ASSERT_FILE_DIFF 断言\n'
    fails=1
  fi
  # 真机走查手册（TC-AC6/并发客户端）在 docs
  [ -f "${ROOT_DIR}/docs/design/e2e-walkthrough.md" ] || { printf 'e2e: 缺 docs/design/e2e-walkthrough.md（真机走查手册）\n'; fails=1; }
  if [ "${fails}" -eq 0 ]; then
    printf 'e2e: 用例登记齐备 + diff 断言结构在位 + 走查手册就绪（自检）✓\n'
    return 0
  fi
  return 1
}

real_run() {
  if [ -z "${SOXBOT_API_KEY:-}" ]; then
    printf 'e2e: SOXBOT_API_KEY 未设置——真云执行需要凭证（fail-closed，不伪造结果）\n'
    exit 3
  fi
  local rc=0
  for c in case-tc-ac7-2-init-usable.sh case-file-edit-diff.sh; do
    printf '[e2e] %s\n' "${c}"
    bash "${CASES_DIR}/${c}" || rc=1
  done
  if [ "${rc}" -eq 0 ]; then
    printf '[e2e] 真云用例全部通过 ✓\n'
  else
    printf '[e2e] 存在失败用例 → FAIL\n'
  fi
  return "${rc}"
}

# #152 T6（TC-AC12-1）：mock-hang 四面一致性 e2e（本地可跑，不需凭证，不依赖托管 CI）。
mock_hang_run() {
  printf '[e2e] case-tc-ac12-mock-hang.sh（四面：-p/json/rpc/TUI；mock banner 场景）\n'
  bash "${CASES_DIR}/case-tc-ac12-mock-hang.sh"
}

# ADR-030（provenance）：工具输出包边界 e2e（本地可跑，不需凭证，不依赖托管 CI）。
adr030_run() {
  printf '[e2e] case-adr030-provenance.sh（ADR-030：工具输出包边界；mock tool-call 场景）\n'
  bash "${CASES_DIR}/case-adr030-provenance.sh"
}

# ADR-031 TC-5（bash_bg 唤醒）：后台任务端到端 e2e（本地可跑，不需凭证，不依赖托管 CI）。
tc5_run() {
  printf '[e2e] case-tc5-bg-wake.sh（ADR-031 TC-5：bash_bg 后台唤醒；mock bg-task 场景）\n'
  bash "${CASES_DIR}/case-tc5-bg-wake.sh"
}

# 方案A item 4：fullscreen TUI 虚拟终端断言（本地可跑，不需凭证，不依赖托管 CI）。
vt100_run() {
  printf '[e2e] case-tui-fullscreen-vt100.sh（方案A item 4：fullscreen 自绘屏 + 退出 dump 虚拟终端断言）\n'
  bash "${CASES_DIR}/case-tui-fullscreen-vt100.sh"
}

# 渲染画廊：全段落类型真实渲染 + 机械锚点断言（本地可跑，不需凭证，纯 stdout 直出）。
gallery_run() {
  printf '[e2e] case-render-gallery.sh（渲染画廊：18 节段落覆盖 + 降级/宽度/ANSI 断言）\n'
  bash "${CASES_DIR}/case-render-gallery.sh"
}

# onboard 向导：PTY 三步走完 + 非交互拒绝（本地可跑，不需凭证）。
onboard_run() {
  printf '[e2e] case-onboard-pty.sh（onboard 向导：PTY 三步 + 非交互拒绝）\n'
  bash "${CASES_DIR}/case-onboard-pty.sh"
}

# 首跑引导（S6）：裸 `soxbot` 自动进向导，完成即进 TUI；取消分支不闪屏不写盘。
s6_run() {
  printf '[e2e] case-s6-first-run-onboard.sh（首跑向导 → 直接进 TUI；取消不闪屏）\n'
  bash "${CASES_DIR}/case-s6-first-run-onboard.sh"
}

approval_run() {
  printf '[e2e] case-approval-panel-vt100.sh（审批面板：输入框上方横排三按钮）\n'
  bash "${CASES_DIR}/case-approval-panel-vt100.sh"
}

case "${1:-}" in
  ""|--self-check) self_check ;;
  --real) real_run ;;
  --mock-hang) mock_hang_run ;;
  --adr030) adr030_run ;;
  --tc5) tc5_run ;;
  --vt100) vt100_run ;;
  --gallery) gallery_run ;;
  --onboard) onboard_run ;;
  --s6) s6_run ;;
  --approval-panel) approval_run ;;
  *) printf '用法：e2e.sh [--self-check|--real|--mock-hang|--adr030|--tc5|--vt100|--gallery|--onboard|--s6|--approval-panel]\n' >&2; exit 2 ;;
esac
