# ADR-125：#223 M4 发布资产打包 + M5 启用 `install.ps1`

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223（native Windows port）；ADR-120/121/122/123（M1/M3/M2）

## 1. 背景

#223 的 M1/T1（transport 抽象）、M2（Windows 回环 TCP 传输）、M3（shell 选择 + 路径根前缀）
已在 ADR-120/121/122/123 落地。剩余两块是 **M4（MSVC 构建 + 发布资产）** 与
**M5（启用 `install.ps1`）**，此前都标注「需要 Windows 主机或 MSVC 工具链」。

本轮在真 Windows 主机（`oneto@192.168.3.23`，Windows 11 x64 / MSVC / Rust 1.96.0）上做完了这两块。

## 2. 裁定

### M4：构建 + 打包

新增 `scripts/build-windows-release.sh`：

- **只在原生 Windows 上跑**（`uname -s` 为 `MINGW*/MSYS*/CYGWIN*`）；其它平台 **rc=2 fail-closed**
  （实测 macOS 上跑 → `必须在原生 Windows 上运行（当前 uname=Darwin）`，rc=2）。
- `--skip-build` 复用已有 `target/release/soxbot.exe`；`--out DIR` 指定输出目录（默认 `dist/`）。
- 默认设 `CARGO_NET_OFFLINE=true`（无外网主机也能编；本机实测靠 macOS 侧 `cargo vendor` 传的依赖）。
- 产物名与安装器**同源**：脚本里 `ASSET=soxbot-x86_64-pc-windows-msvc.zip`，并在启动时
  grep `web/install/install.ps1` 是否含 `pc-windows-msvc.zip` ⇒ **两边不一致即 rc=2**
  （防「改了资产名没改安装器」的失配）。
- 打包用 `zip`（有则用）否则回落 PowerShell `Compress-Archive`；MSYS 下用 `cygpath -w` 转
  Windows 路径（**实测踩过**：`Compress-Archive` 不认 `/c/...`）。
- 校验和写 `SHA256SUMS.txt`（`<sha256>  <asset>`，与 `install.ps1` 的解析一致）。
- 产物自检：zip 里必须有 `soxbot.exe`（有 `unzip` 时验）。

### M5：`install.ps1` 启用

- 去掉头部「NOT ENABLED YET / Windows is not supported yet; use WSL」声明，改为已启用 +
  资产名来源（`scripts/build-windows-release.sh`）+ **ARM64 资产未产出**的诚实边界。
- 安装器逻辑本身**未改**（下载 → 校验 → 解压 → 装到 `%LOCALAPPDATA%\soxbot` → 加 PATH），
  它原本就按 `soxbot-<arch>-pc-windows-msvc.zip` 命名解析。

## 3. 实测证据（Windows 11 x64）

| 项 | 命令 | 结果 |
| --- | --- | --- |
| AC-1 构建 | `cargo build --release --workspace` | **exit 0**，5m13s，`soxbot.exe` **17,744,896** 字节 |
| 打包 | `bash scripts/build-windows-release.sh --skip-build` | zip **6,978,359** 字节 + `SHA256SUMS.txt` |
| 校验和 | — | `6124a0a17e1d59f360c0495bb1a05267bdaacabf631e77763d53e9a8e33b6f63` |
| 可复现 | 手工打包 vs 脚本打包 | **SHA-256 一致**（两次独立打包同一哈希） |
| AC-3 版本 | 解压 zip → `soxbot.exe --version` | **`soxbot 0.13.0`**，rc=0 |
| 冒烟 | `soxbot.exe --help` | rc=0 |
| **AC-4 单次运行** | `soxbot.exe -p "say hi" -a`（mock provider `tests/e2e/mock-provider.py canned`） | **rc=0**，输出 `E2E-VT100-OK`，mock 收到 1 次 CONN |
| **AC-5 shell 工具** | `soxbot.exe -p "run a command" -a`（mock 发 `echo ADR30_INJECT_PAYLOAD` 的 bash 工具调用） | **rc=0**，req-2 含 `ADR30_INJECT_PAYLOAD` ⇒ shell 工具在 Windows 上真跑通（走 `sh -c` 会当场失败） |

## 4. 不做 / 边界（诚实登记）

- **AC-2（`install.ps1` 一行命令真跑）未验**：需要 GitHub Release 上真挂着资产（本机无外网，
  且发布动作属业主）。
- **AC-5 的判定层**另有单测（ADR-121 `t3_windows_never_uses_sh` 断言 Windows 两个家族都不选 `sh`/`-c`），与真机实测互证。
- **ARM64 资产未产出**（脚本的 `aarch64` 分支保留，缺资产时安装器下载会 fail-loud）。
- **hooks 不需要改**（核实结论，ADR-126）：`hooks.json` 的 `command` 是 argv 形、`run_hook_process` 不经 shell；`/bin/sh` 只在测试夹具里。
- **回环 TCP 传输无鉴权**（ADR-123 §2.1 边界）。
- Windows 上 12 个 cli 测试因平台语义差异被 `#[cfg(unix)]` 跳过。
- 路径语义（大小写不敏感 / 8.3 短名 / junction）未实测。
