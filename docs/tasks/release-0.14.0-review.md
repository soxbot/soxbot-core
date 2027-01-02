# 发布评审报告：release/0.14.0

- 评审对象：分支 `release/0.14.0` 自基线 `v0.13.0` 以来的全部 diff（196 笔提交，含 `c74fc79c` Windows gnu 资产改动）
- 基线：`v0.13.0` → HEAD `c74fc79c`（`release(0.14.0): Windows 资产改 windows-gnu 交叉编译（zigbuild）`）
- 评审方式：只读评审，未改代码、未提交、未跑全量门禁（轻轨口径下全量由专用测试机负责，见 AGENTS.md §1）
- 检查面：安全（注入 / 路径沙箱 / 凭据处理）、资源（进程 / 句柄 / 背压 / 无界分配）、架构偏离（AGENTS.md / docs/principles 口径）、门禁判据矛盾

## 结论

**需修复后发布**（0 blocker、2 major、2 minor）。

核心安全口径（R13 明文凭据 fail-closed、沙箱词法规范化保留根前缀、daemon 根目录 0700、Windows 回环 TCP 端点）经 diff 抽查未发现绕过；阻断项集中在新增可配置容量无上限与 onboard 导入未校验落盘。

---

## Findings

### Major

#### M-1 `run.eventCapacity` 无上限：`VecDeque::with_capacity` / 每客户端 `mpsc::channel` 可被配置值撑爆

- 定位：`crates/runtime/src/config.rs:1238-1246`（`validate` 只判 `v < 1`）、`crates/runtime/src/config.rs:268-275`（`resolved_event_capacity` 仅过滤 `> 0` 后原样返回）、`crates/runtime/src/dispatch.rs:137-143`（`VecDeque::with_capacity(capacity.max(1))`）、`crates/runtime/src/dispatch.rs:152`（`attach` 每个客户端 `mpsc::channel(self.capacity)`）
- 证据：`event_capacity` 是 `Option<i64>`（`config.rs:229`）；写 `{"run":{"eventCapacity": 9007199254740992}}` 时 `validate` 通过、`resolved_event_capacity` 返回该值、`with_backpressure` 直接按此值预分配，且每个 `attach` 客户端再开一个同容量通道。超大值会触发 `VecDeque::with_capacity` 的容量溢出 panic 或 OOM abort——配置面 fail-open 成资源耗尽。缺省 256（`dispatch.rs:22`），合法大值（如 65536）也无任何界定。
- 建议：`validate` 与 `resolved_event_capacity` 统一收口一个上限常量（如 `MAX_EVENT_CAPACITY = 1_000_000`），超出即 fail-closed 报错（与 `run.eventBackpressure` 同口径，`config.rs:1250-1260`）；并给 `with_backpressure` 的 `capacity.max(1)` 之外再加 `.min(MAX)` 兜底。补一条 `eventCapacity` 超上限被 `validate` 拒绝的单测。

#### M-2 onboard 导入直接 `std::fs::write` 落 `models.json`，未走配置校验、无备份

- 定位：`crates/cli/src/onboard.rs:410-430`（`import_from`）、对照 `crates/cli/src/onboard.rs:382-386`（`patch_config_json` 落盘前调用 `Config::from_json_validated`）
- 证据：`import_from` 把转换后的段经 `merge_imported_models` 合并后直接 `std::fs::write(&models_path, text)`（`onboard.rs:425`），不调用 `ModelsConfig::parse` / `from_json_validated` 校验最终文本，也不备份既有 `models.json`。转换层虽有逐段校验（`pi_provider_segment` / `opencode_provider_segment` 的 `valid_base_url`、`Api::parse`、明文 key 拒绝，`onboard.rs:237-330`），但：① 现有 `models.json` 若本身非法，`merge_imported_models` 会在不校验的情况下继续合并并重写；② 导入段同 id 静默覆盖既有 provider；③ 写盘失败前无回滚点。`pi_providers` 任一段失败即整批 `Err`（`onboard.rs:337`）这一点是好的，问题在落盘环节未复核最终文本。
- 建议：落盘前对合并后的 `text` 执行 `ModelsConfig::parse`（与 `patch_config_json` 同口径），校验失败则不写；写盘前把既有 `models.json` 备份为 `models.json.bak-<ts>` 或先写临时文件再原子重命名；补一条「既有文件非法时导入不覆盖」的单测。

### Minor

#### m-1 `apiKey` 引用解析用 `trim_start_matches('$')`，会静默接受 `$$VAR` 等畸形引用

- 定位：`crates/core/src/provider/config.rs:405-407`（加载只判 `s.len() > 1 && s.starts_with('$')`）、`crates/core/src/provider/config.rs:628`（解析 `let var = r.trim_start_matches('$')`）
- 证据：`trim_start_matches` 剥除**所有**前导 `$`，故 `$$FOO`、`$$$FOO` 在加载时通过、在解析时被静默折叠为 `FOO`。onboard 导入层同样只判 `starts_with('$')`（`crates/cli/src/onboard.rs:268-271`、`onboard.rs:312-315`），畸形引用会原样写入 `models.json` 并在运行时被折叠。无安全绕过（仍读环境变量），但与 R13「引用形态严格」的 fail-closed 口径不一致。
- 建议：加载与解析统一改为：`strip_prefix('$')` 后要求剩余串匹配 `^[A-Za-z_][A-Za-z0-9_]*$`，不匹配即拒绝；导入层复用同一谓词。

