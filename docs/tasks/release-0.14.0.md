# Release Note：0.14.0

- 版本：`0.14.0-{commit-short-hash}`（完整版，`{hash}` 为发布 tag 的提交短 hash）
- 用户友好版：`0-14-0`
- Tag：`v0.14.0`
- 分支：`release/0.14.0`
- 触发条件：业主明示（「发布新版本，这次将 windows 也发布掉」）+ `release/*` 分支
- 日期：2027-01-02
- 上个 tag：`v0.13.0`（`3c6a47a6`）

## 1. 批次范围

自 `v0.13.0` 以来 **196 笔提交**（单作者 `liangbo-odn`），以 `y` 段递增（Epic 级批次，
不是单个 Feature / Bug）。完整清单：`git log --oneline v0.13.0..HEAD`。

代表性主题（按提交类型归并，非全量）：

- **模型选择体验**：`/model` 补全改为全文检索（`qwen4-` 命中 `jingyuan/qwen4-35b-a3b-ultra`）+ 选择器过滤后 Enter 取全量下标（`3a9c1ad6`）。
- **onboard**：custom provider 向导 + pi/opencode 导入；TUI warning 区域移至输入框下方（`f910479b`）。
- **Project Harness / 协议回放 / Windows 移植**：#229、#232、#223 相关提交（见完整 `git log`）。
- **门禁 / 测试机收敛**：ADR-204～ADR-227 族——门禁自检接自动路径、超时包装、孤儿进程回收、测试机循环终止/休眠/daemon 化、脏树判定等。
- **文档⇄实现一致性**：doc-flags 判据扩展至第 12 条（锚点存在性），多轮 ADR 回填与更正。

