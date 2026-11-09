# 三平台产物清单（#178 T4）

> 依据：workspace 依赖盘点（`cargo tree` 元数据 + Cargo.toml 实测）+ rust-version 1.96。
> 定位：分发面事实源；发版时按此清单核对产物。brew 摊子另见 ADR 候选 `adr-candidate-homebrew.md`。

## 1. 目标矩阵

| 平台 | Target | 状态 | 安装路径 |
| --- | --- | --- | --- |
| macOS aarch64 | `aarch64-apple-darwin` | **P0（业主主力机，实测过）** | `scripts/install.sh` / `cargo install --path crates/cli` |
| macOS x86_64 | `x86_64-apple-darwin` | P1（本机可交叉，未实测） | 同上（交叉构建需另核） |
| Linux x86_64 | `x86_64-unknown-linux-gnu` | P1（代码无平台门；未实测） | 同上 |
| Linux aarch64 | `aarch64-unknown-linux-gnu` | P2（未实测） | 同上 |
| Windows | `x86_64-pc-windows-{msvc,gnu}` | **评估：暂不承诺**（见 §4） | 源码构建（cargo install） |

产物 = **单个 bin**：`soxbot`（crates/cli `[[bin]]`；其余 crate 均为 lib，无产物面）。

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

## 4. Windows 评估（不承诺的理由）

1. **rusqlite bundled**：MSVC 下可编译（cc 走 cl.exe），但为未测路径；
2. **`rustix`**：依赖面声明支持 Windows，但本仓 runtime 的锁文件/信号处理路径按 POSIX 写（待盘点）；
3. **TUI**：crossterm Windows 后端存在，但 shell-tui 的渲染宽度假设（unicode-width）在 ConPTY 下未验证；
4. **无 CI（R1）**：Windows 构建无自动化验证，每发版手工跑 Windows 机器不现实（业主主力机 macOS）。

→ **裁定建议：Windows 列「源码构建自愿者自行尝试」，产物清单不列 Windows 正式项**；待真实 Windows 用户需求出现再立案。

## 5. 发版产物台账（checklist，release-gate 引用）

每个 P0/P1 target 产出：`soxbot-<version>-<target>.tar.gz` + SHA256，记录到 `docs/tasks/release-<版本>.md`：

- [ ] 版本号 = 完整版 `x.y.z-{hash}`（`SOXBOT_BUILD_HASH` 注入构建）
- [ ] `soxbot --version` 冒烟（每 target 各跑一次）
- [ ] SHA256 台账入 Release Note
- [ ] brew（若 ADR 转 accepted）：formula url/sha256 更新（另案）
