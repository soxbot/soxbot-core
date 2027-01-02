# 三平台产物清单（#178 T4）

> 依据：workspace 依赖盘点（`cargo tree` 元数据 + Cargo.toml 实测）+ rust-version 1.96。
> 定位：分发面事实源；发版时按此清单核对产物。brew 摊子另见 ADR 候选 `adr-candidate-homebrew.md`。

## 1. 目标矩阵

| 平台 | Target | 状态 | 安装路径 |
| --- | --- | --- | --- |
| macOS aarch64 | `aarch64-apple-darwin` | **P0（已发 v0.11.1 资产；安装器端到端实测过）** | 一键安装器 `curl -fsSL https://sox.bot/install.sh \| sh`（下载释放二进制 + SHA-256 校验）/ `scripts/install.sh`（源码构建）/ `cargo install --path crates/cli` |
| macOS x86_64 | `x86_64-apple-darwin` | **P1（已发 v0.11.1 资产；本机交叉构建，未在 x86 macOS 实跑）** | 同上 |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | **P1（已发 v0.11.1 资产；zigbuild，glibc ≥ 2.17）** | 同上 |
| Linux aarch64 | `aarch64-unknown-linux-gnu` | **P2（已发 v0.11.1 资产；zigbuild，glibc ≥ 2.17）** | 同上 |
| Windows | `x86_64-pc-windows-gnu`（自 0.14.0） | **已支持（v0.13.0 发过 msvc 资产 + 安装器端到端实测，ADR-130；0.14.0 改 zigbuild 交叉编译 gnu 资产）** | 一键安装器 `irm https://sox.bot/install.ps1 \| iex`（下载释放二进制 + SHA-256 校验）/ `scripts/build-windows-release.sh`（`cargo zigbuild --target x86_64-pc-windows-gnu`，macOS 亦可交叉编译） |

产物 = **单个 bin**：`soxbot`（crates/cli `[[bin]]`；其余 crate 均为 lib，无产物面）。

发布资产命名（与 `web/install/install.sh` 的规则一致）：
`soxbot-<arch>-<os>.tar.gz`，其中 `arch` ∈ {`x86_64`, `aarch64`}，`os` ∈ {`apple-darwin`, `linux`}；
校验文件 `SHA256SUMS.txt`（每行 `<sha256>  <asset>`）随 Release 一起上传。
例如 `soxbot-aarch64-apple-darwin.tar.gz`、`soxbot-x86_64-linux.tar.gz`。

## 2. 依赖面盘点（产物可移植性的决定项）

| 依赖 | 归属 | 原生依赖？ | 对产物的影响 |
| --- | --- | --- | --- |
| `rusqlite` | core | **是（bundled SQLite C 源码）** | 需 C 编译器（cc）；bundled 模式静态链入，产物无 .so/.dll 依赖。musl 下需 musl-gcc |
| `image` | core | 否（纯 Rust codecs） | 增大产物体积；无系统库依赖 |
| `tokio` | runtime | 否（纯 Rust，mio 除外） | mio 用各平台原生 API（kqueue/epoll/IOCP），无外部库 |
| `rustix` | runtime/shell-tui | 否（libc 系统调用薄封装） | Linux/macOS 原生 syscall；Windows 支持面注意 |
| `crossterm` | shell-tui | 否 | 三平台终端后端均有（Windows Console API） |
| `ureq` | core | 否（默认 rustls） | TLS 走 rustls 纯 Rust，**无 OpenSSL 系统依赖** |
| `prost`/`protobuf` | protocol | 否（纯 Rust） | 构建期 prost-build 需 protoc（见 §3） |
| `serde`/`uuid`/`regex`/`toml` | 各层 | 否 | 无 |

**结论：唯一的原生 C 依赖是 rusqlite(bundled)**；产物形态 = 静态自足 bin（除 libc），链接器就绪即可分发。

## 3. 构建前置差异

| 平台 | 前置 |
| --- | --- |
| macOS | Xcode CLT（clang）；protoc（prost-build） |
| Linux | gcc/clang + glibc 开发头；protoc；musl 目标另需 musl-gcc |
| Windows | MSVC Build Tools（或 MSYS2/MinGW for gnu target）；protoc |

rust-version 锁 1.96（workspace `rust-version`；install.sh 同源机械校验）。

## 4. Windows 评估（当前不支持；移植项 Issue #223）

0.11.1 复核过的**代码层硬约束**（不是「没构建」而是「构建了也跑不起来」）：

1. **Unix 域套接字无 `cfg` 门控**：`crates/runtime/src/server.rs` 无条件 `use tokio::net::UnixListener`；`intercom.rs` / `lifecycle.rs` 用 `std::os::unix::net::UnixStream::connect`；
   → **2026-12-30 已解（#223 M1/T1，ADR-120）**：七处调用点改经 `runtime::transport`（连/听/探活/端点清理的唯一出口）；非 Unix 平台**已实现回环 TCP 传输**（#223 M2，ADR-123：`TRANSPORT_KIND = "loopback-tcp"`，端口写入端点文件）。
