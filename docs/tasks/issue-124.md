# Issue #124 台账 —— epic(cli): CLI 面补全

> 远端真源：[GitHub #124](https://github.com/soxbot/soxbot-core/issues/124)（2026-10-05 立案）。
> 本台账按 R5 补建，内容逐条溯源 `docs/tasks/fastlane.md`（:195–:236）与 Issue 评论（11 条，止 2026-10-06）。

## 1. 目标（立案口径）

合同 `cli-surface.md` §6 承诺 M1a 约 40 参数，`args.rs` 实测只认 13 项；无 `--help`。
目标：每一项合同条目有唯一去处（实现 / 显式改期限）、帮助与解析真源机械同源、既有面零回归。

## 2. 里程碑与执行记录

| 里程碑 | 内容 | 提交/证据 | 状态 |
|---|---|---|---|
| CLI-1 | 合同 §6 机械对账（已实现 19 / 未实现 33），差异表回写 §6.1 | fastlane :195 | ✅ |
| CLI-2 | `help.rs` 单一真源表 + `-h/--help` + 子命令帮助 + AC-9 防漂移断言（负例已验：注入 `--zzz-fake` ⇒ 精确失败） | fastlane :195 | ✅ |
| CLI-3 | 模型面 6 旗（`--provider/--model/--thinking/--api-key/--models/--advisor`）+ `--list-models`；fail-silent bug 修复；`--thinking` 端到端缺口立案 #126（后已关闭） | fastlane :196 | ✅ |
| CLI-4 | 会话面 8 旗 + 冲突规则单一真源 `SessionFlags::plan()`；11 项 exit code 真机全验；覆盖率回落如实登记（95.13→95.01） | fastlane :202–:204 | ✅ |
| CLI-5 | `--system-prompt`/`--append-system-prompt`/`-nc`（text\|path 口径业主裁定）；`/view-prompt` 展示即实发 | fastlane :222–:225 | ✅ |
| CLI-6 | 工具选择 4 旗；判定收 `RolePolicy::allows` 单点（黑名单最后生效）；真机验证请求面真收窄 | fastlane :226 | ✅ |
| CLI-7 | `--theme/--use-theme/--no-themes/--verbose/--offline/--tui-mode`；`--use-theme`=别名（同槽不一致 fail-loud）；`--tui-mode` 缺省经 D-60 翻转 fullscreen | fastlane :227–:231 | ✅ |
| CLI-8 附录 | `--`（结束选项解析，作用域 `-p` 面） | fastlane :232 | ✅ |
| CLI-8 本体 | `--runtime/--runtime-url` —— **业主裁定 (b) 后置 T12**（daemon 无 Run 通道，`server.rs` 对 Run* 结构化 UNSUPPORTED；与 M7 `/attach` 一起规划） | fastlane :236；Issue 评论 2026-10-06 | ⏸ 后置（裁定前提 2026-11-02 复核仍成立） |
| CLI-9 | `-e/--extension`/`-ne`、`--prompt-template` —— 挂起；合同期限已显式登记（cli-surface.md :169）。依赖 #123 已关闭（ADR-020：声明式方向，F-7 权限声明先行） | Issue 正文 §4.2；#123 关闭 2026-10-06 | ⏸ 挂起（登记完备） |

## 3. 验收标准核验（AC-1..9）

| AC | 判据 | 核验 |
|---|---|---|
| AC-1 | 对账无未登记差异 | ✅ §6.1 回写 + 全部改期限项登记（CLI-8 本体→T12、CLI-9→#123 线） |
| AC-2 | `--help` 可用且覆盖全部旗标 | 机械断言 `help_covers_every_parser_flag` + `parser_scan_is_not_vacuous` 在树，unit 随门禁跑 |
| AC-3 | 模型面生效 + fail-loud | ✅ `cli3_*` 测试组 + 真机 401 覆盖优先实证 |
| AC-4 | 会话面语义 + exit code | ✅ `cli4_*` 测试组 + 11 项真机 exit code 全验 |
| AC-5 | 提示面增减 + `-nc` 可见禁用 | ✅ `cli5_*`（runtime 侧覆盖禁用可见性断言）+ 端到端暗号实证 |
| AC-6 | 工具面同源收窄 | ✅ `cli6_*` + 真机（模型明说工具被收窄） |
| AC-7 | 界面面生效 + `--offline` | ✅ `cli7*` 表驱动（32 组旗×面）+ `--verbose --offline` 真机 |
| AC-8 | `gate.sh all` 与基线一致 | ✅ 2026-11-02 Epic 收口全量门禁 10/10 绿（#170 收口批，failed=0） |
| AC-9 | 帮助与真源逐项一致 | ✅ AC-9 机械断言在树（扫描 args.rs 非测试段，漏登记即红） |

## 4. 遗留与后续

1. **CLI-8 本体**：随 T12（daemon Run 通道）立项时一并做；旗面不预建（业主裁定 (b)）。
2. **CLI-9**：待 ADR-020 线 F-1/F-3 落地后开工；合同期限已登记，不阻塞本 Epic 收口。
3. **T3 欠账（流程）**：子 Issue 从未拆分，CLI-2..8 直落本 Epic 完成——按既成事实登记，不补拆。
4. **流程欠账（本台账）**：2026-11-02 收口前 R5 台账缺失，补建于本日（溯源 fastlane，无事实改写）。

## 5. 收口

- 2026-11-02：工程面全部收口（CLI-1..7 + CLI-8 附录；后置/挂起项登记完备）。
- 2026-11-02：业主批准收口，`gh issue close 124` 附收口摘要（工程面收口范围 + 两项显式改期限依据 + 11-02 机械复核证据）；本条即 Checklist §8「业主批准收口」的执行留痕。
