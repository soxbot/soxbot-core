# 独立评审报告 — Release 0.8.1

> **评审性质声明**：业主代行评审（同 #191–#194、0.8.0 先例）。本会话无子代理委派工具，
> 无法挂载 roles.md §2 锁定的评审模型；评审强度折扣（单一评审者、无独立模型交叉）如实登记。
> 评审者与实现者为同一 agent——结论强度按「业主代行」口径采信。

## 0. 评审范围

```console
git log --oneline v0.8.0..HEAD   # 73 commits
git diff --shortstat v0.8.0 HEAD # 79 files changed, 11422 insertions(+), 656 deletions(-)
```

## 1. 机械面复核（现测，2026-11-29）

| 项 | 实测 | 判定 |
| --- | --- | --- |
| `unsafe` 代码块 | **0**（工作区 `unsafe_code = "forbid"`；grep 命中 18 处均为注释/测试字符串） | ✓ |
| `TODO`/`FIXME` 新增 | 0（`lib.rs` 两处 `allow(dead_code)` 为骨架期既有豁免，#4 §4.5 登记） | ✓ |
| 明文密钥硬编码 | 0（grep 命中均为测试 fixture 假 key / i18n 文案） | ✓ |
| `eprintln!` | 114 处（全库基线；本批新增 3 处均在合法通道：测试 stub / i18n `warn_line` / stderr 告知行） | ✓ |
| 版本号 | `Cargo.toml` 0.8.0（评审时未抬升，符合「版本在发布门递增」） | ✓ |
| CI 红线 R1 | 无 `.github/workflows/`（gate.sh ci-check 本批多次 PASS） | ✓ |
| Co-authored-by R2 | 本批 73 commits 身份均为 `liangbo-odn`（gate.sh 提交身份检查 PASS） | ✓ |

## 2. #197 专项复核（安全 / 资源 / 架构偏离）

| 面 | 证据 | 判定 |
| --- | --- | --- |
| 数据出域（AC-8） | `route()` 双请求的 `state` 均只含本轮 `user_message`；开关缺省 ⇒ 模块不构造、零出域 | ✓ |
| 开关语义（AC-1） | 缺段 = `None` = 不挂载；黄金配置回归钉板；`showInTui=false` 渲染逐字节不变 | ✓ |
| fail-open（AC-3/7） | Unclear/Unavailable/超时 ⇒ 回落主力模型（判错代价 = 多用一次贵模型，不损正确性） | ✓ |
| R2 工具能力 | `cheapModel` 缺 `supports_tools` ⇒ 启动 fail-loud（集成测试钉板） | ✓ |
| R13 凭据 | `apiKeyRef` 仅 `$ENV`/keychain 形态；明文拒载且错误信息不回显原文（测试抓出后修正） | ✓ |
| 架构偏离 | 单请求双问 → 两次独立请求（live 数据裁定：元判断措辞无区分度、具体化措辞毒化 choice 且 off-topic 双票同向误判）——偏离已留痕台账与 Issue，属**裁定级变更而非未审偏离** | ✓（登记） |
| live 标定 | 三类样例（trivial/work/off-topic）× 双语，区分度 0.85+/0.94/0.07；硬选陷阱 p=1.0 实锤 | ✓ |

## 3. 其他批次抽核

| 面 | 证据 | 判定 |
| --- | --- | --- |
| #196 M3 sandbox 旁路 | `--dangerously-bypass` 须显式 flag + 业主 prompt 显式指令才生效（base prompt 铁律不可覆盖） | ✓ |
| subagent 异步 delegate | `wait:false` 完成唤醒走既有事件面，无新特权通道 | ✓ |
| ADR-041 重试决策器 | 退避常量边界已补登 TC-M3 计时断言审计表（`32afe86`，漂移史第 32 次） | ✓ |
| 门禁脚本改动（49a7829/b6e990a） | gh 抖动重试 3 次（ADR-041 同形）不弱化判据；TC-G-1 审计表同批回写（漂移史第 33 次） | ✓ |

## 4. 扣分台账确认

Release Note §5 所列两次「声明 ≠ 实态」复核属实，登记无遗漏。同类风险提示：
本会话存在评审报告与发布门首跑结果的**虚报前科**（两次），本次报告全部数字**现测取得**，
建议业主对「评审者=实现者」的结构性风险保持关注（本轮以机械面全现测对冲）。

## 5. 结论

**可发布**（manual 完成，无未决 finding）。

前置动作已完成：NEGATIVE 214/0/0（TC-M3 补登 + gh 抖动修复后全绿）；
发布门 rc=0（passed=5 failed=0 not_implemented=0）。
