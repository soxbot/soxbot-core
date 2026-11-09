# ADR 候选：Homebrew 摊子评估（#178 T3 / AC-4）

> **状态：候选（待业主裁定）**。本文只到评估为止；formula 实施是独立决策，裁定通过后另案立案。

## 1. 结论（先说）

**建议：暂缓（defer），里程碑放到 1.x 发布窗口。**

核心理由一句话：brew 的价值 = **预编译产物秒装**；而预编译产物（预编译 tarball 或 bottle）的构建/托管与本项目铁律 **R1（禁止 CI pipeline）** 正面冲突——没有 CI 就要业主手工跑构建+算 SHA256+传 Release，每次发版都是重复人力；只做源码构建 formula（无 bottle）则 `brew install` 退化成「用 brew 下载源码再编译」，与 `scripts/install.sh`（#178 T1）相比**没有增量价值**，还多一层 brew 的 rust 依赖管理。

## 2. 可行路径盘点（证据）

| 路径 | 形态 | 用户体感 | 前置 | R1 冲突 |
| --- | --- | --- | --- | --- |
| **A. 源码构建 formula** | `depends_on "rust" => :build` + `system "cargo", "install", "--locked", "--root", prefix, "--path", "."`（homebrew-core 判例：just.rb） | `brew install` = 下载源码→本机编译（可能数分钟） | 仅需一个 tap 仓库 | **无冲突** |
| **B. 预编译 URL formula（无 bottle）** | formula 按 OS/arch 分支指到 GitHub Release tarball + SHA256 | 秒装 | 需**托管预编译产物**（4 个 target × 每次 Release） | **冲突**：产物构建常规做法是 CI（GHA）——被 R1 禁止；替代 = 业主手工构建+上传 |
| **C. bottle 路线** | `brew bottle` 生成 + `root_url` 指托管；formula 保持源码 url | 秒装（可 `--build-from-source`） | bottle 是**两步流程**：formula 进 tap 后才能 `brew bottle`，自动化常规靠 CI | **冲突**（同 B） |
| **D. cargo binstall** | `[package.metadata.binstall]` 声明产物命名模板；用户 `cargo binstall soxbot-cli` | 秒装（仅限装了 cargo 的用户） | 同样需要 GitHub Release 预编译产物 | **冲突**（同 B） |

证据源：Ivan Carvalho《Homebrew and One-Line Installers for My Rust CLI: Lessons Learned》（2026-02，celq 实操记录）；homebrew-core `Formula/j/just.rb`（源码构建判例）；Homebrew Bottles 官方文档。

## 3. 本项目约束叠加

1. **R1（禁 CI）**：路径 B/C/D 的共同前置「预编译产物」失去零人力自动化。业主手工流程 = 每次发版：`cargo build --release` × 4 target（macOS arm64/x86_64 可本机交叉，Linux 需 cross 工具链，Windows 另议）→ `tar.gz` + SHA256 → `gh release upload` → 更新 formula/binstall 元数据。**估 30–60 分钟/发版**，且手工流程无门禁护栏，出错面大。
2. **发版频率低**（0.x 阶段按 Epic 收口发版，Wave 0 一次 0.5.0 后间隔数周）：秒装收益的场景（高频更新）在本项目不存在。
3. **当前分发面已有底线**：`scripts/install.sh`（cargo install 一键 + 冒烟）满足「README 一条命令装上」的 AC-1 目标——目标用户画像（开发者，已装 rust）覆盖充分。
4. **tap 是独立仓库**：`homebrew-soxbot` 需在 soxbot org 开新仓库，远端面扩大（AGENTS.md §2 远端唯一真相 = GitHub，新仓库即新事实源，管理成本非零）。

## 4. 重新评估触发条件（业主裁定入口）

满足任一即建议重开本 ADR 转 accepted：

- **a.** 业主裁定接受「手工构建+上传」的人力成本（R1 不放开的前提下，~30–60 min/发版）→ 走路径 B（预编译 URL formula，最简、单步、无 bottle 两步坑）。
- **b.** 业主裁定放宽 R1 允许**唯一用途 = release 构建**的受限 pipeline（与现行铁律正面冲突，需修 red-lines.md）→ 路径 C/D 重新入局。
- **c.** 出现非开发者用户画像（无 rust 工具链）→ 秒装刚需，回到 b。
- **d.** homebrew-core 收录门槛达标且社区有需求（本项目 0.x 阶段不现实）。

## 5. 若转 accepted 的实施清单（另案）

1. org 开 `homebrew-soxbot` 仓库（tap，`Formula/soxbot.rb`）；
2. 按裁定路径落 formula（路径 B 参考：url/sha256 按 `OS.mac?`/`Hardware::CPU.arm?` 分支 ×4；`test do` 冒烟 `soxbot --version`）；
3. `scripts/release-gate.sh` 增补「产物清单与 SHA256 台账」步骤（本地手工执行，非 CI）；
4. README 增补 brew 安装段（与 install.sh 并列，注明 tap）。

## 6. 风险登记

| 风险 | 缓解 |
| --- | --- |
| 手工产物流程 SHA256 抄错 → 安装损坏 | 产物台账走机械脚本生成（release-gate 增补），不手抄 |
| tap 仓库与主仓版本漂移 | formula 里 version 字段从 Release tag 取，台账双向校验 |
| --build-from-source 用户路径在路径 B 不可用 | formula 同时保留 `depends_on "rust" => :build` 源码分支（B+ A 双形态） |
