# 独立评审报告 — 0.11.1 发布批次（release gate MANUAL 步）

- 评审者：独立评审子代理（与实现者隔离，只读，未修改任何被评审文件）
- 日期：2026-12-19
- 分支 / 范围：`release/0.11.1`，`git diff v0.11.0..HEAD`（实际 **11 文件，+308/-23**）
  - 代码：`crates/cli/src/init.rs`、`crates/cli/src/main.rs`、`crates/core/src/i18n/messages.rs`
  - 安装器：`web/install/install.sh`、`web/install/install.ps1`
  - 文档/记账：`README.md`、`docs/deploy/README.md`、`docs/tasks/release-0.11.1.md`、`docs/design/decisions/adr-064-release-0.11.1-contract-compat.md`
  - 版本：`Cargo.toml`、`Cargo.lock`（仅 workspace 版本号 0.11.0 → 0.11.1，**无新增/变更依赖**）
- 额外读取的上下文：`crates/runtime/src/run.rs`（`failure_contract`）、`crates/cli/src/lib.rs`、`crates/cli/tests/cli_entry.rs`、`crates/runtime/src/paths.rs`、`scripts/coverage-ignore.txt`、`scripts/release-gate.sh`

> 行号约定：以下 `文件:行` 一律取搜索工具报告的行号（1-based），每条同时给出**符号名或原文片段**以便定位；行号有 ±1 偏移时以片段为准。

## 结论

**不可发布**（2 个 blocker）。代码主体设计合理、边界处理（EOF / 空行 / 大小写 / 非 TTY / 幂等）经核对成立，但有两处必须先收口：**发布门证据自相矛盾**、**`-p` 面的 stdout 契约被初始化报告污染且拒绝分支丢掉交付契约**。

---

## BLOCKER

### BLOCKER-1 — 发布门证据未落盘且自相矛盾（R3）

- 定位：`docs/tasks/release-0.11.1.md:37`（§2 表中 `bash scripts/gate.sh all | PASS（见 §3）` 那一行）、`:41`（§3 正文的「（待执行）」）；旁证 `docs/design/decisions/adr-064-release-0.11.1-contract-compat.md:46,48`（§验证）
- 事实：
  - §2 写 `| 2026-12-19 | bash scripts/gate.sh all | PASS（见 §3） |`
  - §3 正文只有「（待执行）」——被引用的证据是空的。
  - 同一批提交的 ADR-064 却已写明具体数字：「`gate.sh all`：passed=11 failed=0 not_implemented=0」「`negative-tests.sh` passed=84 failed=0 skipped=0（4 项 NA）」。
- 理由：AGENTS.md 铁律 R3「禁止为尽快收口而跳过、弱化、伪造门禁/测试/评审」。发布门结论在**没有落盘输出**的情况下被写进 Release Note 与 ADR，且两处口径不一致（一处「待执行」、一处已有 11/84 这样的精确计数）。评审者无法复算这些数字（本步只读、不跑门禁）。
- 建议（三选一，须落盘）：
  1. 在 §3 贴 `bash scripts/release-gate.sh`（或 `gate.sh all` + `negative-tests.sh`）的**原始 SUMMARY 行**，并让 §2 的「PASS」指向它；
  2. 若尚未执行，把 §2 改为「待执行」，同时把 ADR-064 §验证 的数字改为「待补」——**不允许**保留无出处计数；
  3. 若数字来自较早一次本地运行，注明运行时间/命令/输出片段。

### BLOCKER-2 — `-p` 面 stdout 契约被初始化报告污染；拒绝分支丢掉「失败也要交付」

