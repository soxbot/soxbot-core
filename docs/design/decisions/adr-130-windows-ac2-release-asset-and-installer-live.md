# ADR-130：#223 AC-2 达成——发布 Windows 资产 + `sox.bot/install.ps1` 上线

- **状态**：accepted（轻轨，2026-12-30）
- **日期**：2026-12-30
- **关联**：Epic #223（native Windows port）；ADR-125（M4/M5 打包与安装器）；ADR-123（M2 传输）

## 1. 背景

#223 的 6 条 AC 中 5 条已有真机证据（AC-1 构建 / AC-3 版本 / AC-4 单次运行 /
AC-5 shell 工具 / AC-6 daemon 可达）。唯一缺口是 **AC-2**：

> 干净 Windows 主机 · `irm https://sox.bot/install.ps1 | iex` · 下载并校验
> `soxbot-x86_64-pc-windows-msvc.zip` · 装出 `soxbot.exe`

业主于 2026-12-30 选择「我挂资产 → 你验收 AC-2」（选项 A），本轮执行。

## 2. 查到三处缺口（都不是「点一下上传就有」）

| # | 缺口 | 证据 |
| --- | --- | --- |
| 1 | `https://sox.bot/install.ps1` **返回站点首页 HTML**，不是脚本 | `curl` 得 `200 text/html` 34613 字节；网站仓库 `public/` 只有 `install.sh`。⇒ `irm … \| iex` 会去执行一段 HTML |
| 2 | **Windows 主机 DNS 坏**（活动网卡 DNS 为 `0.0.0.0`） | `Resolve-DnsName sox.bot` 失败；但 `Test-NetConnection` 到 `223.5.5.5:53` 与两个目标 IP 的 443 均为 True |
| 3 | Release `v0.13.0` 无 Windows 资产，且**其 tag 树里没有 Windows 代码** | `git cat-file -e v0.13.0:crates/runtime/src/transport.rs` → 不存在 |

缺口 3 是**范围问题**而非操作问题：Windows 移植（M1–M5）落地在 `v0.13.0` 之后 59 个提交，
该 tag 的树编不出 Windows 二进制。故 Windows 资产不能声称「从 tag 构建」。

## 3. 裁定

### 3.1 资产挂 `v0.13.0`，但**如实登记构建基线不是该 tag**

- `releases/latest` 仍是 `v0.13.0`（`gh api …/releases/latest` 实测）⇒ `install.ps1` 解析到的
  就是它；新开一个 tag 会牵动发布门五步 + Release Note，与「达成本条 AC」不成比例。
- 于是上传到 `v0.13.0`，并在 Release 正文写死：Windows 资产从 `8ed499c5`（当日 main HEAD）
  构建、版本行 `soxbot 0.13.0-8ed499c5`；四个 Unix 资产仍从 tag 构建、未受影响。
  **不假装它来自 tag**。

### 3.2 `SHA256SUMS.txt` 合并 5 行，不覆盖

两个安装器各按资产名取自己的行（`install.sh`: `grep " ${asset}$"`；`install.ps1`:
`Where-Object { $_ -match "\s<asset>$" }`），故**原 4 行必须保留**。做法：下载原文件 →
追加 Windows 行 → `sort -k2` → 重传（实测 388 → 488 字节，5 行）。

上传踩坑记录：`gh release upload … /tmp/SHA256SUMS.merged.txt#SHA256SUMS.txt` 的 `#` 重命名
**没生效**，多出一个 `SHA256SUMS.merged.txt` 资产且 `SHA256SUMS.txt` 仍是旧的。改为
「先 `delete-asset` 删掉误传件 + 把文件放进目录并以正确文件名重传」。

### 3.3 网站侧补 `install.ps1`（唯一真源仍是产品仓库）

`www.sox.bot`（Cloudflare Pages，手动部署）新增 `public/install.ps1`（从
`web/install/install.ps1` 复制，逐字节一致）与 `public/_headers` 的 `/install.ps1` 规则
（`max-age=0, must-revalidate` + `X-Robots-Tag: noindex`，与 `/install.sh` 同口径 —— 安装器
是"每次都要新"的文件，不能长缓存）。构建 `bun run build` + `docs-check: OK`，再
`wrangler pages deploy` 部署。实测 `https://sox.bot/install.ps1` → `200`、
`application/octet-stream`、4443 字节、与仓库文件 `diff` 相同。

