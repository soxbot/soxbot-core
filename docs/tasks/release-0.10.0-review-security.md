# release-0.10.0 安全维度独立评审

- **评审人**：reviewer（安全维度，只读评审）
- **批次**：`v0.9.0..HEAD`（0.10.0，107 commits）
- **评审面**：① Lane C 审批语义变更（ADR-060）② #219/#220 安全修复 ③ bgTasks 资源守卫 ④ subagent `/cancel <handle>` 路由
- **方法**：按 commit 定位（`git show --stat`）+ 读目标文件片段；**未**通读全量 diff

## 1. 结论

**有条件可发布**：无「阻断发布」级 blocker 之外的未处置高危；本批次存在 **2 个 blocker 级安全缺口**（建议在发布前修掉或由业主书面接受），其余为 major/minor。

- **未决 finding 数：6**（blocker 2 / major 1 / minor 3）
- 说明：ADR-060 把 Lane C 缺省档由硬拒改为**直接放行**属**业主明示裁决**（ADR-060 §后果 已如实登记「缺省配置下 `rm -rf` / `git push --force` / `curl | sh` 不再有任何拦截」），本评审**不**据此判 blocker，但作为 major 登记在案并要求 Release Note 显著提示。

## 2. 发现列表

### F1【blocker】#220 修复在命令替换嵌套深度 >8 时**fail-open**（可绕过 Lane C）

- **定位**：`crates/core/src/tools/blast_radius.rs:434`（`lane_c_hit_depth` 的深度守卫）
- **事实依据**：
  ```rust
  for body in command_substitution_bodies(command) {
      if depth >= MAX_SUBSTITUTION_DEPTH {   // MAX = 8
          break;                              // ⇒ 返回 None（未命中）
      }
      ...
  }
  None
  ```
  函数注释写「达到上限后不再抽取（按未命中处理，**由上层 fail-closed 口径兜底**）」，但上层并不兜底：
  `classify`（`blast_radius.rs:597`）在 `lane_c_hit` 返回 `None` 后走 `assess_bash`，而 `assess_bash`
  仅在 `write_class == true` 时才把子壳计为 `out_of_scope`（`bash_assess.rs:175` 一带）；
  `echo $(… $(rm -rf /) …)` 的命令位是只读 `echo` ⇒ `write_class=false` ⇒ `classify` 返回 **Lane A**。
- **可利用性**：构造 9 层嵌套 `echo $(echo $(… $(rm -rf /) …))` 即可在 `ask` / `auto` / `strict`
  三档**完全绕过 Lane C 确认**（Lane A 免审批直放）；即 #220 想修的绕过路径原样复活。
- **处置建议**：深度达到上限时按**命中处理**（fail-closed）——`if depth >= MAX_SUBSTITUTION_DEPTH { return Some(LaneCHit{ id: None, label: "LC command substitution body", why: Key::BlastLaneWhyCommandSubstitutionBody }); }`；
  并补一条 >8 层的正向测试（现 `t_lcc_7_3` 只断言「不 panic」，未断言命中）。

### F2【blocker】命令替换提示行 `ApprovalRequest::note` 生产链路**未接 UI**

- **定位**：`crates/cli/src/main.rs:1990`（`ask_tx.send(cmd.text.clone())`）→ `crates/cli/src/tui_session.rs:6844`（`approval_prompt_line(&q)`）→ `crates/shell-tui/src/approval.rs:25`（签名只收 `command: &str`）
- **事实依据**：ADR-060 §4 明确要求「命令替换体内含 Lane C ⇒ 确认框展示原始完整命令**并附一行提示**」（业主裁决 6B/10A）。
  core 侧 `lane_c_decision` 已经 `.with_note(Key::ApprLaneCConfirmSubstitution…)`（`approval.rs:940`），
  但生产桥只把 `cmd.text` 发进 TUI 通道，`note` 字段**全仓仅测试读取**（grep `.note` 在 `crates/cli` 零生产消费点）；
  `approval_prompt_line` 也未扩展入参。⇒ 业主在 TUI 里看到的确认框**没有**替换警告，等于
  在「命令文本不等于执行结果」时给出无警示的确认。
- **处置建议**：`ask_tx` 改传 `ApprovalRequest`（或 `(text, note)`），`approval_prompt_line` 增 `note: Option<&str>` 并渲染该行；补一条 TUI 侧断言。

### F3【major】缺省档（`AutoApprove`）对 Lane C 直接放行，安全默认值被放宽

- **定位**：`crates/core/src/tools/approval.rs:919-923`（`lane_c_bypass` ⇒ `Decision::Allow`）、`approval.rs:1071`（`lane_c_bypass = matches!(mode, ApprovalMode::AutoApprove)`）
- **事实依据**：ADR-027 缺省为 `AutoApprove`，故**零配置**运行时 `rm -rf /`、`git push --force`、`curl | sh` 无任何拦截（仅 `released()` 留痕，且留痕只在交付契约里可见，运行中无提示）。
  这是业主裁决 5C/9A 的直接结果、已如实登记——**不判 blocker**，但属安全面重大放宽。
- **处置建议**：Release Note 首屏显著登记该行为变更；建议后续评估「首次进入 bypass 时一次性告知」「或给 Lane C 保留隐式确认」。留痕已进契约（`ApprovalStack::released` / `contract_lines`）——**这一点实现正确**。

### F4【minor】`eval` / `sh -c` / `bash -c` 等「解释器中转」仍不被 Lane C 判定