- 定位：`crates/cli/src/main.rs:114`（`println!(Key::AutoInitCreated…)`）、`:115-119`（逐文件 `println!`）；对照 `crates/cli/src/main.rs:497`（`-p 成功 exit 0；失败/取消/前置错误 exit 1（失败也要交付：两种路径都打印契约）`）、`:711`/`:774`（既有前置失败一律 `println!(out.contract)`）、`:825`/`:876`（`--mode rpc` 时 stdout = 帧流，`RpcProjector::new().error(&e)` 直接写 stdout）
- 问题 A（stdout 污染）：同一函数里，提示与拒绝走 **stderr**（`:102` `eprint!`、`:109` `eprintln!`），成功报告却走 **stdout**（`:114-119`）。而 `-p` 的 stdout 是**机器可读面**：
  - `--mode rpc` 下 stdout 是帧流（`main.rs:820-831` 的 `if mode == RunMode::Rpc` 分支直接 `stdout.write_all(bytes)`），此时插入 `已创建默认配置：…` 与 `  created  /Users/…/.soxbot/config.json` 会**破坏帧流解析**（客户端按帧解码会读到非帧字节）；
  - 即便非 rpc，`-p` 的 stdout 是「交付契约」展示层产物（快车道台账 §26.4 判例：契约面语种与内容受约束）。
- 问题 B（契约缺失）：v0.11.0 在 TTY + 缺 config 时走 `Config::load` 失败 ⇒ `println!(out.contract)` + exit 1（契约完整）。新路径在 **交互 TTY + 缺配置 + 用户拒绝/EOF** 下直接 `eprintln!` + `exit(1)`（`:109-110`），**既不打印交付契约，也不打印 `emit_warnings`**（`emit_warnings` 在 `:764`，被这次提前退出整体跳过；`:718` 在它之前）。同一「前置失败」类别在 `-p` 面出现了两种不同输出形态，与 `main.rs:497` 的成文承诺冲突。
- 建议：
  1. 把 `:114-119` 三处 `println!` 全部改为 `eprintln!`（与提示同流；TUI 分支同理，人眼可见性不受影响）；
  2. 拒绝分支在 `-p` 面改为：`println!("{}", soxbot_runtime::run::failure_contract(&Key::AutoInitDeclined.get(lang)).contract);` + exit 1（或在 `cmd_run_print` 的调用点传入「是否契约面」，让 `ensure_initialized_or_exit` 只知道流而不猜模式）——最低限度要保证**契约行仍是 stdout 上唯一的人类文本**；
  3. 把 `ensure_initialized_or_exit` 的调用点移到 `emit_warnings` **之后**（`:718` 目前早于 `:764`），或用同一提前退出点统一补打 warnings，避免解析期告警被吞。

---

## MAJOR（不阻塞 rc，但建议本次修掉）

### MAJOR-1 — 非交互行为「逐字节不变」缺二进制级回归测试

- 定位：`crates/cli/src/main.rs:87-122`（新函数无集成测）；`crates/cli/tests/cli_entry.rs`（全文件无相关用例；`crates/cli/src/init.rs:349-385` 只测两个纯函数）
- 理由：ADR-064 §2 与 Release Note 都把「非交互环境行为**逐字节不变**」写成兼容性结论，这是本批次**唯一的对外兼容承诺**，但没有任何机械判据。`main.rs` 在 `scripts/coverage-ignore.txt:26` 被整文件排除覆盖率（测量口径 C），意味着这段新增 36 行的三个分支（非 TTY 直接返回 / 拒绝 exit 1 / 同意后初始化）**既不在覆盖率口径内，也没有行为测**。按 AGENTS.md §1「轻轨覆盖率口径：有对应测试 + 不得下降」，新行为须有对应测试。
- 建议：在 `crates/cli/tests/cli_entry.rs` 增一条 `tc_auto_init_non_tty_behaviour_unchanged`：临时 `SOXBOT_HOME`（空）→ `bin().args(["-p","x"]).env("SOXBOT_HOME",tmp).stdin(Stdio::null()).output()`，断言 (a) 未创建任何 `config.json`/`models.json`，(b) exit 1，(c) stdout 首行仍是既有契约文本（与 `tc_ac7_3` 同源断言）。再加一条断言交互提示不会在无 tty 时出现（stderr 不含 `[y/N]`）。