#### m-2 `spawn_with_choice` 未设进程组，与 `spawn_shell` 的整组回收语义不一致

- 定位：`crates/core/src/tools/shell.rs:149-162`（`spawn_with_choice` 直接 `Command::spawn`，无 `process_group(0)`）、对照 `crates/core/src/tools/proc.rs` 的 `spawn_shell`（以独立进程组启动，模块注释与 `terminate_group` 判据依赖此前提）
- 证据：`shell.rs` 模块注释称「真正的进程组回收仍由 `proc.rs` 负责」，但 `spawn_with_choice` 本身不设进程组——若调用方用它启动后调用 `terminate_group`，子进程不在独立进程组内，整组终止判据（ADR-127 / #174 P0-1 口径）不成立。当前 diff 中仅测试在用，生产路径仍走 `proc::spawn_shell`，故定 minor。
- 建议：`spawn_with_choice` 在 Unix 上补 `process_group(0)`（与 `spawn_shell` 同形），或在文档中明确标注「本函数产出的 Child 不可用于 `terminate_group`」并加断言测试。

---

## 已核查未发现问题（防「未看过」误判）

- **路径沙箱**：`crates/core/src/tools/sandbox.rs:99-140` 词法规范化保留 `Prefix`/`RootDir`（修复 Windows 盘符丢失），`..` 弹空仍报 `PathOutsideWorkspace`，`canonicalize` 沿最近存在祖先解析 symlink 逃逸；新增测试 `lexical_root_prefix_is_preserved` 覆盖相对路径与 `..` 越界。
- **凭据明文**：`crates/core/src/provider/config.rs:403-417` `apiKey` 非 `$` 引用即 `CredentialRefused`；onboard pi/opencode 导入明文 key 整段拒绝（`onboard.rs:271`、`onboard.rs:315`）；`SelectedModel.api_key` 标注「仅内存，禁止写日志/落盘」（`config.rs:683-685`）。`SelectedModel` 的 `derive(Debug)`（`config.rs:675`）会把 `api_key` 纳入调试输出——但该派生在 `v0.13.0` 已存在，本批 diff 未触及（本批仅 `Api::parse` 由 `pub(crate)` 改 `pub`，`config.rs` diff 仅此一处），按评审纪律记为**既有问题**，不在本批 findings 计分，建议单独立项。
- **daemon 端点权限**：`crates/runtime/src/paths.rs:143-174` `ensure_root` 后把根目录收紧到 `0700`，失败只留痕不阻断启动（与 ADR-129 口径一致）；非 Unix 回环 TCP 端点端口文件走 `EndpointGuard` 的 Drop 清理（`crates/runtime/src/transport.rs:105-126`）。
- **进程回收**：Windows `signal_group` 用 `taskkill /T /F /PID`、`group_alive` 用 `tasklist /FI` 解析独立字段（`proc.rs` diff），`terminate_group` 非 Unix 分支一次强杀后直接返回，语义差异已在注释中显式声明。
- **构建脚本**：`scripts/build-windows-release.sh`（含 `c74fc79c` 改动）资产名与 `web/install/install.ps1` 的 `pc-windows-gnu.zip` 同源并有 `grep` 守卫；`scripts/build-linux-release.sh` 脏工作区默认拒绝、产物未更新即 fail-closed。未发现注入（`DEPLOY_HOST` 等均作为参数而非拼接进 shell 字符串执行；远端 ssh 块内的 `${HASH}` 来自本地 `git rev-parse`）。
- **背压策略**：`run.eventBackpressure` 值域 fail-closed（`config.rs:1250-1260`），`resolved_*` 绕过 `validate` 时回落缺省且不 panic（`config.rs:278-291`，有测试覆盖）。

## 回归风险评估

- **高**：`tui_session.rs`（+9108 行重构）与 `protocol_runner.rs`（+1345 行新文件）、`server.rs`（+1345 行）——本轮只读抽查了接口与配置接线，未逐行复核；建议发布门仍以测试机 `gate.sh all` 全量结果为准（ADR-228 已按 `v0.13.0` 为基线全量复核通过，本报告不复述该结果）。
- **中**：`run.eventCapacity`/`eventBackpressure` 接入 `daemon.rs:86-91` 的事件总线——M-1 的无上限问题在此路径实际生效；onboard 导入为新增用户面，M-2 的落盘风险在真实 `~/.soxbot/models.json` 上触发。
- **低**：Windows gnu 资产改动（`c74fc79c`）仅脚本 + 安装器 + 文档 4 文件，资产名同源守卫已在脚本内。

## 交付契约

1. 本轮完成：只读评审 `v0.13.0` → `c74fc79c` 的 196 笔提交（抽查安全 / 资源 / 架构 / 门禁四维），报告写入 `docs/tasks/release-0.14.0-review.md`（唯一写入文件）。
2. 本轮改动：仅新增该评审报告；未改任何代码、未提交。
3. 下一步：修复 M-1（容量上限）与 M-2（导入落盘校验 + 备份），复评后方可发布。
4. 选项：A. 先修 M-1 / M-2 再发布；B. 接受 M-2 风险、只修 M-1 发布（不推荐：导入会静默覆盖用户既有 provider 配置）；C. 维持现状发布（不推荐：M-1 可经配置触发 OOM/panic）。
