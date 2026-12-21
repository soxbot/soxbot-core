# ADR-064：0.11.1 发布批次的契约兼容说明

- 状态：Accepted（2026-12-19）
- 关联：`docs/tasks/release-0.11.1.md`、ADR-062（同判例先例——0.10.0 发布批次）

## 背景

0.11.1 批次（`v0.11.0..release/0.11.1`）触及契约类不可逆面
（`Cargo.toml` 版本号递增），按 `check-contract-compat.sh` 的 L2 准入要求补本兼容说明。

（判例：ADR-062 是 0.10.0 发布的同形兼容说明；`Cargo.toml` 的版本号递增本身即在
不可逆面清单内 ⇒ 每个发布批次都需要一份。）

## 契约面清单与兼容性

1. **版本号**：`workspace.package.version` 0.11.0 → 0.11.1（发布门语义，非 API 变更）。
   `Cargo.lock` 六个 workspace 成员同步（`ede57b26` 提交内）。
2. **CLI 启动面新增首次运行询问**：`soxbot`（TUI）或 `soxbot -p …` 在
   `~/.soxbot/config.json` 或 `models.json` 缺失且 stdin/stderr 均为 TTY 时，
   打印提示并询问 `[y/N]`；回答 `y`/`yes`（忽略大小写与首尾空白）⇒ 创建默认配置并继续；
   其它任何输入（含空行、EOF）⇒ 不写盘，exit 1。
   **兼容性**：非交互环境（stdin 或 stderr 非 TTY）行为**逐字节不变**——仍由
   `Config::load` fail-closed 报错并提示 `soxbot --init`。既有脚本/CI 零影响。
   文件存在但损坏属另一件事，仍由 `Config::load` 报错，不会被静默重建。
3. **安装器 `install.sh`**：安装后幂等检查 `${SOXBOT_HOME:-~/.soxbot}` 的
   `config.json` / `models.json`，缺则调用已安装二进制的 `--init` 创建；
   创建失败不中断安装并提示手动执行。第二次运行打印 `already initialized` 不覆盖。
4. **i18n 新增 3 键**：`AutoInitPrompt` / `AutoInitDeclined` / `AutoInitCreated`
   （zh/en/ja 三语，编译器强制齐全）。
5. **内部 API**（`crates/cli/src/init.rs`，非外部消费方）：新增两个公开纯函数
   `missing_defaults(paths) -> Vec<PathBuf>`、`prompt_accepts(&str) -> bool`；
   `main.rs` 新增 `ensure_initialized`（交互式首跑向导入口；非交互保持既有 fail-loud）。
6. **文档面**：`README.md` Quickstart、`docs/deploy/README.md` 同步新行为；
   无 `docs/schema/**` 变更（无协议/数据结构变更）。

## 兼容性结论

- **协议层无字段级变更**（L3 已核：`*.proto` 改动数为 0）。
- 非交互启动行为**不变**（唯一行为增量只发生在 TTY 交互场景且缺配置文件时）。
- 新增 i18n 键只增不改；既有键不动。
- 内部函数只增不改（`missing_defaults`/`prompt_accepts`/`ensure_initialized`）。
- L1 满足；L2 = 本 ADR。

## 验证

- 全量门禁 `gate.sh all`：**passed=11 failed=0 not_implemented=0**
- 契约兼容：`check-contract-compat.sh` rc=0（L2 本 ADR + L3 无 proto 改动 + L4 conformance 回放）
- 负例全量回放：`negative-tests.sh` passed=84 failed=0 skipped=0（4 项 NA）