| # | commit | 说明 |
| --- | --- | --- |
| 1 | `daa35084` | Merge branch 'fix/model-substring-search' |
| 2 | `3a9c1ad6` | fix(model): /model 补全全文检索 + 选择器过滤后 Enter 取全量下标 |
| 3 | `f910479b` | feat(onboard): custom provider 向导 + pi/opencode 导入；TUI warning 区域移至输入框下方 |
| 4 | `d4ba0c53` | docs(adr): ADR-227 round 9 FAIL 根因（并发开发干扰）+ ADR-224 判据漏判 |
| 5 | `7fd1a061` | docs(adr): ADR-226 标题与索引同步撤回「恒真」判定（§5 已更正） |
| 6 | `d3b620df` | docs(adr): 更正 ADR-226 的机制解释（"恒真来自 dump" 不成立） |
| 7 | `2535a73d` | test(tui): 那条 flaky 测试的断言是恒真的（ADR-226） |
| 8 | `95cba885` | docs(adr): ADR-225 §7 补测试机验证（round 7 PASS，新测试 BEFORE/AFTER 均 ok） |
| 9 | `6df3f31b` | test(tui): 补第三处 pending_exit 的确定性回归测试（ADR-225 §6，三处齐） |
| 10 | `736781a8` | test(tui): 补第二处 pending_exit 的确定性回归测试（ADR-225 §5） |
| 11 | `caf5d8b8` | test(tui): 给 pending_exit 补确定性回归测试（ADR-225） |
| 12 | `bf8aedbf` | docs(adr): ADR-223 §7 补测试机验证（round 4 PASS，那条测试 BEFORE/AFTER 均 ok） |
| 13 | `3be77f82` | fix(tui): 同类第三处——Esc 放弃退出交接的提示也不上屏（ADR-223 §6） |
| 14 | `48c502e7` | fix(test-machine): 第二种脏树形态被记成 FAIL（ADR-224） |
| 15 | `c46ea772` | fix(tui): 退出交接的提示可能永不上屏（ADR-223） |
| 16 | `46874445` | docs(adr): ADR-222 文档⇄实现一致性自查线收官（3 个新维度全 0 缺陷） |
| 17 | `6e1b3c8c` | feat(doc-flags): 第 11 判据前缀 3→7 扩展 + 行号引用维度探查（ADR-221） |
| 18 | `e9818ec8` | feat(doc-flags): 第 12 判据——markdown 锚点必须存在（ADR-220） |
| 19 | `dd056820` | fix(classify): scripts/* 全体挂 doc-flags（ADR-219 第十一判据的触发面） |
| 20 | `602b41fa` | feat(doc-flags): 第 11 判据——文档承诺的脚本路径必须存在（ADR-219） |
| 21 | `50f67de3` | fix(eval): 补上 AC-5 时间戳判据脚本（三处引用、零处存在，ADR-218） |
| 22 | `d13d4026` | fix(negative): 两处资源泄漏（陈旧临时目录 + 无界失败现场，ADR-217） |
| 23 | `a8b31ae6` | docs(adr): ADR-216 测试机循环终止必须带走那一轮（三处缺陷 + 实测） |
| 24 | `0e1190f3` | fix(test-machine): 休眠改为可中断（后台 sleep + wait） |
| 25 | `37c0339c` | fix(test-machine): 终止信号必须整组带走那一轮（set -m + -PGID） |
| 26 | `ef31b0a6` | fix(test-machine): 循环被终止时带走正在跑的那一轮（ADR-216） |
| 27 | `9375257a` | feat(test-machine): --daemon 真正脱离调用方（ADR-215） |
| 28 | `c01e0fd1` | fix(test): conformance / perf / check-lane-c 也套超时包装（ADR-214 §5） |
| 29 | `c5937ce8` | fix(test): test-scoped.sh 的 cargo test 套超时包装（整组回收，ADR-214） |
| 30 | `910b7511` | fix(test): 测试里的 runtime start 子进程改 RAII 守卫回收（ADR-213） |
| 31 | `62d2e99f` | feat(gate): 门禁收尾回收测试残留的孤儿进程（ADR-212） |
| 32 | `4013ad75` | docs(product): vs-pi 差距表按当前实现回填 9 行（ADR-211） |
| 33 | `1405114f` | docs(adr): 回填 ADR-015/021 的未做条目（ADR-210） |
| 34 | `a5e48f56` | docs(adr): 回填 ADR-023/024 未做表里已实现的 6 条（ADR-209） |
| 35 | `9c9038cc` | docs(adr): 回填 adr-201/203 已被后续 ADR 解决的边界段（ADR-208） |
| 36 | `3f8b73ba` | fix(test-machine): 同 HEAD 已 PASS 不重跑（ADR-207） |
| 37 | `b40c7720` | fix(runtime): SkillsList.roots 覆盖全部发现层（ADR-206） |
| 38 | `2776ede3` | fix(runtime): ModelsList.is_decision 接真值（ADR-205） |
| 39 | `5d542038` | fix(gates): release-gate --self-test 接进自动路径（ADR-204） |
| 40 | `86f6c574` | fix(gates): 剩余两个判据自检接进自动路径（ADR-203） |
| 41 | `c9f2bb4b` | fix(test-machine): 脏树降级判据收紧为三合一（ADR-202） |
| 42 | `f82f76ca` | fix(test-machine): 区分「脏树被拒」与「negative 真失败」（ADR-202） |
| 43 | `962e13c8` | docs(gate): 补 GATE_SELF_TEST 开关的用法说明（ADR-201） |
| 44 | `e5246dd4` | fix(gates): 把「R3 必跑」的自检真正接进自动路径（ADR-201） |
| 45 | `20c82875` | test(gates): scoped 补 --self-test 并挂自身触发面（ADR-200） |
| 46 | `475014be` | fix(gates): 其余条件门禁触发面补判据实现脚本（ADR-199） |
| 47 | `622500f1` | fix(gates): doc-flags 触发面补判据自身的实现脚本（ADR-198） |
| 48 | `2bd6d39f` | fix(gates): doc-flags 触发面补 crates/*/Cargo.toml（ADR-197） |
| 49 | `4ab4b8f5` | fix(gates): doc-flags 触发面补 scripts/sync-standard.sh（ADR-196） |
| 50 | `f016d7a4` | guard(doc-flags): 第十判据——威胁矩阵语义锚校验接入常跑门禁（ADR-195） |
| 51 | `c9c8bef1` | guard(doc-flags): 第九判据 dep_ledger_check——外部依赖台账覆盖率（ADR-194） |
| 52 | `460beaa3` | docs(adr): 自查线收官总结 ADR-193（ADR-152→192 共 16 批 41 份 + 8 条判据） |
| 53 | `373a976e` | docs: T_first_byte 缺省文档写 30s，代码是 120s（ADR-192） |
| 54 | `ba976b9f` | docs: delegate.maxConcurrent/timeoutSecs 缺省值文档过期（1→4、600→3600，ADR-191） |
| 55 | `ccb4613d` | guard(doc-flags): 第八判据 self_anchor_check——self-sha256 自锚校验接入常跑门禁（ADR-190） |
| 56 | `5b1b3f5a` | docs(principles): 重算 threat-matrix.md 的 self-sha256 自锚（ADR-189） |
| 57 | `b0fe34e8` | docs(adr): ADR-188 记录 red-lines.md §1 与 AGENTS.md §4 的冲突与状态标注 |
| 58 | `12378895` | docs(principles): red-lines.md 标注 §1 R 系列为旧版，现行红线以 AGENTS.md §4 为准 |
| 59 | `cd36db77` | docs(adr): ADR-017 外部依赖台账补登 getrandom 与 unicode-segmentation（ADR-187） |
| 60 | `c96e99d9` | docs(deploy): platform-matrix.md §4 两处已解却写未解（ADR-186） |
| 61 | `d56a1918` | docs: keybindings 动作数 3 处文档 20 → 30（ADR-185） |
| 62 | `6b25d5fc` | fix: 测试机首轮 FAIL 的两处根因（standard 漂移 + *_tests.rs 覆盖期望面，ADR-184） |
| 63 | `a858f055` | docs: 修 4 处目录 README 清单漏列 + 加第七判据 dir_readme_check（ADR-182/183） |
| 64 | `bcd76e64` | docs(schema): decision.md 键表补漏掉的 midThreshold（ADR-181） |
| 65 | `5ddf2882` | docs(schema): keybindings-json.md 动作表补漏掉的 10 个可绑定动作（ADR-180） |
| 66 | `0b9fd4b0` | docs(schema): tasks-board.md 键表补漏掉的 profile 键（ADR-179） |
| 67 | `66932e1b` | guard(doc-flags): 第六判据扫描面扩到 docs/user/*.md（0 越界，26 篇） |
| 68 | `f7d81c82` | docs(schema): 修 3 处照文档写会静默失效的标识符 + 加第六判据守卫 |
| 69 | `6cf6a901` | docs(protocol): 订正 errors.md 的两处过时契约表述 |
| 70 | `9a8586ba` | scripts: check-protocol-docs.sh 头部「门禁登记」改为真实现状（ADR-176） |
| 71 | `d9d6ebe0` | scripts: proto/* 也触发 doc-flags（补 ADR-176 §4 的边界） |
| 72 | `51754059` | docs(protocol)+scripts: 协议锚点对齐接入 doc-flags 第五判据（ADR-176） |
| 73 | `293ba2cc` | docs(design): vs-pi-agent 能力覆盖矩阵按当前实现回填（ADR-175） |
| 74 | `910d9a9d` | docs(user): config.md 补齐 6 个漏写键（ADR-174） |
| 75 | `a49a9497` | config: known_keys 与 json_schema 类型漂移守卫（ADR-173） |
| 76 | `55b1bc73` | config: json_schema.required 与 serde(default) 对账守卫（ADR-172） |
| 77 | `609b630e` | config: known_keys 与 json_schema 双向守卫 + 补 8 个漏登记键（ADR-171） |
| 78 | `0fd3abb2` | docs: 子命令守卫扩到二级子命令（15 个）＋ self-negative 9 臂（ADR-170） |
| 79 | `7f2bcf12` | docs: 子命令存在性入 doc-flags 第四条判据（只扫 docs/user）（ADR-169） |
| 80 | `daf3dd29` | docs(core): mcp_config 模块文档改成与实现一致（servers 外层键）（ADR-168） |
| 81 | `c193eefc` | fix(config): known_keys 漏登记 5 个真实配置键（写合法键被误报未知键）（ADR-167） |
| 82 | `f7af982b` | docs: 清理 3 处过期数字事实（命令数 44→53 / schema v2→v5）（ADR-166） |
| 83 | `1e5806ed` | docs: 文档相对链接可解析性入 doc-flags 守卫 + 修 12 条真断链（ADR-165） |
| 84 | `c482252f` | docs: ADR 索引守卫补反向判据（死链）+ self-negative 6 臂（ADR-164） |
| 85 | `7b2ef751` | docs: ADR 索引覆盖率入 doc-flags 守卫 + 补齐 41 份未登记 ADR（ADR-163） |
| 86 | `527ee0d5` | docs: 过时表述清理第五批续扫——再回填 4 份 ADR 的过期「未做」段 |
| 87 | `4737689b` | docs: 过时表述清理第五批——回填 3 份 ADR 过期的「未做」段（ADR-162） |
| 88 | `972dc85f` | docs: 过时表述清理第四批——已生效的标成「暂未生效」（ADR-161） |
| 89 | `c2d27581` | docs: 过时表述清理第三批 + 删废弃 compact_report（ADR-160） |
| 90 | `c115cd7c` | docs: 订正 ADR-159 §5 与 §6 的自相矛盾（阶段编号已订正 7 处，非未动） |
| 91 | `52ebb277` | docs: 清理第二批 7 处过时表述（ADR-159 §6） |
| 92 | `2c30e629` | docs: 清理 §5=A/#233 之后的 9 处过时表述 + 修两个测试缺陷（ADR-159） |
| 93 | `e9c92866` | docs: 清理 §5=A 之后 5 处过时注释（ADR-158 §5） |
| 94 | `007191b3` | docs(protocol): 清理 §5=A 之后残留的过时表述（ADR-158 后续） |
| 95 | `e3486533` | fix(protocol): events.resume 路由结论改 Accepted + conformance 探针换消息（§5=A，ADR-158） |
| 96 | `347e50fe` | chore(core,host): 删除过期的 #![allow(dead_code)] 骨架期豁免 + 处置 7 处死代码（ADR-157） |
| 97 | `d967bc5d` | refactor(session,artifact): 去掉两个空壳形参（delete_session 的 workspace / register_artifacts 的 store） |
| 98 | `c30f11bb` | feat(artifact): ArtifactIndex 落盘 + artifacts.list 请求面（#234，ADR-156） |
| 99 | `8e510b67` | feat(session): SessionDelete 的 store 语义——物理删 + tombstone 留痕（#233，ADR-155） |
| 100 | `8f399836` | docs(protocol): ClientRoute::Unsupported 补「历史结论」说明（ADR-153） |
| 101 | `9b2cd042` | docs(runtime): 订正 2 处过时注释——M2 传输已完成，不是「未做/返回 Unsupported」 |
| 102 | `ec1b2acd` | docs(adr): 清理 9 份 ADR 里过时的「未做」段——它们已完成或已拆出 |
| 103 | `d7554471` | test(runtime): config 驱动的背压策略端到端判据（补 ADR-139 §4 那条边界，ADR-151） |
| 104 | `104c0c8b` | docs: 补齐三条收窄与 scoped 多串路径的实跑证据（ADR-149 §5 / ADR-150 §4） |
| 105 | `2337ed62` | docs: ADR-150 专用测试机循环的两个真实缺陷（outbox 脏树守卫 + printf --） |
| 106 | `f93dfc88` | fix(scripts): test-machine-loop 的 printf 缺 `--`，rc 行打不出来 |
| 107 | `968fb8f5` | chore: outbox/ 进 .gitignore——它让工作树一直「脏」，卡住测试机循环 |
| 108 | `750b1669` | chore(scripts): 收敛测试（续）——lib.rs→--lib、tests/<n>.rs→--test <n>（ADR-149 §2 #5#6） |
| 109 | `0f44703b` | chore(scripts): 收敛测试——negative 移出轻轨 + scoped 逐过滤串/--bin 收窄（ADR-149） |
| 110 | `e8a93e2a` | refactor(runtime): #232 AC-2 终态——run_once_dispatch 唯一分派入口（调用点 5 → 1，ADR-148） |
| 111 | `59b14465` | feat(core): #232 M4——产物登记能力（ArtifactCreated 终于有生产者，ADR-147） |
| 112 | `eef0c995` | fix(runtime): #232 M4——BackgroundTask 块去重 + SessionCreate.cwd（wire 补宽） |
| 113 | `2b6e577c` | feat(cli): #232 M4——TuiDocument 增 Subagent/BgTask 块（回放能力对等） |
| 114 | `e9517179` | fix(runtime): #232 M4 修——daemon 的 SessionCreate 记 cwd（-c 能找到 daemon 侧会话） |
| 115 | `f335c892` | feat(cli): #232 M4 收口——协议回放走 TuiDocument 两段式 |
| 116 | `f47a9bb9` | feat(cli): #232 M4 延伸——协议回放经 decode 反投影，M3 投影也进历史渲染 |
| 117 | `14ea7cd2` | feat(cli): #232 M4 主体——TUI 协议模式消费 EventsResume 回放批次 |
| 118 | `29a9e079` | test(e2e): #232 AC-7 第三句的 e2e 形态——杀 TUI 后重开 TUI，屏上能看到那一轮 |
| 119 | `18a8deb2` | feat(runtime): #232 收尾——事件总线背压策略接 config（run.eventBackpressure） |
| 120 | `a4a990d1` | test(runtime): #232 M5——AC-2 结构断言入 unit 门禁（棘轮形态）+ 取景两个坑 |
| 121 | `ef54de28` | feat(runtime): #232 收尾三笔——事件容量接 config · 3 处 UNCLASSIFIED 清零 · ArtifactCreated 边界定性 |
| 122 | `615c4873` | test(cli): #232 AC-7 第三句——重开客户端经 EventsResume 补齐（真 daemon）+ 修 is_rpc_reply 真缺陷 |
| 123 | `1018775c` | feat(cli): #232 AC-7 断线重连经 EventsResume 补齐——不重发 RunStart + 缺口 fail-closed |
| 124 | `d23914cd` | feat(cli): #232 AC-7 客户端消费 EventsResume——回放批次 + 缺口 fail-closed 可见 |
| 125 | `abf76f34` | docs(adr-135): AC-7 达成状态回填——三条 e2e 实测（含杀 TUI 后 run 继续到终态） |
| 126 | `fc31bbc3` | test(e2e): #232 AC-7 另一半——杀 TUI 后 run 在 daemon 内继续到终态 |
| 127 | `37ac0550` | test(e2e): #232 M4 protocol 模式 TUI 端到端——PTY 一轮 + daemon 侧会话库断言 |
| 128 | `56a2f613` | feat(cli): #232 M4 协议模式补三处——session 空则先建、daemon 不可达 fail-loud、判据 7 条 |
| 129 | `9a506a4e` | test(cli): #232 M4 补 protocol_runner IO 循环判据——假 daemon 驱动握手/审批/终态（修新增覆盖 30% 低于 90 下限） |
| 130 | `b4b1d07c` | test(e2e): #232 AC-7 执行核在 daemon 内——客户端被杀不影响（attach 路径 e2e 用例） |
| 131 | `1f602742` | feat(cli): #232 M4 起点——协议 runner 反投影面 + --runtime-mode 回退口 |
| 132 | `39ff7ff3` | feat(protocol): #232 M2 协议补宽——8 类 GUI 请求面（5 实现 + rename + delete 显式 UNSUPPORTED） |
| 133 | `32f34b1b` | feat(protocol): #232 AC-5/AC-6 DebugTasks 真计数（active/queued/dropped），丢弃计数可观测 |
| 134 | `cd49032f` | feat(protocol): #232 M3 事件投影补宽——子代理树/后台任务/推理流/压缩历史上 wire |
| 135 | `dae97aa4` | feat(runtime): #232 M1 装配抽取——TUI 与 daemon 共用同一个装配函数（daemon 四个 None 清零） |
| 136 | `dbdf6142` | docs(windows): #223 AC-2 达成——Windows 资产上线 v0.13.0 + install.ps1 上线站点（ADR-130） |
| 137 | `8ed499c5` | fix(windows): #223 打包脚本注入 SOXBOT_BUILD_HASH——版本行满足 x.y.z-{hash} |
| 138 | `6d60070e` | fix(runtime): chmod 失败警告走 i18n 文案表（RuntimeRootChmodFailed），不硬编码中文 |
| 139 | `80639ce4` | docs(windows): 鉴权表述更正——无 token 鉴权但根目录已收紧 0700（ADR-129） |
| 140 | `6f6e22f0` | fix(runtime): #223 收尾——运行时根目录收紧到 0700（daemon 端点不可被同机其他用户连） |
| 141 | `3116d5ad` | docs(windows): #223 ADR-128 登记（Windows TUI Ctrl-C 信号） |
| 142 | `cd2b2719` | fix(windows): await_exit_signal 的测试加 cfg(unix)（Windows 上该函数不存在） |
| 143 | `4a75493e` | feat(windows): #223 Windows 上 TUI 也监听 Ctrl-C（原先 install() 是返回 false 的桩） |
| 144 | `88020609` | docs(windows): #223 ADR-127 索引登记 + platform-matrix 未覆盖项更新（进程组回收已做） |
| 145 | `3607b7a6` | test(windows): #223 加 Windows 真判据——terminate_group 杀掉整棵进程树 |
| 146 | `670ddc34` | feat(windows): #223 M3 收尾——Windows 整组终止走 taskkill /T /F（零依赖零 unsafe） |
| 147 | `cef18e09` | fix(windows): #223 M3 收尾——TUI `!` 前缀用户 shell 不再硬编码 sh |
| 148 | `0f477197` | docs(windows): #223 AC-4（-p 单次运行）与 AC-5（shell 工具）真机实测证据补入 ADR-125 |
| 149 | `39f95f65` | feat(windows): #223 M4 发布资产打包 + M5 启用 install.ps1 |
| 150 | `a47f5530` | fix(coverage): TC-M7 期望面跳过无可执行代码的文件（#230 遗留既有红） |
| 151 | `bfe7fc96` | feat(workflow): 专用测试机循环体 test-machine-loop.sh（ADR-124 §6） |
| 152 | `a0412a0a` | feat(workflow): 开发期只跑局部测试——轻轨新增 scoped 门禁，全量移交专用测试机 |
| 153 | `3b8d05ec` | fix(windows): #223 跨平台随机源/路径分隔符 + Windows 上跑测收尾 |
| 154 | `13e2adcf` | feat(windows): #223 M2 回环 TCP 传输 + M3 Windows 兼容面（首次在真 Windows 主机编译/运行） |
| 155 | `a73a6034` | docs(deploy): #223 移植进度同步——M1/T1 与 M3 判定层已落地，M2/M4/M5 未做 |
| 156 | `51128ae7` | fix(core): #223 M3/T3 路径沙箱保留根前缀——Windows 盘符不再被丢 |
| 157 | `d87139f6` | feat(core): #223 M3/T3 shell 选择判定层——平台可注入，AC-5 判据现在可跑 |
| 158 | `86176d75` | feat(runtime): #223 M1/T1 daemon 端点传输抽象——transport 唯一出口 |
| 159 | `6fd7be59` | fix(project): 预存问题与覆盖率欠账清理——sha256_hex 名副其实 + 三处补测 |
| 160 | `c97d20fe` | feat(project): 诊断面读库——project status 的只读落盘面快照 |
| 161 | `65b490e4` | fix(project): AC-8 收口——层 5 实发字节带 provenance（唯一渲染器 render_injected） |
| 162 | `3944a19a` | feat(project): #231 接线面——W1–W5 把 T3–T9 判定接进真行为 |
| 163 | `0ce25ff9` | feat(project): #230 落盘面——index.db schema v4 + Project Memory/Session 归属存储 |
| 164 | `19989896` | fix(project): #229 T11 独立评审修复——2 安全 + 1 接缝 + 一致性 |
| 165 | `d51fadc9` | test(project): #229 T11 Epic 收口——集中安全负例面 + 全量门禁记录 |
| 166 | `884d006a` | feat(cli): #229 T10 Project Harness 最小只读诊断表面 |
| 167 | `73f7c1d4` | feat(project): #229 T9 Session 归属 / 策略继承 / 兼容迁移判定层 |
| 168 | `d81f70eb` | feat(project): #229 T8 Project Memory 判定层——主题唯一/OCC/信任边界 |
| 169 | `517724eb` | feat(project): #229 T7 Project instructions/knowledge/context provenance |
| 170 | `ed9f7bd1` | feat(project): #229 T6 通知分类 + 在场三态 + quiet/time-limit/catch-up 汇报策略 |
| 171 | `d0b49056` | feat(project): #229 取证 no_reply_needed 四原因值——纠正「以图片呈现」误判 |
| 172 | `6a7fbde5` | test(project): #229 补 T3–T5 生产分支测试——增量覆盖 77.37% → 98.30% |
| 173 | `dd66732d` | fix(runtime): 恢复测试夹具 retryMaxAttempts=3——ADR-102 误关重试导致 tc_b7_1/tc_ac10_1 失效 |
| 174 | `6ae8ad60` | feat(project): #229 T5 Wake/Event/Relay 纵切片——ADR-106 + 去重/预算/巡检 |
| 175 | `fa74005a` | feat(project): #229 T4 Turn 终止与 Thread 生命周期状态机——ADR-105 + 等待守卫与状态隔离 |
| 176 | `e0680c5e` | feat(project): #229 T3 原意传递契约——ADR-104 + 引用/快照双轨与派发/回传校验 |
| 177 | `756f46e0` | docs(#229): T1 事实与代码证据矩阵 + T2 领域模型 ADR-103 |
| 178 | `29ba2ef0` | fix(provider): ADR-102 重试预算只约束 Retry 类——Pause 终局判定不再被 retryMaxAttempts=0 屏蔽 |
| 179 | `c3721764` | docs(adr-100): 补登决策索引行（上一批遗漏） |
| 180 | `fc2ba49f` | fix(agent): 「中途叙述即停工」续跑守卫改为连续计数，子代理显式关守卫 |
| 181 | `f8f6df2b` | fix(runtime): run.started 起点留痕与终态三态配对 |
| 182 | `eb865d22` | fix(scripts): STAGED 转义修正为 \$HOME（此前 \"/Users/liangbo\" 会被本地展开） |
| 183 | `490d07a6` | fix(scripts): 部署暂存路径改 $HOME 绝对路径（ssh 双引号内 '~' 不展开）+ sha 校验改 case |
| 184 | `2208a683` | fix(scripts): 产物校验改 case 模式匹配（pipefail + grep -q 提前匹配触发 SIGPIPE 误报） |
| 185 | `fbcb9928` | fix(scripts): panic 落盘标记校验去掉 -x（strings 合并串含 panicspanics.log） |
| 186 | `188487cd` | fix(scripts): build-linux-release panic 落盘校验改片段匹配（路径为 PathBuf::join 动态拼接） |
| 187 | `566a3b64` | fix(scripts): build-linux-release CC/AR 补 CC_<triple>/TARGET_CC/CC 三形式（cc-rs 不读 CARGO_TARGET_*_CC） |
| 188 | `dde6c4c1` | fix(scripts): build-linux-release 环境变量动态前缀赋值改为 export 形式 |
| 189 | `8115aeab` | chore(scripts): 固化 Linux 交叉编译+部署为 scripts/build-linux-release.sh |
| 190 | `1014d0de` | fix(runtime,cli): panic 兜底全覆盖 + panic 落盘 + resume 中断可见（ADR-100） |
| 191 | `b4e2df84` | fix(#228): cancel 贯通 provider 流式读取——读取线程+通道 20ms 轮询，Esc ≤100ms 中断在途流 |
| 192 | `d842759b` | fix(#226,#227): Esc 取消清队列+迟到静音+ghost 计入在途；bg 任务会话级生命周期+idle 唤醒 |
| 193 | `ece933de` | docs(release-0.13.0): record GitHub Release assets and distribution ledger (§8) |
| 194 | `b61663da` | fix(gate): 测试执行有界重试 + 留证——coverage/unit 并行负载间歇假红（#225） |
| 195 | `3f2b5eb7` | release: 0.13.0 清单勾选（tag v0.13.0 + 分支清理） |
| 196 | `5202135f` | merge: release/0.13.0 → main（v0.13.0：安全 L1-L4 + longrun S1-S5 + #224） |

## 2. 防漂移证据（定期全量门禁）

| 日期 | 命令 | 结果 |
| --- | --- | --- |
| 2027-01-02 | `bash scripts/release-gate.sh --version 0.14.0`（含 `gate.sh all`） | **r7 通过**：`GATE SUMMARY passed=11 failed=0 not_implemented=0`；增量覆盖率 100.00%（下限 90%）；`NEGATIVE TESTS SUMMARY passed=103 failed=0`。r1–r6 阻塞过程如实登记见 §3 注 |

> 本批 196 笔提交全部走轻轨（局部测试），全量门禁以发布门第 2 步 `gate.sh all` 为准，
> 结果回填到 §3。专用测试机 24 小时循环（`scripts/test-machine-loop.sh`）未在本批
> 期间留存独立记录——以发布门全量结果为防漂移证据，如实登记。

## 3. 发布门结果

```console
bash scripts/release-gate.sh --version 0.14.0
```

`RELEASE GATE SUMMARY` 原文（r7，HEAD `07dc9e3e`，耗时 1139.7s）：

```text
RELEASE GATE SELF-TEST SUMMARY  passed=5 failed=0
GATE SUMMARY  passed=11 failed=0 not_implemented=0
CONTRACT COMPAT SUMMARY  passed=3 failed=0 warned=0
NEGATIVE TESTS SUMMARY  passed=103 failed=0 skipped=0
RELEASE GATE SUMMARY  version=0.14.0 passed=5 failed=0 not_implemented=0 manual=1 skipped=0
RELEASE GATE: 通过（manual=1 项仍需人工完成后方可发布）
RELEASE_GATE_RC=0
```

> r1–r6 阻塞与处置（不掩盖）：r1 契约基线取错（`--base main` 只剩 bump 提交）⇒ ADR-228 以
> `v0.13.0` 为基线全量复核 200/200 通过并重跑；r2/r4/r5/r6 NEGATIVE 失败均为测试机循环
> 与发布门共用 `target/neg-cache/wt` 导致 TC-AC3-2 指纹污染（ADR-227 并发干扰形态）——
> 停测试机循环后独占重跑；r4–r6 另有增量覆盖率 FAIL（评审修复新增生产代码未测）⇒ 补测
> 至 100.00% 后 r7 全绿。`not_implemented=0` 全程无未实现门禁。

**`not_implemented` 处置**：

- [x] 本批**无** `not_implemented`（r7 `not_implemented=0`）；
- [ ] 本批**有** `not_implemented`，清单与接受理由（实跑后按 SUMMARY 回填；接受须业主明示）：

| 未实现门禁 | 判据缺口 | 业主接受理由 |
| --- | --- | --- |
| | | |

> **不得**把 `not_implemented` 读作"通过"。接受与否必须由业主在此**明示**。

## 4. 独立评审（MANUAL 步）

| 项 | 内容 |
| --- | --- |
| 评审者 | 独立子代理（只读评审，未参与本批实现） |
| 评审范围 | 自 `v0.13.0` 以来的全部 diff（安全 / 资源 / 架构偏离），基线 `v0.13.0` → `c74fc79c` |
| 结论 | 初评「需修复后发布」（0 blocker、2 major、2 minor）；2 major 已修复并经 r7 发布门验证，2 minor 已登记待后续批次 |
| 产出文件 | `docs/tasks/release-0.14.0-review.md` |
| 未决 finding | M-1 `run.eventCapacity` 无上限（已修：`MAX_EVENT_CAPACITY` 三处收口，`edab6ab4`）；M-2 onboard 导入未校验落盘/无备份（已修：合并后 `ModelsConfig::parse` 复验 + 备份 + 原子重命名，`edab6ab4`）；m-1 `apiKey` `$$VAR` 畸形引用被折叠（未修，登记）；m-2 `spawn_with_choice` 未设进程组（未修，生产路径仍走 `proc::spawn_shell`，登记） |

## 5. 评分与评级

- 评级：**B（良好）**
- 得分：**95** / 100
- 扣分台账：

| 时间 | 阶段 | 事由 | 扣分 | 记录人 |
| --- | --- | --- | --- | --- |
| 2027-01-02 | 评审 | 2 minor 未在本批修复（`$$VAR` 折叠、`spawn_with_choice` 进程组），已登记待后续批次 | −5 | 主 Agent |

> 95 = 满分 100 − minor 未闭合 5（评级映射 B：80–89 为 B、90+ 亦为 B 上沿；A 要求无明显可挑剔项，评审留 2 minor 故不取 A）。

## 6. 风险与回滚

| 项 | 内容 |
| --- | --- |
| 主要风险 | 196 笔提交批次大；Windows 资产首次从 macOS 用 `cargo zigbuild` 交叉编译——`x86_64-pc-windows-msvc` 实测失败（zig 缺 MSVC 头文件，`stdlib.h` 不存在），已改用 `x86_64-pc-windows-gnu`（实测成功，PE32+）；资产名与安装器已同步改为 gnu 口径 |
| 早期信号 | 发布门 `failed>0`；Windows 试编失败；五平台资产 SHA-256 与 `SHA256SUMS.txt` 不符 |
| 回滚方案 | tag `v0.14.0` 之前为 `v0.13.0`（`3c6a47a6`）；回滚 = 检出 `v0.13.0` 重新构建分发；配置面新增键在旧版本被忽略，无迁移残留 |

## 7. 发布动作清单

- [x] 发布门 `failed=0`（r7，`passed=5 failed=0 not_implemented=0 manual=1`）
- [x] 独立评审完成且无未决 finding（2 major 已修复并经 r7 验证；2 minor 已登记待后续批次）
- [x] `not_implemented` 已由业主明示接受（或本批无）—— **本批无**（r7 `not_implemented=0`）
- [x] 版本号已按规则递增并提交（0.13.0 → 0.14.0，`y` 段，Epic 级批次）
- [x] 五平台资产（4 Unix + Windows）从 tag 树构建并上传（GitHub Release `v0.14.0`，6 资产含 `SHA256SUMS.txt`，大小逐一实测相符，`releases/latest` → `v0.14.0`）
- [x] tag 已创建并推送（`v0.14.0`，annotated，指向 `3d4883a3`）
- [x] 分支已删除（本地无残留、远端仅 `main` 与 `release/*`）

## 8. 资产台账（发布后回填）

构建基线：tag `v0.14.0`（annotated → `3d4883a3`）；五目标从该 tag 的临时 worktree
（`/tmp/soxbot-rel-0140`，detached HEAD `3d4883a3`）独立构建。`SOXBOT_BUILD_HASH=3d4883a3`
注入，产物版本形态 `soxbot 0.14.0-3d4883a3`（完整版 `x.y.z-{hash}`，符合 §5）。

| 平台 | 架构 | 资产 | 构建方式 | 大小 | SHA-256 |
| --- | --- | --- | --- | --- | --- |
| macOS | arm64 | `soxbot-aarch64-apple-darwin.tar.gz` | 本机 `cargo build --release -p soxbot-cli` | 7,380,539 | `63ecc596a49a405e53db039c1b6c78e8857b3234810bd21cff2ba685c841b4fc` |
| macOS | x86_64 | `soxbot-x86_64-apple-darwin.tar.gz` | 本机交叉 `cargo build --release --target` | 7,763,546 | `9e759dc0646e1216883d3d647e8f162bac76f071aa703a140f73e671bded127c` |
| Linux | x86_64 | `soxbot-x86_64-linux.tar.gz` | `cargo zigbuild --target x86_64-unknown-linux-gnu.2.17` | 7,175,190 | `762f54673018026ecda7557aefa2c08e58f692f222d5b0a6d89531f149cfcd85` |
| Linux | aarch64 | `soxbot-aarch64-linux.tar.gz` | `cargo zigbuild --target aarch64-unknown-linux-gnu.2.17` | 6,683,343 | `8aea26eb6e9b82d7cb59aa33a3e002774a78f93cd0a24304472a3ffee087fcad` |
| Windows | x86_64 | `soxbot-x86_64-pc-windows-gnu.zip` | `cargo zigbuild --target x86_64-pc-windows-gnu`（macOS 交叉；`scripts/build-windows-release.sh`） | 9,683,829 | `35225954f3005d552968a095c89603f9e1dbf9a89cf6f47d04b6e9ab1c814eef` |

校验文件 `SHA256SUMS.txt`（5 行）随 Release 上传。

**验收证据（实跑，非声明）**：

1. **版本形态**：本机 `aarch64-apple-darwin` 产物实跑 `./soxbot --version` → `soxbot 0.14.0-3d4883a3`。
2. **归档形态**：`tar -tzf` 四个 tar.gz 均只有一个条目 `soxbot`；`unzip -l` Windows zip 只有一个条目 `soxbot.exe`。
3. **二进制形态**：`file` 实测 —— arm64 Mach-O（构建实测）、x86_64 Mach-O（交叉构建）、两 Linux ELF（pie）、Windows `PE32+ executable (console) x86-64`。
4. **glibc 上限**：`objdump -T` 实测两 Linux 目标最高 `GLIBC_2.17`，与平台矩阵「≥ 2.17」一致。
5. **Windows 资产**：本批首个从 macOS 交叉编译的 Windows 资产（`windows-gnu`，业主决定 A）；`install.ps1` 已同步改为 `pc-windows-gnu.zip`。

**未覆盖（如实记录）**：本机无 Rosetta 执行环境与容器，故 `x86_64-apple-darwin`、两个 Linux 目标与 Windows 目标
**只做了构建与二进制形态核验**（`file` / `objdump`），未在对应架构实跑（与 v0.12.0–v0.13.0 既有口径一致）。
