# ADR-186：`platform-matrix.md` §4 的两处「已解但写着未解」（同文件内自相矛盾）

- **状态**：已采纳（轻轨，`contract_check=0`）
- **日期**：2027-01-01
- **关联**：ADR-123（M2 回环 TCP）· ADR-125（M4 构建）· ADR-152（transport 注释订正）

## 1. 问题

`docs/design/deploy/platform-matrix.md` §4「Windows 评估」的逐条里，第 1 条与第 4 条的**结论句**还写着「未做/未解」，而同文件 §4 末尾的「#223 进度」段明确写着 **M2 · M4 已落地** —— 同一文件内自相矛盾：

| 行 | 原文 | 事实 |
| --- | --- | --- |
| §4 第 1 条 | 「非 Unix 平台返回 `Unsupported`（**M2 未做**）」 | M2 已做（ADR-123）：非 Unix 走回环 TCP（`TRANSPORT_KIND = "loopback-tcp"`，端口写端点文件） |
| §4 第 4 条 | 「**仍未解**（本机 macOS 缺 MSVC 工具链/SDK；属 M4）」 | M4 已做（ADR-125）：在 Windows 主机上用 MSVC 构建成功 + `build-windows-release.sh` 打包；仅「本机 macOS 仍缺 MSVC」这句成立 |

## 2. 改法

两处结论句改为已解并指向对应 ADR；保留准确的限定（第 4 条保留「本机 macOS 仍缺 MSVC 工具链/SDK」）。

## 3. 边界

- 这是「同一事实写两处、只更一处」的又一例（ADR-161 §2.2 / ADR-185 同型）：§4 末尾的「#223 进度」段在 ADR-123/125 时更新过，逐条结论句没跟着改。
- `docs/design/decisions/README.md` 里 3 处「M2 未做」是 **ADR 正文/摘要的历史描述**（记当时的决策状态），按既有口径不回填。
