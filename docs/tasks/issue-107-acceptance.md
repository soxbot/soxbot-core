# #107 批 B 验收报告（S6）

- 验收人：主代理**代行**（pi-subagents 车道回归未解除——与批 A 及 #99–#101 同口径，偏离已登记）
- 日期：2026-10-09 · 基线：分支 `feat/107-subcommand-skills` HEAD `9805b75`（S4 `1ffa2ca` + T1 `034efa5`/T2 `75a1ece`/T3 `28393c8`/T4 `74696dc`/T5 `8b71478`/T6 `9805b75`，style `a1c709e`/`8914c74`）
- 裁定结果：**A− 90/100**（通过线 B−=75；准予进入 S7 PR 评审）

## 一、批级 AC 逐条核验（S4 定稿五条）

| AC | 内容 | 证据 | 判定 |
| --- | --- | --- | --- |
| AC-1 | config 族全量可用且 schema 一致（零第二套解析，警告回显） | T1（`034efa5`）：`config_ops` get/set/list/validate——点路径 fail-closed 导航 · 顶层键 schema `known_keys()` 把关 · set **先复验后 tmp+rename 原子落盘**（失败零触碰原文件，测试逐字节断言）· 值 JSON 字面量优先；`--print-config-schema` 同源；负例诚实拒（缺子命令/未知/缺键/缺值/多余参） | **PASS** |
| AC-2 | install/update/doctor e2e（本地 fixture 源；shell-out fail-closed；**包代码零执行**） | T2（`75a1ece`）：path 源落位（SKILL.md 标记同源·F4+`.`/`..` 封死·已存在不覆写·递归拷贝·registry trace）；T3（`28393c8`）：git clone --depth 1 直 exec + npm pack→系统 tar + place_skill 覆盖式双模 + update_skills fail-loud 不中断 + **fresh_tmp 原子序号**（并行碰撞根因修复）；T4（`74696dc`）：doctor 六项自检 + export redact（明文只记 [REDACTED]）；本地 fixture git 仓 + 假 npm PATH 注入 · 真网 #[ignore] 延续 C-1 | **PASS** |
| AC-3 | /login //logout 与 keychain 往返闭合（真机门禁 #[ignore] 延续 C-1） | T6（`9805b75`）：`login_to`/`logout_from`——F4 预检回显 → set（覆写=更新语义）→ **C-1 终局回显**；delete **NotFound 诚实回显**（非报错栈）；TC-D2-8 MemoryKeychain 往返+覆写+F4（空格/中文/超长）拒+NotFound 诚实 ✓；真机 keychain #[ignore] 延续 | **PASS** |
| AC-4 | 技能面：--skill/--no-skills 生效 + /skills 与 discover 同源 | T5（`8b71478`）：core `SkillSource::Extra`+`SkillRoots.extra`（可重复·同径防双计）；`build_skill_roots` 旗治理构造；skill_lib 与 /reload 与 /skills **同一根**；/skills 台账=discover 同源平铺（层×id×描述首行）+计数+错误 fail-loud；compose 段序测（基座→角色→技能·**零技能零变化**） | **PASS** |
| AC-5 | 门禁不回退（gate all + coverage ≥95%） | T7：gate all **9/1**——9 门全绿（unit/e2e/ci-check/standard/locale-robust/mapping/conformance/负例/扫描器）；coverage **93.96%** < 95%——**结构性缺口延续**（测试代码计入分母；`#[cfg(test)]` 不可文件级排除＝排除清单②同款局限；批A 94.68% 同因登记），R6 扩围申请仍待业主裁决；cli **43/0** · runtime **127/0** · core **250/0** · tui **39/0** · clippy --all-targets **0** | **PARTIAL（缺口登记 + R6 待裁）** |

## 二、12 维度评分

| # | 维度 | 分 | 依据 |
| --- | --- | --- | --- |
| 1 | 设计完整性 | 9 | S4 定稿语义矩阵全落地；前提修正登记不静默（git 白名单扩 file:// · run_once* 尾参扩展） |
| 2 | 可测性 | 9 | TC-D2-1~8 全落码；fixture 注入（本地 git 仓/假 npm PATH/pi 配置实盘形）；负例逐臂 |
| 3 | 代码质量 | 9 | fail-closed 同构（未知前缀/旗/键/账户）；plan/write 分层（serde 只在 runtime——cli 零新依赖纪律）；fresh_tmp 原子序号 |
| 4 | 测试真实性 | 9 | 全量计数实测申报（四 lib 459/0 + conformance 10）；coverage 缺口如实不粉饰；红acted 密钥零泄漏断言 |
| 5 | 安全与资源 | 9 | 包代码零执行（clone/pack 只拷文件）；路径边界（F4+`.`/`..`+rsplit 单分量）；registry 坏 JSON fail-closed；--self 零下载零执行 |
| 6 | 架构一致性 | 9 | 零新增依赖、白名单零破；install/doctor/pi_migrate 全复用 runtime 底座（config_ops/keychain/prompt skills） |
| 7 | AC 覆盖 | 8 | 3/5 PASS + 1 带注记 PASS；AC-5 coverage 红登记 + R6 待裁 |
| 8 | 文档与留痕 | 9 | 台账批B行翻转、#107 T1–T6 逐笔评论、验收档本档；S4 定稿台账行+commit message 双载体 |
| 9 | 纪律遵守 | 9 | 门禁集合由 `classify-change.sh` 机械选择；未跳过未弱化；行为收紧（未知旗拒）显式登记而非静默改 |
| 10 | 语义精确 | 9 | /v1 剥尾（#91）；数组→对象按 id；ENV>keychain 终局；--force=.bak 显式告知；NotFound 诚实 |
| 11 | 风险管理 | 8 | coverage 结构性缺口未在批内闭环（R6 依赖业主节奏）；compose 过渡形与图面旗未及显式移交批C |
| 12 | 总体完成度 | 9 | T1–T7 全链闭环；pi_migrate plan/write 分层让 zero-dep 纪律自洽；移交项显式非遗留黑洞 |

## 三、扣分台账

| 项 | 扣分 | 说明 |
| --- | --- | --- |
| 主代理代行（S6/S7） | −5 | 子代理车道回归（pi-subagents 0.71.0）未解除；与 #99–#101、批A 同口径偏离登记 |
| coverage 93.96% < 95% | −3 | 结构性成因（测试代码入分母·cfg(test) 不可文件级排除）；R6 扩围申请待业主；批B 以 9/1+登记态收口 |
| /login key 经 TUI 输入行可见 | −1 | 回显已含 C-1 指引（ENV 直写为首选路径）；隐式输入（readline 关闭回显）归批C 机器面一并评估——登记 |
| compose 过渡形待批C 替换 | −1 | RunPrint 技能段为 base+role+skills 手工拼装（assemble 六段整合的过渡形态）；图面无旗入口（default 根）同批C 统一——登记移交 |

**合计：100 − 10 = 90（A−）**