2. **POSIX shell**：`crates/core/src/tools/proc.rs` 直接 `Command::new("sh")`，`hooks.rs` 调 `/bin/sh -c`；
   → **2026-12-30 已解判定面（#223 M3/T3，ADR-121）**：`core::tools::shell` 按平台选 shell（Unix `sh -c` / Windows `powershell -NoProfile -Command` 或 `cmd /C`），`proc::spawn_shell` 已改用它；平台可注入 ⇒ **AC-5 判据现在就能跑**。`hooks.rs` 的 hook 是用户配置给的 argv（非硬编码 `sh -c`），无需改。
   → 路径沙箱的 Windows 半边：**已修盘符丢失**（#223 M3/T3，ADR-122：`lexically_absolute` 保留根前缀）；**未做**大小写不敏感 / 8.3 短名 / junction（需 Windows 主机）。
3. **平台门数量悬殊**：全仓约 53 处 `std::os::unix` 引用 vs 约 2 处 `#[cfg(windows)]`；
   → 生产路径的 `std::os::unix::net::Unix*` 已清零（剩下的仅测试代码）；其余 `std::os::unix::fs`（symlink/permissions，多在测试里）仍在。
4. **交叉编译前置**：`cargo check --target x86_64-pc-windows-msvc` 更早卡在 `rusqlite` bundled C 构建（需 MSVC + Windows SDK）；
   → **2026-12-30 已解（#223 M4，ADR-123/125）**：在 Windows 主机上用 MSVC 构建成功（`scripts/build-windows-release.sh` 打包 + `SHA256SUMS.txt`）；本机 macOS 仍缺 MSVC 工具链/SDK。
5. **无 CI（R1）**：每发版手工跑 Windows 机器不现实。

→ **现状：Windows 已可构建 + 安装**（2026-12-30，#223 M1–M5 全部落地）。剩余未覆盖见下。

**#223 进度（2026-12-30）**：M1/T1（transport 抽象，ADR-120）· M3/T3（shell 选择 ADR-121 + 路径根前缀 ADR-122）·
**M2**（回环 TCP 传输 + 端点端口文件，ADR-123）· **M4**（MSVC 构建 + `soxbot-x86_64-pc-windows-msvc.zip`
+ `SHA256SUMS.txt`，`scripts/build-windows-release.sh`）· **M5**（`install.ps1` 已启用）。
实测（Windows 11 x64 / MSVC / Rust 1.96.0）：`cargo build --release --workspace` exit 0 ·
`soxbot.exe --version` → `soxbot 0.13.0-8ed499c5` · `runtime start` + `runtime status` → `running`。

**AC-2 已达成（2026-12-30，ADR-130）**：干净 Windows 上 `irm https://sox.bot/install.ps1 | iex` →
解析 latest `v0.13.0` → 下载 → `checksum OK` → `%LOCALAPPDATA%\soxbot\soxbot.exe` →
用户 PATH 追加 → `soxbot --version` = `soxbot 0.13.0-8ed499c5`（rc=0）。
**资产基线差异（如实登记）**：Windows 资产从 `8ed499c5` 构建而非 tag `v0.13.0`
（Windows 移植落地在 tag 之后，该 tag 树里没有 Windows 代码）；下一版发版时应让 Windows 也走「从 tag 构建」。

**仍未覆盖**：ARM64 资产未产出 · 回环 TCP 传输**无 token 鉴权**（已把运行时根目录收紧到 0700，同机其他用户进不去，ADR-129）·
Windows 上有 12 个 cli 测试因平台语义差异被 `#[cfg(unix)]` 跳过 · 路径语义（大小写不敏感 /
8.3 短名 / junction）未实测。

## 5. 发版产物台账（checklist，release-gate 引用）

每个已发布 target 产出 `soxbot-<arch>-<os>.tar.gz` + 一份 `SHA256SUMS.txt`，上传到对应 GitHub Release（`/releases/latest` 必须指向该版本，安装器据此解析）：

- [ ] 版本号 = 完整版 `x.y.z-{hash}`（`SOXBOT_BUILD_HASH` 注入构建）
- [ ] `soxbot --version` 冒烟（每 target 各跑一次；解包后实跑）
- [ ] SHA256 台账入 Release Note
- [ ] 从线上 `install.sh` 端到端装一次（隔离 `HOME` + 隔离目录）：checksum OK、smoke、默认配置落盘
- [ ] brew（若 ADR 转 accepted）：formula url/sha256 更新（另案）

构建方式（无 CI，R1）：本机 `cargo build --release --target …`；Linux 两目标用 `cargo zigbuild --target …-unknown-linux-gnu.2.17` 固定 glibc ≥ 2.17。