### MAJOR-2 — `install.sh` 仍把 Windows 用户指向被禁用的 `install.ps1`

- 定位：`web/install/install.sh:44`（本次 diff 未改，`err "unsupported OS: $(uname -s) (Windows: use install.ps1)"`）对照 `web/install/install.sh:11`（本次改为「Windows: not supported yet — use WSL」）与 `web/install/install.ps1:1-4`（本次改为「NOT ENABLED YET」）
- 理由：同一文件内、同一次改动留下**用户可见的自相矛盾**：Linux/macOS 之外的 OS 会收到 `unsupported OS: Darwin… (Windows: use install.ps1)`，而 `install.ps1` 自己说未启用、`docs/deploy/README.md:22-24` 说运行它会报「no release asset for this platform」。这就是把用户送到死路。
- 建议：改为 `*) err "unsupported OS: $(uname -s) (Windows: not supported yet — use WSL and re-run this script)" ;;`，与文件头 `:11` 一致。

### MAJOR-3 — 网站侧脚本同步无证据，README 承诺的一键安装可能拿到旧脚本

- 定位：`docs/deploy/README.md:17-19`（同步纪律）、`README.md:32-40`（对外承诺 `curl -fsSL https://sox.bot/install.sh | sh`）、`docs/tasks/release-0.11.1.md:29`（「安装器安装后创建默认配置」）
- 理由：本仓库**不是**分发源，实际分发的是 `website` 仓库的 `public/install.sh`（文档自陈）。本次同时（a）把该 URL 提为 README 首选安装路径，（b）声称安装器会创建默认配置，但没有任何一处记录「网站副本已同步」。R1 禁 CI ⇒ 没有机制能自动发现漂移，用户装到的可能是**没有 step 6** 的旧脚本，届时 README 的第三段承诺落空。此外 Release Note §6 的回滚方案（`revert 04470e51`）**回滚不到网站仓库**，回滚预案有盲区。
- 建议：在 `docs/tasks/release-0.11.1.md` §6 补一行「本次已同步 `web/install/install.sh` → website `public/install.sh`（时间/方式）」，并把该同步动作列入 §3 或发布门 checklist；回滚方案同时注明「需同步回滚网站副本」。

### MAJOR-4 — Release Note 的批次范围与评审范围数字已过期

- 定位：`docs/tasks/release-0.11.1.md:15-18`（commit 列表）、`:48`（「`git diff v0.11.0..HEAD`（7 文件，+189/-16）」）
- 事实：`git log --oneline v0.11.0..HEAD` 实际含 **5** 个 commit（另两个：`ede57b26` release 版本号抬升、`cb05f1cd` ADR-064），文中只列 3 个；`git diff --stat` 实际为 **11 文件 +308/-23**，不是 7 文件 +189/-16。被引用为「评审范围」的数字与评审者实际看到的范围不符，会让后来者误判评审覆盖面。
- 建议：按 `git log --oneline v0.11.0..HEAD` 与 `git diff --stat` 的当前输出重写这两处（`ede57b26` 也应出现在批次表里——它抬升了版本号，属对用户可见的发布动作）。

---

## MINOR

### MINOR-1 — i18n 注释与实际 TTY 判据不一致（stdout vs stderr）

- 定位：`crates/core/src/i18n/messages.rs:1344`（「只在**交互终端**（stdin 与 stdout 均为 TTY）才问」）vs `crates/cli/src/main.rs:93`（判据是 **stdin 与 stderr**）
- 理由：题目与实现不符，且这处判据正是行为契约的关键（`-p` 的 stdout 常被重定向，用 stderr 判才是对的；注释却写成 stdout，会让后续维护者「按注释改代码」而破坏 `soxbot -p … > out.txt` 的可用性）。
- 建议：注释改为「stdin 与 stderr 均为 TTY」；顺手在 `main.rs:82-85` 的文档注释里写明「为什么不用 stdout 判（stdout 可被重定向）」，把理由沉淀下来。