> 顺带记：`web/install/install.ps1` 是产品仓库的唯一真源，网站侧是复制品 —— 与 `install.sh`
> 的既有同步纪律一致（`docs/deploy/README.md` 已写明该纪律）。

### 3.4 打包脚本补 `SOXBOT_BUILD_HASH`（**真缺陷**，commit `8ed499c5`）

上一轮 ADR-125 的成品 `--version` 输出 `soxbot 0.13.0`（无 hash 段），违反 AGENTS.md §5
「构建产物 = `x.y.z-{commit-short-hash}`」，且 `version_check_is_enabled()` 会因无 hash
而恒假（只有正式构建才查更新）。修法：

- `DO_BUILD=1` 时注入 `SOXBOT_BUILD_HASH`；hash 来源两条：① 环境变量显式给（**无 `.git`
  的源码副本主机走这条** —— Windows 主机就是这种）；② 否则 `git rev-parse --short HEAD`
  并要求工作区干净（`SOXBOT_ALLOW_DIRTY=1` 放行）。
- 两条都没有 ⇒ **rc=2 fail-closed**（不伪造 hash）。

### 3.5 Windows 主机 DNS 修复（环境，非仓库改动）

活动网卡（ifIndex 4）的 DNS 原为 `0.0.0.0` ⇒ 系统解析全失效。设为 `223.5.5.5` + `1.1.1.1`
后 `sox.bot` / `github.com` / `api.github.com` 均可解析。**该设置持久保留**（未回滚）。

## 4. AC-2 验收（真机实跑）

前置：确认主机「干净」—— `%LOCALAPPDATA%\soxbot` 不存在、用户 PATH 无 `soxbot`、
`SOXBOT_VERSION` / `SOXBOT_INSTALL_DIR` 未设。

```powershell
PS> irm https://sox.bot/install.ps1 | iex
soxbot install: resolving latest release…
soxbot install: version: v0.13.0
soxbot install: downloading …
soxbot install: verifying checksum…
soxbot install: checksum OK
soxbot install: installed: C:\Users\oneto\AppData\Local\soxbot\soxbot.exe
soxbot install: added C:\Users\oneto\AppData\Local\soxbot to your user PATH (restart your terminal)
soxbot install: done. Run "soxbot --version" in a new terminal.
PS> & "$env:LOCALAPPDATA\soxbot\soxbot.exe" --version
soxbot 0.13.0-8ed499c5
```

| 判据 | 结果 |
| --- | --- |
| 一行命令完成安装 | `IEX_RC=0` |
| 下载 + **校验和通过** | `checksum OK` |
| 装出 `soxbot.exe` | `%LOCALAPPDATA%\soxbot\soxbot.exe` 存在 |
| 装出的二进制可跑 | `soxbot 0.13.0-8ed499c5`，rc=0 |
| 加了用户 PATH | 安装器输出 + 已写入 User PATH |

产物：`soxbot-x86_64-pc-windows-msvc.zip` 6,977,278 字节，
SHA-256 `ffd0278619c54a23889be54e49346a1d9d47bc8501f29e22c528de82d332cb45`；
zip 内唯一成员 `soxbot.exe` 17,763,328 字节。

## 5. 不做 / 边界（诚实登记）

- **Windows 4 个 Unix 资产与 Windows 资产的构建基线不同**（§3.1）：同一条 Release 下混了
  两个基线。**下一版发版时应让 Windows 也走「从 tag 构建」**，把这条不一致消掉。
- 未做 **ARM64 Windows 资产**（`install.ps1` 的 `aarch64` 分支保留，缺资产时下载 fail-loud）。
- 未做 MSI 安装包 / 代码签名（Issue #223 §2 明确 out of scope）。
- 未在**第二台**独立 Windows 机器上复验 AC-2（同一台主机先后两次运行，第一次为干净状态）。
- 回环 TCP 传输仍**无 token 鉴权**（ADR-123 §2.1；已由 root 0700 收紧缓解，ADR-129）。
- 上一轮记录的 Windows 上 12 个 cli 测试 `#[cfg(unix)]` 跳过、路径语义（大小写不敏感 /
  8.3 短名 / junction）未实测，均仍成立。

## 6. 结果

**#223 的 6 条 AC 全部有真机证据**（AC-1/3/4/5/6 于 ADR-125/127/128/129 记录，AC-2 本轮）。
按 R6「有 Issue 时必须闭合」，Epic #223 可关闭。
