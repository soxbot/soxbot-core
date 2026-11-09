# `auth` 子命令 — 凭据面查看与健康检查（#176 T2）

> 真源：本文件（schema）；解析实现：`crates/cli/src/args.rs`（`AuthSub`）；
> 执行体：`cmd_auth`（`crates/cli/src/main.rs`）；凭据探测与 `runtime/doctor.rs`
> `probe_credential` **同源**（ENV 非空命中 → keychain 回退，macOS 生产装配同链）。

## 1. 兼容性说明（契约门 L2）

本批新增 `auth <list|check>` 子命令面：**纯新增**，不改任何既有子命令 / 旗标 /
wire 契约（`.proto` 零改动）；`Command` 枚举新增 `Auth(AuthSub)` 变体属内部
解析面（`ArgsError` 新增 `MissingAuthSub` / `UnknownAuthSub` 两变体，既有错误
变体语义零变化）。对既有用户的唯一可观察差异：`--help` 总览新增一行 auth
（golden 快照已随本批人工审阅更新）。

## 2. 面定义

```text
soxbot auth list | soxbot auth check
```

纯读：不改 config / models / keychain 任何状态；**任何路径不输出密钥值**（R13，
doctor 同款）。

## 3. 输出契约

### `auth list`（exit 恒 0；空 providers ⇒ exit 2）

逐 provider 一行，TAB 分隔：

```text
<provider>\tapi=<api>\tbaseUrl=<url>\tcredential=<形态>
```

`credential` 形态：`$ENV_VAR` 引用**原样** / `keychain`（`keychain://` 前缀）/ `-`（无鉴权）。明文 apiKey 在 models.json 加载阶段即被拒（既有 R13 判定，不经 auth 面）。

### `auth check`（脚本可判 exit code）

逐 provider 一行：

```text
✔|✘ <provider>\tok|missing\t<细节文案>\tapi=<api>\tcredential=<形态>
```

- 解析链（与 doctor `probe_credential` 同源）：
  - `apiKey` 缺省 ⇒ `ok`（无鉴权头语义）；
  - `$VAR`：ENV 非空命中 ⇒ `ok`；未命中 ⇒ macOS keychain 回退（`account=$VAR`）；
  - `keychain://` 引用 ⇒ `ok`（形态可查；实际解析在运行时进行）；
- **exit code**：全健康 `0`；任一 `missing` ⇒ `1`；models.json 缺失/坏/空 ⇒ `2`（配置加载失败）。
- 文案固定中文（`doc_fixed_zh` 机器可读面判例，§26.4）；stdout 逐行 machine-parse，
  stderr 只出汇总。

## 4. 失败面

| 情形 | 行为 |
|---|---|
| `SOXBOT_HOME` 不可解析 | stderr + exit 2 |
| models.json 缺失 / 坏 JSON / providers 空 | stderr + exit 2 |
| 缺子命令 / 未知子命令 | 解析错误（与 `runtime` 同口径，i18n 三语） |