- **定位**：`crates/core/src/tools/blast_radius.rs:176`（`WRAPPER_HEADS` 不含 `eval`/`sh`/`bash`）、`blast_radius.rs:354`（逐段只看命令位）
- **事实依据**：`sh -c 'git push --force origin main'` 段首 `sh` ⇒ 不命中 Lane C；`assess_bash` 对未知命令位 `head_is_known=false` ⇒ **Lane B**，而缺省 `AutoApprove` 豁免 Lane B ⇒ 直放。
  该形态**不是本批次引入**（#217 S1 已如此），但 #220 只补了 `$()`/反引号/进程替换三族，未覆盖解释器字符串入参。
- **处置建议**：列为 #220 的后续 issue（或把 `sh -c`/`bash -c`/`eval` 的字符串参数体复用 `lane_c_hit_depth` 递归判定）。

### F5【minor】bgTasks 资源守卫：无「误杀」，但 CPU 采样依赖 `ps` 字段名，Linux 上可能**静默失效**

- **定位**：`crates/core/src/agent/bg_registry.rs:228-241`（`check_resource_limits`）、`bg_registry.rs:172`（`sample_group_cpu_seconds` 用 `ps -axo pgid=,cputime=`）
- **事实依据**：
  - 采样不可用 ⇒ `None` ⇒ 不判超限（`peak_rss_kb == 0` 不判、`cputime` 取不到不判）——**确认不误杀**，与提交说明一致；测试 `s3_check_limits_never_kills_without_data` 覆盖。
  - 但 `cputime` 是 **procps-ng 非标准列名**（Linux 常用 `time` / `cputimes`），若该机上 `ps` 不认此列则整条命令非 0 退出 ⇒ `None` ⇒ **CPU 上限永不触发**（漏杀，且无任何告警）。macOS 上 `cputime` 可用。
  - RSS 峰值口径 = 每 250ms 采样一次（`bg_registry.rs:485` 一带），超限短脉冲任务可逃逸（上限是「峰值」语义但采样是离散的）。
- **处置建议**：`sample_group_cpu_seconds` 失败/不认字段时打一行 warning（或回退 `time` 列），并加「采样失败可见」的测试；在 Release Note 说明 macOS 优先。

### F6【minor】`/cancel <handle>` 路由：**无越权**，但未知 handle 会回落取消主 Run（易误操作）

- **定位**：`crates/cli/src/tui_session.rs:1072-1097`（`slash_cancel_subagent`）、`tui_session.rs:5958`（`subagents` 为 run_tui 局部 `Arc<SubagentRegistry>`）、`crates/runtime/src/subagent.rs:210-236`
- **事实依据**：
  - 注册表在 `run_tui` 内新建（`tui_session.rs:5958`），**per-TUI-会话**，没有跨会话共享或全局注册表 ⇒ 不能取消非本会话的 handle。**未发现越权**。
  - `cancel(handle)` 仅 `Running` 受理并只置该条目的 `Arc<AtomicBool>`（协作式），不影响别的条目 ✓；`cancel_of` 按 handle 精确 `HashMap::get` ✓。
  - 但路由语义：`args` 非空且**非本会话 handle**（例：别的会话的 handle、多词参数 `h1 extra`、已 `remove` 的 handle）⇒ `state_of` 为 `None` ⇒ 返回 `false` ⇒ **落到主 Run 取消臂**，用户本意是「取消某个子代理」实际把自己主 Run 取消。不是越权，但是可误操作的语义空洞。
- **处置建议**：`args` 非空且未命中注册表时，明确回显「未知 handle」并**不**回落主 Run 取消（`/cancel` 无参才走主 Run）。

## 3. 检查过的面（无发现部分）

- **#219 条目标识结构化**：`LaneCHit{ id: Option<LaneCId>, label, why }`（`blast_radius.rs:108-125`）；`lane_c_decision` 只走 `lane_c_hit` 结构化入口，无从中文文案反解编号（`approval.rs:915`，并有源码反回归守卫 `t219_lane_c_decision_uses_structured_id`）；两条不占编号条目 `id=None` 但命中仍走同一入口，放行判定不依赖编号（配置键已删）⇒ **未发现问题**。
- **Lane C 会话级短路收口**：`ApprovalBridge::decide_lane_c_aware` 在 `is_lane_c()` 为真时必问 UI 且 `a` 不置位（`tui_session.rs:1275-1288`）；`is_lane_c` 与 `lane_c_hit` 同源重判命令串而非解析文案（`approval.rs:246`）⇒ **未发现问题**。
- **非交互面硬拒 / 无 UI 桥硬拒**：`lane_c_confirms_in` 只覆盖 Interactive/Auto/Strict；DenyBash/DenyReadonly 与 `prompt.is_none()` 落 `Deny`（`approval.rs:952-968`）⇒ **未发现问题**。
- **bgTasks 整组收口**：`terminate_group(pid, KILL_GRACE)` 与超时/全停同路径，exit_code=137、`DeathCause::ResourceLimit` 计入异常连击（`bg_registry.rs:490-520`）；`spawn_shell` 已 `process_group(0)`（`proc.rs:54`）⇒ 无漏杀（除 F5 的采样面）；无越界 `setsid` 逃逸另有边界声明。

## 4. 未决 finding 数

| 严重度 | 数量 | 编号 |
| --- | --- | --- |
| blocker | **2** | F1、F2 |
| major | 1 | F3 |
| minor | 3 | F4、F5、F6 |
| **合计** | **6** | |

## 5. 放行判断

**有条件可发布**：建议先处置 F1（一行改动 + 一条测试）与 F2（UI 接 `note`）；F3 需在 Release Note 首屏显著登记；F4/F5/F6 可留 issue。
若业主决定带 F1/F2 发布，须在 `docs/tasks/release-0.10.0.md` 现场记录「未决 finding 2 项 blocker，业主明示接受」。