### MINOR-2 — `missing_defaults` 用 `Path::exists()`，破损符号链接被当作「缺失」

- 定位：`crates/cli/src/init.rs:322-328`（`.filter(|path| !path.exists())`）
- 理由：`exists()` 跟随符号链接，**指向不存在目标的符号链接**返回 `false` ⇒ 判为缺失 ⇒ 用户回答 `y` 后 `run_init_with` 的 `path.exists()` 同样为 false ⇒ `std::fs::write` **穿过该符号链接**写到链接目标（可能落在 `~/.soxbot/` 之外的任意路径）。虽然前提是攻击者已能在用户家目录放置符号链接（低危），但这与本函数注释「只判『文件不存在』」的字面含义不符，且在 `curl | sh` 自动执行 `--init` 的场景下（`install.sh:122`）是**无人值守**写盘。
- 建议：改用 `path.symlink_metadata().is_ok()` 判「条目存在」（存在即不报缺失，交给 `Config::load` fail-closed），或在 `run_init_with` 写盘前对该路径做 `symlink_metadata` + 拒绝非常规文件（`!md.is_file()` ⇒ 报 `InitError::Write`）。并补一条单测钉住该行为。

### MINOR-3 — 安装器新增的 `$HOME` 展开在 `set -u` 下裸用

- 定位：`web/install/install.sh:117`（`soxbot_home="${SOXBOT_HOME:-${HOME}/.soxbot}"`）
- 理由：脚本 `set -eu`（`install.sh:18`）；若 `HOME` 未设（容器/`env -i` 场景），`${HOME}` 触 `unbound variable` 直接终止，而此时二进制**已安装完成**——用户会看到安装「失败」但文件其实已就位。既有 `install.sh:92`（`destdir="${HOME}/.local/bin"`）有同样风险（旧有问题），但本行是**新增**且发生在安装末段。
- 建议：`soxbot_home="${SOXBOT_HOME:-${HOME:-}/.soxbot}"`，并在 `$soxbot_home` 为空或等于 `/.soxbot` 时跳过 step 6 只打印提示。

### MINOR-4 — 新增行未按 rustfmt 收敛（`max_width=100`），且 `use` 风格与同文件不一致

- 定位：`crates/cli/src/main.rs:114`（`println!(\"{}\", Key::AutoInitCreated.render(…))` 单行超 100 列，超 `rustfmt.toml` 默认 `max_width`）、`:92`（函数内 `use std::io::IsTerminal;`）
- 理由：`rustfmt.toml` 存在且 `edition=2024`，但 `scripts/` 中没有 fmt 门禁（已核：`grep -r "cargo fmt" scripts` 无命中）⇒ 不会被拦。`:92` 的「函数内 `use`」与同文件其它位置（`:1863` `std::io::IsTerminal::is_terminal(&std::io::stdin())` 全限定写法）风格不统一。
- 建议：对 `crates/cli/src/main.rs` 跑一次 `cargo fmt`；`:92` 改为与 `:1863` 相同的全限定写法或提到文件顶部（与既有 `use` 块合并）。

### MINOR-5 — 安装器的「已初始化」判据与 CLI 语义分叉

- 定位：`web/install/install.sh:118`（`-f config.json && -f models.json` 才算已初始化）
- 理由：与 `missing_defaults` 的语义一致（都只看两个文件是否存在），这点没错；但结果是：**已持有两个文件的用户永远不会经由安装器拿到 `roles/EXAMPLE.toml`**（`run_init_with` 会顺带创建它）。同一台机器上「走安装器」与「手跑 `soxbot --init`」会得到不同结果，排障时容易误判。
- 建议：要么在 README/安装器输出里说明「示例角色只在缺失配置时随初始化创建，可随时 `soxbot --init` 补齐」，要么把安装器 step 6 改为「只要任一默认文件或 `roles/EXAMPLE.toml` 缺失就跑 `--init`」（`--init` 本身幂等，不覆盖）。

