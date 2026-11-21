# evidence-plan-bash-smoke — ADR-044 M2-C 真机冒烟

- 日期：2026-11-21 · commit `143f6ff` · Issue #190
- 环境：PTY（`--tui-mode regular`），`SOXBOT_HOME=/tmp/soxbot-alias-smoke`（复用里程碑 A 初始化环境），无 API key
- 方式：`smoke_plan_bash_pty.py`（winsize 必设 / 先输入后读 / Ctrl-U 清行 / 双 Ctrl-C 退出——沿 evidence-mode-smoke 教训）

## 结果：6/6 PASS

| # | 场景 | 判据 | 结果 |
|---|------|------|------|
| 1 | `/plan` 切换 | 回显 `会话模式：normal → plan（下一回合生效）` | PASS |
| 2 | `/status` | 模式行 `模式：plan` | PASS |
| 3 | `/view-prompt` | 层 6 模式段含 M2-B 白名单文案（`Session mode: PLAN` + `allowlist`/`read-only commands`） | PASS |
| 4 | `/plan off` | 回显 `plan → normal` | PASS |
| 5 | `/status` | `模式：normal`（off 生效） | PASS |
| 6 | `/pl` 补全 | 补全含 `/plan` | PASS |

## 口径说明（与 M1 冒烟一致）

- **bash 工具的真实执行/拒绝行为不在本冒烟口径内**：无 API key 无法驱动模型回合发起工具调用。该行为由单测双重覆盖：
  - 判定函数：`bash_assess::tests::adr044_plan_bash_allowlist`（层一只读/写类/层二 flag 全向量，711 绿）；
  - 执行面围栏：`registry::tests::adr044_plan_mode_bash_allowlist_wiring`（放行/层一拒/层二拒 + 请求面 bash 保留 + fs_write 仍裁出）。
- ③ 的证据价值：`/view-prompt` 此前（#186 遗留）对视图链硬编码 `Normal`，plan 开启时视图仍显示旧文案——本轮修复为 mode_cell 真值（`system_prompt_view_with` 加 `mode` 参数，「展示即实发」），冒烟 PASS 即修复实证。

## 冒烟过程发现的缺陷（已修）

`/view-prompt` 模式真值缺失（#186 接线遗漏）：视图链 `system_prompt_view_with` 缺 `mode` 参数、`SA::ViewPrompt` 未传 cell。真机冒烟 ③ 抓出，同 commit 修复（runtime + cli + 2 处 runtime 测试）。

## 教训（复用登记）

- `read_all` 读窗不得「读到即续期」：`/view-prompt` 23k 输出持续到达会拖死读窗（曾致脚本 120s 超时）；改总时长硬上限。
- PTY 冒烟中长输出命令的判定要在读窗内完成，读窗大小按输出量级设定。
