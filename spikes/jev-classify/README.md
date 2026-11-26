# spike(jev-classify) — TypeSafe Jev → `classifier` 三态映射验证

一次性验证 spike（不入 workspace；`clipboard-smoke` 判例）。目标：验证把 Issue #176 T4
`classifier::classify` 的 chat 伪结构化面换成 TypeSafe Jev（System One 决策模型）原生
`choice` 原语时，三态诚实面（Classified / Unclear / Unavailable）能否无损映射。

## 结论（stub 矩阵 10 项全绿）

**可行**。映射核：

| Jev 面 | `ClassifyOutcome` 面 | 判据 |
| ------ | ------ | ------ |
| `choice.choice`（companion noul ≥ 0.7） | `Classified`（label 原样） | M0a/M2a |
| companion noul < 0.3 或 0.3~0.7 | `Unclear`（label 留 `noul=x choice=y` 诊断） | M0b/M0c/M2b |
| HTTP/网络/解析错误（含 curl 退出码 22） | `Unavailable`（error 留因） | M2c/M2d |
| `usage.input_tokens/output_tokens` | `tokens_in/tokens_out` 透传 | M0a |

**关键发现**：Jev `choice` **永远返回一个选项**——即使没有一个适用也会硬选最近的
（官方判例：台灯消息以 0.96 概率选中 desk_pro）。因此 chat 面的「回复不匹配 ⇒ Unclear」
路径**不可复用**，Unclear 判定必须走 **companion Noul**（同请求并行一道 yes/no 题），
阈值沿用官方判例 YES=0.7 / NO=0.3，三分支与官方「ignore / use / person decides」逐分支对齐。

## 用法

```bash
cd spikes/jev-classify
cargo run                # stub 矩阵（M0 映射单元 + M1 请求构造 + M2 全链路 HTTP，零网络出域）
cargo run -- --live      # 追加真 API 冒烟（需 TYPESAFE_API_KEY；无 key 诚实 SKIP）
```

- live 面只发**合成样例文本**（工单风格句），不含仓库内容；API key 经 0600 curl config
  文件传 header，不进 argv、不落日志。
- stub 矩阵含真实 HTTP 语义（本地 TCP stub server），连接拒绝 / HTTP 500 两路 Unavailable
  均有钉板。

## 正式立案时的落位建议（未做，属产品面）

1. 抽 `ClassifyTransport` trait：`classifier.rs` 现有 chat 实现与 Jev 实现并列，配置切换
   （零配置不变式：不配置 ⇒ 走 chat 面，行为逐字节不变）；
2. HTTP 面换正式栈（spike 用 curl subprocess 是零依赖验证手段，不是产品建议）；
3. 数据出域披露：Jev 是托管 API，question/state 离开本机——若 question 含 bash 命令/
   会话内容，需业主明示接受出域，或评估本地替代（无出域后端）；
4. 供应商绑定风险由 trait 层兜住；confidence/probabilities 在 spike 面未消费，
   正式面可作为 Unclear 阈值的调参入口（现有阈值 0.7/0.3 硬编码常量已留接缝）。

## 验证矩阵

| # | 验证点 | 结果 |
| --- | ------ | ---- |
| M0a | noul 高 ⇒ Classified + label 原样 + token 透传 | PASS |
| M0b | noul 低（choice 0.96 也否定——choice 永远有值陷阱）⇒ Unclear | PASS |
| M0c | noul 中间带 ⇒ Unclear（不确定 ≠ Unavailable） | PASS |
| M0d | 应答缺字段 ⇒ 映射 Err → Unavailable | PASS |
| M1 | 请求构造：state + choice(criteria map) + noul 两问 | PASS |
| M2a | stub 命中 ⇒ Classified（全链路 HTTP） | PASS |
| M2b | stub noul 低 ⇒ Unclear | PASS |
| M2c | 连接拒绝 ⇒ Unavailable + error 留因 | PASS |
| M2d | HTTP 500（curl 退出码 22）⇒ Unavailable + error 留因 | PASS |
| M4 | live 三连（hit / 官方台灯判例 / token 真值） | SKIP（未设 TYPESAFE_API_KEY） |