### MINOR-6 — `-p --runtime attach/url` 也会被要求初始化本地配置

- 定位：`crates/cli/src/main.rs:718`（调用点在 `attach::decide` 之前）
- 理由：`--runtime attach` / `--runtime <url>` 是要**连上已有 daemon**，本地 `~/.soxbot/config.json` 在这两条路径上并不被本进程消费（`:725-732` 直接进 `cmd_run_attach` 后 `return`）。现在这几条路径的交互 TTY 用户会被问「是否创建默认配置」，属于多余的一次写盘询问。
- 建议：把 `ensure_initialized_or_exit` 移到 `attach::decide` 之后的 `Local` 分支里（即 `:724` 的 `AttachDecision::Local => {}` 处），或加一句「仅 `Local` 与 `SpawnDaemon` 需要本地配置」的理由注释。（`SpawnDaemon` 确实需要——daemon 用的就是同一份 home。）

---

## NIT

- `web/install/install.sh:11` vs `:113-116`：step 6 注释「Create ~/.soxbot/… when absent (never overwrites)」很好，但**没有一句提示用户这是安装器在替他们写家目录**；建议 `msg "config: creating default files in …"` 补一句「（可用 `SOXBOT_HOME` 指定其它位置；不想自动创建可设 `SOXBOT_HOME` 到临时目录）」，或提供 `SOXBOT_NO_INIT=1` 跳过开关。
- `web/install/install.sh:15`：`SOXBOT_VERSION   install a specific tag (e.g. v0.11.0)` —— 示例 tag 仍写 0.11.0，可顺手更新为最近发布版本（无功能影响）。
- `README.md:40`：「installs it into your PATH」——安装器实际只**提示** PATH（`install.sh:103-104` 打的是 `export PATH=…` 建议行，仅当 `/usr/local/bin` 可写时才天然在 PATH 内），措辞略强于行为。
- `docs/deploy/README.md:20-21`：连续两个空行，markdown 上多余。
- `crates/cli/src/main.rs:114`：文案「已创建默认配置：{root}」后紧跟逐文件 `created/skipped` 列表；当只有 `models.json` 缺失时，用户会看到「已创建默认配置」+ 一行 `skipped …config.json`，语气略别扭。可改为「配置目录已就绪：{root}」。
- `crates/cli/src/init.rs:333`（`pub fn prompt_accepts`）接受 `"  y  "`：`trim()` 后判定，行为符合预期；但 `read_line` 已带换行，`trim()` 与 `trim_end()` 效果等价 —— 现状无害，仅提示不必两次规范化。

---

## 已检查、未发现问题的面（供判断评审覆盖面）

1. **正确性边界**
   - EOF：`read_line` 返回 `Ok(0)` ⇒ 空串 ⇒ `prompt_accepts("") == false` ⇒ 拒绝，无写盘（`main.rs:103-110`、`init.rs:333-336`）；`Err` 经 `.unwrap_or(false)` 同样拒绝。✓
   - 空行 / `n` / `no` / `maybe` / `yep` / `1` / 非 ASCII：单测 `prompt_accepts_only_explicit_yes`（`init.rs:375-383`）逐项钉住。✓
   - 大小写与首尾空白：`to_ascii_lowercase` + `trim`，单测覆盖 `"Y"/"YES"/"  y  "/"Yes\n"`。✓
   - 非 TTY：`:93` 提前 `return`，**无输出、无写盘**，回落到既有 `Config::load` fail-closed 路径。✓
   - 文件存在但损坏：`missing_defaults` 只看存在性，不重建（注释 `init.rs:320` 已声明），`Config::load` 仍 fail-closed。✓
   - 重复运行幂等：`run_init_with(paths, false)` 逐文件 skip，单测 `missing_defaults_reports_both_then_none_after_init` / `…only_the_absent_one` 覆盖「全部缺失 / 仅缺一个」两种形态。✓
   - 版本号一致性：`Cargo.toml` 0.11.1，`Cargo.lock` 六个 workspace 成员同步，`version_line()` 由 `env!("CARGO_PKG_VERSION")` 自同步（`crates/cli/src/lib.rs` 的断言不冻结字面量）。✓
   - 与既有入口的次序：`--init` 走 `cmd_init`，不经过新函数（无递归/自触发）；`--help`/`--version`/`doctor`/`runtime` 子命令均不受影响。✓

2. **安全**
   - 无路径遍历：`missing_defaults` 只把 `config.json` / `models.json` 两个固定名 join 到 `paths.root()`（`init.rs:322-328`），外部输入不参与路径构造。✓
   - 无静默写盘：写盘前必有 TTY 判定 + 显式 `y/yes`；默认拒绝（fail-safe）；拒绝时打印可执行的补救命令（`--init`）。✓（破损符号链接的边角见 MINOR-2；安装器自动写盘见 NIT 第一条）
   - 不写机密：默认模板 `apiKey` 仍是 `$OPENAI_API_KEY` 引用（`init.rs:222`），不含字面密钥；打开的文件权限由 `fs::write` 默认 umask 决定（既有行为，未在本批变化）。✓
   - 安装器不引入新网络/提权路径：step 6 只调用**已安装且校验过 SHA-256** 的二进制（`install.sh:122`），不 curl、不 sudo；失败被 `if !` 捕获，不中断安装。✓

3. **资源 / 阻塞**
   - 无新增线程、无文件句柄滞留、无 `unwrap()` 于生产路径（`main.rs` 里唯一可能 panic 的是 `Key::render` 的 arity 断言，而 `AutoInitPrompt`/`AutoInitCreated` 各 1 占位符、传 1 参；`AutoInitDeclined` 0 占位符、用 `get` 不走 `render`）。✓
   - `read_line` 只在 stdin 为 TTY 时执行，不会在管道/CI 下阻塞。✓

4. **风格与一致性**
   - i18n：3 个新键 zh/en/ja 齐全（`messages.rs:1346/1352/1358`）；`catalog!` 宏按穷尽 `match` 生成 ⇒ 漏语言编译失败；`Key::ALL` 由表派生，与枚举不可能不一致；`CATALOG_SIZE_FLOOR=590` 是 `>=` 下界，新增键只会抬高。三面文案互异（非机器翻译占位），en 面零 CJK/全角标点（`AutoInitDeclined.en` 用半角 `:` 与 `—`）。✓
   - 测试命名与注释风格与同文件既有用例一致（`tc_*` / 中文断言消息含变量插值）。✓
   - 文档与代码：README 第三段、`docs/deploy/README.md`、ADR-064 §2 对行为的描述与实现一致（唯二例外见 MINOR-1 的注释、MAJOR-2 的错误提示）。✓
   - 无新增依赖、无 `.github/workflows/`（R1 满足）、提交身份为 `liangbo-odn <liangbo@onedotnet.com>` 且无 Co-authored-by（R2 满足，已核 5 个 commit 的 author 字段）。✓

## 建议的收口顺序

1. BLOCKER-2（`main.rs:114-119` 改 stderr + 拒绝分支补契约 + 调用点后移）— 改动小、影响面窄。
2. BLOCKER-1（落盘 §3 实测 SUMMARY，对齐 §2 / ADR-064 §验证）。
3. MAJOR-1（补一条二进制级非交互回归测）、MAJOR-2（`install.sh:44` 提示词）。
4. MAJOR-3 / MAJOR-4（记账：网站同步留痕、范围数字重写）。
5. MINOR / NIT 按余量处理。
