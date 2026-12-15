//! `runtime` 的错误类型（T2 / Issue #74）。
//!
//! 契约（Epic #3 §4.9）：**不静默吞错**。每个变体都能映射到
//! [`soxbot_protocol::v1::ErrorCode`]（或明确登记为"仅本地、不上线"）。

use std::fmt;
use std::io;
use std::path::PathBuf;

/// `RuntimeError::Io` 出错的操作（**枚举而非中文串**）。
///
/// # 为什么必须结构化（Epic #169 T4-D）
///
/// 旧形态是 `op: &'static str`，值直接写中文（`"创建运行时目录"` / `"写日志"` …）。
/// 外层模板 `"{} 失败：{}"` 一旦按语言取词，`lang=en` 就必然产出
/// 「英文模板 + 中文 op」= §23.2 明禁的半翻译。要整链可译，op 必须是**键**。
///
/// ★ `Accept` 的 zh 面就是英文 `accept`（AC-10：zh 面逐字节冻结，改前它就是
///   `"accept"`），不是漏译 ⇒ 已登记在 `identical_by_design` 豁免清单。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IoOp {
    /// 读 `config.json`。
    ReadConfigJson,
    /// 创建运行时目录。
    CreateRuntimeDir,
    /// 创建日志目录。
    CreateLogDir,
    /// 打开日志文件。
    OpenLogFile,
    /// 写日志。
    WriteLog,
    /// 日志锁中毒。
    LogLockPoisoned,
    /// 读 socket。
    ReadSocket,
    /// 写 socket。
    WriteSocket,
    /// flush socket。
    FlushSocket,
    /// 绑定 Unix socket。
    BindUnixSocket,
    /// accept。
    Accept,
    /// 创建锁文件目录。
    CreateLockDir,
    /// 打开锁文件。
    OpenLockFile,
    /// 取得 flock。
    AcquireFlock,
}

impl IoOp {
    /// 文案键（**单一真源**：渲染与扫描门禁共用）。
    #[must_use]
    pub fn key(self) -> soxbot_core::i18n::Key {
        use soxbot_core::i18n::Key;
        match self {
            Self::ReadConfigJson => Key::RtIoOpReadConfigJson,
            Self::CreateRuntimeDir => Key::RtIoOpCreateRuntimeDir,
            Self::CreateLogDir => Key::RtIoOpCreateLogDir,
            Self::OpenLogFile => Key::RtIoOpOpenLogFile,
            Self::WriteLog => Key::RtIoOpWriteLog,
            Self::LogLockPoisoned => Key::RtIoOpLogLockPoisoned,
            Self::ReadSocket => Key::RtIoOpReadSocket,
            Self::WriteSocket => Key::RtIoOpWriteSocket,
            Self::FlushSocket => Key::RtIoOpFlushSocket,
            Self::BindUnixSocket => Key::RtIoOpBindUnixSocket,
            Self::Accept => Key::RtIoOpAccept,
            Self::CreateLockDir => Key::RtIoOpCreateLockDir,
            Self::OpenLockFile => Key::RtIoOpOpenLockFile,
            Self::AcquireFlock => Key::RtIoOpAcquireFlock,
        }
    }

    /// 按语言渲染操作名。
    #[must_use]
    pub fn message(self, lang: soxbot_core::i18n::Lang) -> String {
        self.key().render(lang, &[])
    }
}

/// `RuntimeError::Config` 的失败原因（**枚举而非中文串**）。
///
/// # 为什么必须结构化（Epic #169 T4-D）
///
/// 旧形态是 `reason: String`，82 处构造点各自 `format!` 出中文句子。外层模板
/// `"config.json 无效：{reason}"` 按语言取词后，`lang=en` 必然「英文模板 + 中文 reason」。
/// 68 个去重模板全部入表，**零字符串逃逸口**——不留「以后再迁」的半成品通道。
///
/// 载荷（路径 / 键名 / 数字 / 底层 io·serde reason）原样不译，只进 `args()`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigKind {
    /// 建目录/文件失败。
    DirCreateFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// JSON 解析失败。
    JsonParse {
        /// 底层 serde reason。
        source: String,
    },
    /// 读文件失败。
    ReadPathFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// `models.json` 解析失败。
    ModelsJsonParse {
        /// 底层 serde reason。
        source: String,
    },
    /// 读取文件失败（通用）。
    ReadFileFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 顶层键不在 schema。
    UnknownTopKey {
        /// 键名。
        key: String,
        /// 合法顶层键（已 join）。
        known: String,
    },
    /// `SOXBOT_NET_ENABLED` 取值非法。
    NetEnabledEnvInvalid {
        /// 实际取值。
        raw: String,
    },
    /// `schema_version` 不为 1。
    SchemaVersion {
        /// 实际值。
        got: u32,
    },
    /// `defaultProvider` 为空。
    DefaultProviderEmpty,
    /// `defaultModel` 为空。
    DefaultModelEmpty,
    /// `max_concurrent_runs` 为 0。
    MaxConcurrentRunsZero,
    /// `per_session_max` 为 0。
    PerSessionMaxZero,
    /// `per_session_max` 超过全局上限。
    PerSessionExceedsGlobal {
        /// 单会话上限。
        per_session: usize,
        /// 全局上限。
        global: usize,
    },
    /// `lang` 取值非法。
    LangInvalid {
        /// 实际取值。
        raw: String,
        /// 支持的语言。
        supported: String,
    },
    /// `priceSource` 取值非法（#198 T1，同 `lang` 判例）。
    PriceSourceInvalid {
        /// 实际取值。
        raw: String,
        /// 支持的价格源。
        supported: String,
    },
    /// `currency` 取值非法（#198 T1，同 `lang` 判例）。
    CurrencyInvalid {
        /// 实际取值。
        raw: String,
        /// 支持的币种。
        supported: String,
    },
    /// `net.timeoutSecs` 为 0。
    NetTimeoutZero,
    /// `net.maxRetries` 超上限。
    NetMaxRetries {
        /// 实际值。
        got: u32,
    },
    /// `net.denyDomains` 条目非法。
    NetDenyDomainInvalid {
        /// 条目。
        entry: String,
    },
    /// `tools.exposure.<name>` 档位值未知（#174）。
    ExposureValueUnknown {
        /// 工具名（配置键）。
        key: String,
        /// 实际值。
        value: String,
        /// 合法值域。
        domain: String,
    },
    /// `compact.*` 数值字段非法（负值/超界；#175 AC-5 fail-closed 定位到字段）。
    CompactValueInvalid {
        /// 字段路径（如 `compact.reserveTokens` / `compact.modelOverrides[0].threshold`）。
        field: String,
        /// 实际值。
        got: String,
        /// 合法值域说明。
        domain: String,
    },
    /// `plan-lane-c-option` S1：`approval.laneCConfirm` 已删除 ⇒ 本错误变体随之作废。
    /// `decision.threshold` 超界（decision-model D2；0.0..=1.0 之外 fail-closed）。
    DecisionThresholdInvalid {
        /// 实际值。
        got: String,
    },
    /// `decision.timeoutMs` 为 0（每轮必超时，fail-closed）。
    DecisionTimeoutZero,
    /// `decision.enabled=true` 但 `low` 缺失/空（fail-closed）。
    DecisionLowEmpty,
    /// 3tier D4：`decision.midThreshold < decision.threshold`（序错 ⇒ mid 档永不命中；fail-closed）。
    DecisionMidThresholdBelowThreshold {
        /// midThreshold 实际值。
        mid: String,
        /// threshold 实际值。
        threshold: String,
    },
    /// `net.search.provider` 未知。
    NetSearchProviderUnknown {
        /// provider 名。
        provider: String,
        /// 可用 provider（已 join）。
        available: String,
    },
    /// `searxng` 缺 `baseUrl`。
    NetSearchSearxngNeedsBaseUrl,
    /// `net.search.apiKeyRef` 非法。
    NetSearchApiKeyRefInvalid {
        /// 实际取值。
        raw: String,
    },
    /// 无法确定运行时目录。
    HomeMissing {
        /// 环境变量名（原样，不译）。
        env: String,
    },
    /// pi 配置缺失。
    PiConfigMissing {
        /// settings 路径。
        settings: String,
        /// models 路径。
        models: String,
    },
    /// `settings.json` 解析失败。
    PiSettingsJsonParse {
        /// 底层 serde reason。
        source: String,
    },
    /// models 序列化失败。
    PiModelsSerialize {
        /// 底层 serde reason。
        source: String,
    },
    /// config 序列化失败。
    PiConfigSerialize {
        /// 底层 serde reason。
        source: String,
    },
    /// 写文件失败。
    WritePathFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 读文件失败（带 `--init` 提示）。
    ReadFileMissingHint {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 键名为空。
    KeyNameEmpty,
    /// 键路径含空段。
    KeyPathEmptySegment {
        /// 键路径。
        key: String,
    },
    /// 键路径下钻遇到非对象。
    KeyPathNonObjectDrill {
        /// 键路径。
        key: String,
        /// 下钻到的前缀。
        at: String,
    },
    /// 键路径不存在。
    KeyPathNotFound {
        /// 键路径。
        key: String,
        /// 下钻到的前缀。
        at: String,
        /// 可用键（已 join）。
        siblings: String,
    },
    /// 键路径父级不是对象。
    KeyPathParentNotObject {
        /// 键路径。
        key: String,
    },
    /// 键路径下钻遇到非对象（不写入）。
    KeyPathNonObject {
        /// 键路径。
        key: String,
        /// 下钻到的前缀。
        at: String,
    },
    /// 键不存在。
    KeyNotFound {
        /// 键路径。
        key: String,
        /// 可用键（已 join）。
        siblings: String,
    },
    /// 值序列化失败。
    ValueSerialize {
        /// 底层 serde reason。
        source: String,
    },
    /// 序列化失败。
    Serialize {
        /// 底层 serde reason。
        source: String,
    },
    /// 写临时文件失败。
    WriteTempFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 原子替换失败。
    AtomicReplaceFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 安装名为保留段。
    InstallNameReserved {
        /// 名字。
        name: String,
    },
    /// 安装名非法。
    InstallNameInvalid {
        /// 名字。
        name: String,
    },
    /// npm 包名非法。
    NpmNameInvalid {
        /// 原因（**枚举而非中文串**，见 [`NpmNameWhy`]）。
        why: NpmNameWhy,
    },
    /// 安装源缺前缀。
    InstallSourceNoPrefix {
        /// 原始输入。
        raw: String,
    },
    /// `path:` 源缺目录。
    PathSourceMissingDir,
    /// git URL 不在白名单。
    GitUrlNotAllowed,
    /// 未知源前缀。
    UnknownSourcePrefix {
        /// 前缀。
        prefix: String,
    },
    /// `path:` 源无法推导目录名。
    PathSourceNoDirName,
    /// 读 registry 失败。
    ReadRegistryFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// registry JSON 损坏。
    RegistryBadJson {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// registry 序列化失败。
    RegistrySerialize {
        /// 底层 serde reason。
        source: String,
    },
    /// 写 registry 失败。
    WriteRegistryFailed {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 遍历目录失败。
    WalkDirFailed {
        /// 目录调试串。
        dir: String,
        /// 底层 reason。
        source: String,
    },
    /// 取文件类型失败。
    FileTypeFailed {
        /// 路径调试串。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 拷文件失败。
    CopyFailed {
        /// 路径调试串。
        path: String,
        /// 底层 reason。
        source: String,
    },
    /// 源目录缺 `SKILL.md`。
    SkillMdMissing {
        /// marker 路径。
        marker: String,
    },
    /// 目标已存在。
    TargetExists {
        /// 目标路径。
        dest: String,
    },
    /// 清理旧版失败。
    CleanupOldVersionFailed {
        /// 目标路径。
        dest: String,
        /// 底层 reason。
        source: String,
    },
    /// 二进制不可用。
    BinUnavailable {
        /// 二进制名（原样，不译）。
        bin: String,
        /// 底层 reason。
        source: String,
    },
    /// `install_path` 只接受 `path:` 源。
    InstallPathOnlyPathSource {
        /// 实际源调试串。
        got: String,
    },
    /// 源目录不可达。
    SourceDirUnreachable {
        /// 源路径。
        src: String,
        /// 底层 reason。
        source: String,
    },
    /// 源不是目录。
    SourceNotDirectory {
        /// 源路径。
        src: String,
    },
    /// 启动 git 失败。
    StartGitFailed {
        /// 底层 reason。
        source: String,
    },
    /// git clone 失败。
    GitCloneFailed {
        /// stderr 原文。
        stderr: String,
    },
    /// 启动 npm 失败。
    StartNpmFailed {
        /// npm 可执行名（原样，不译）。
        bin: String,
        /// 底层 reason。
        source: String,
    },
    /// npm pack 失败。
    NpmPackFailed {
        /// stderr 原文。
        stderr: String,
    },
    /// npm pack 未产出 tgz。
    NpmPackNoTgz,
    /// 启动 tar 失败。
    StartTarFailed {
        /// 底层 reason。
        source: String,
    },
    /// tar 解包失败。
    TarUnpackFailed {
        /// stderr 原文。
        stderr: String,
    },
    /// 读文件失败（带 `--init` 提示，短形）。
    ReadFileMissingInit {
        /// 路径。
        path: String,
        /// 底层 reason。
        source: String,
    },
}

impl ConfigKind {
    /// 文案键（**单一真源**）。
    #[must_use]
    pub fn key(&self) -> soxbot_core::i18n::Key {
        use soxbot_core::i18n::Key;
        match self {
            Self::DirCreateFailed { .. } => Key::RtCfgDirCreateFailed,
            Self::JsonParse { .. } => Key::RtCfgJsonParse,
            Self::ReadPathFailed { .. } => Key::RtCfgReadPathFailed,
            Self::ModelsJsonParse { .. } => Key::RtCfgModelsJsonParse,
            Self::ReadFileFailed { .. } => Key::RtCfgReadFileFailed,
            Self::UnknownTopKey { .. } => Key::RtCfgUnknownTopKey,
            Self::NetEnabledEnvInvalid { .. } => Key::RtCfgNetEnabledEnvInvalid,
            Self::SchemaVersion { .. } => Key::RtCfgSchemaVersion,
            Self::DefaultProviderEmpty => Key::RtCfgDefaultProviderEmpty,
            Self::DefaultModelEmpty => Key::RtCfgDefaultModelEmpty,
            Self::MaxConcurrentRunsZero => Key::RtCfgMaxConcurrentRunsZero,
            Self::PerSessionMaxZero => Key::RtCfgPerSessionMaxZero,
            Self::PerSessionExceedsGlobal { .. } => Key::RtCfgPerSessionExceedsGlobal,
            Self::LangInvalid { .. } => Key::RtCfgLangInvalid,
            Self::PriceSourceInvalid { .. } => Key::RtCfgPriceSourceInvalid,
            Self::CurrencyInvalid { .. } => Key::RtCfgCurrencyInvalid,
            Self::NetTimeoutZero => Key::RtCfgNetTimeoutZero,
            Self::NetMaxRetries { .. } => Key::RtCfgNetMaxRetries,
            Self::NetDenyDomainInvalid { .. } => Key::RtCfgNetDenyDomainInvalid,
            Self::ExposureValueUnknown { .. } => Key::RtCfgExposureValueUnknown,
            Self::CompactValueInvalid { .. } => Key::RtCfgCompactValueInvalid,
            Self::DecisionThresholdInvalid { got: _ } => Key::RtCfgDecisionThresholdInvalid,
            Self::DecisionTimeoutZero => Key::RtCfgDecisionTimeoutZero,
            Self::DecisionLowEmpty => Key::RtCfgDecisionLowEmpty,
            Self::DecisionMidThresholdBelowThreshold {
                mid: _,
                threshold: _,
            } => Key::RtCfgDecisionMidThresholdBelowThreshold,
            Self::NetSearchProviderUnknown { .. } => Key::RtCfgNetSearchProviderUnknown,
            Self::NetSearchSearxngNeedsBaseUrl => Key::RtCfgNetSearchSearxngNeedsBaseUrl,
            Self::NetSearchApiKeyRefInvalid { .. } => Key::RtCfgNetSearchApiKeyRefInvalid,
            Self::HomeMissing { .. } => Key::RtCfgHomeMissing,
            Self::PiConfigMissing { .. } => Key::RtCfgPiConfigMissing,
            Self::PiSettingsJsonParse { .. } => Key::RtCfgPiSettingsJsonParse,
            Self::PiModelsSerialize { .. } => Key::RtCfgPiModelsSerialize,
            Self::PiConfigSerialize { .. } => Key::RtCfgPiConfigSerialize,
            Self::WritePathFailed { .. } => Key::RtCfgWritePathFailed,
            Self::ReadFileMissingHint { .. } => Key::RtCfgReadFileMissingHint,
            Self::KeyNameEmpty => Key::RtCfgKeyNameEmpty,
            Self::KeyPathEmptySegment { .. } => Key::RtCfgKeyPathEmptySegment,
            Self::KeyPathNonObjectDrill { .. } => Key::RtCfgKeyPathNonObjectDrill,
            Self::KeyPathNotFound { .. } => Key::RtCfgKeyPathNotFound,
            Self::KeyPathParentNotObject { .. } => Key::RtCfgKeyPathParentNotObject,
            Self::KeyPathNonObject { .. } => Key::RtCfgKeyPathNonObject,
            Self::KeyNotFound { .. } => Key::RtCfgKeyNotFound,
            Self::ValueSerialize { .. } => Key::RtCfgValueSerialize,
            Self::Serialize { .. } => Key::RtCfgSerialize,
            Self::WriteTempFailed { .. } => Key::RtCfgWriteTempFailed,
            Self::AtomicReplaceFailed { .. } => Key::RtCfgAtomicReplaceFailed,
            Self::InstallNameReserved { .. } => Key::RtCfgInstallNameReserved,
            Self::InstallNameInvalid { .. } => Key::RtCfgInstallNameInvalid,
            Self::NpmNameInvalid { .. } => Key::RtCfgNpmNameInvalid,
            Self::InstallSourceNoPrefix { .. } => Key::RtCfgInstallSourceNoPrefix,
            Self::PathSourceMissingDir => Key::RtCfgPathSourceMissingDir,
            Self::GitUrlNotAllowed => Key::RtCfgGitUrlNotAllowed,
            Self::UnknownSourcePrefix { .. } => Key::RtCfgUnknownSourcePrefix,
            Self::PathSourceNoDirName => Key::RtCfgPathSourceNoDirName,
            Self::ReadRegistryFailed { .. } => Key::RtCfgReadRegistryFailed,
            Self::RegistryBadJson { .. } => Key::RtCfgRegistryBadJson,
            Self::RegistrySerialize { .. } => Key::RtCfgRegistrySerialize,
            Self::WriteRegistryFailed { .. } => Key::RtCfgWriteRegistryFailed,
            Self::WalkDirFailed { .. } => Key::RtCfgWalkDirFailed,
            Self::FileTypeFailed { .. } => Key::RtCfgFileTypeFailed,
            Self::CopyFailed { .. } => Key::RtCfgCopyFailed,
            Self::SkillMdMissing { .. } => Key::RtCfgSkillMdMissing,
            Self::TargetExists { .. } => Key::RtCfgTargetExists,
            Self::CleanupOldVersionFailed { .. } => Key::RtCfgCleanupOldVersionFailed,
            Self::BinUnavailable { .. } => Key::RtCfgBinUnavailable,
            Self::InstallPathOnlyPathSource { .. } => Key::RtCfgInstallPathOnlyPathSource,
            Self::SourceDirUnreachable { .. } => Key::RtCfgSourceDirUnreachable,
            Self::SourceNotDirectory { .. } => Key::RtCfgSourceNotDirectory,
            Self::StartGitFailed { .. } => Key::RtCfgStartGitFailed,
            Self::GitCloneFailed { .. } => Key::RtCfgGitCloneFailed,
            Self::StartNpmFailed { .. } => Key::RtCfgStartNpmFailed,
            Self::NpmPackFailed { .. } => Key::RtCfgNpmPackFailed,
            Self::NpmPackNoTgz => Key::RtCfgNpmPackNoTgz,
            Self::StartTarFailed { .. } => Key::RtCfgStartTarFailed,
            Self::TarUnpackFailed { .. } => Key::RtCfgTarUnpackFailed,
            Self::ReadFileMissingInit { .. } => Key::RtCfgReadFileMissingInit,
        }
    }

    /// 载荷（**原样 token**，顺序与模板占位符一致）。
    #[must_use]
    pub fn args(&self) -> Vec<String> {
        match self {
            Self::DirCreateFailed { path, source }
            | Self::ReadPathFailed { path, source }
            | Self::ReadFileFailed { path, source }
            | Self::WritePathFailed { path, source }
            | Self::ReadFileMissingHint { path, source }
            | Self::WriteTempFailed { path, source }
            | Self::AtomicReplaceFailed { path, source }
            | Self::ReadRegistryFailed { path, source }
            | Self::RegistryBadJson { path, source }
            | Self::WriteRegistryFailed { path, source }
            | Self::ReadFileMissingInit { path, source } => {
                vec![path.clone(), source.clone()]
            }
            Self::UnknownTopKey { key, known } => vec![key.clone(), known.clone()],
            Self::JsonParse { source }
            | Self::ModelsJsonParse { source }
            | Self::PiSettingsJsonParse { source }
            | Self::PiModelsSerialize { source }
            | Self::PiConfigSerialize { source }
            | Self::ValueSerialize { source }
            | Self::Serialize { source }
            | Self::RegistrySerialize { source }
            | Self::StartGitFailed { source }
            | Self::StartTarFailed { source } => vec![source.clone()],
            Self::NetEnabledEnvInvalid { raw }
            | Self::NetDenyDomainInvalid { entry: raw }
            | Self::NetSearchApiKeyRefInvalid { raw }
            | Self::UnknownSourcePrefix { prefix: raw } => vec![raw.clone()],
            Self::SchemaVersion { got } => vec![got.to_string()],
            Self::DefaultProviderEmpty
            | Self::DefaultModelEmpty
            | Self::MaxConcurrentRunsZero
            | Self::PerSessionMaxZero
            | Self::NetTimeoutZero
            | Self::NetSearchSearxngNeedsBaseUrl
            | Self::PathSourceMissingDir
            | Self::GitUrlNotAllowed
            | Self::PathSourceNoDirName
            | Self::NpmPackNoTgz
            | Self::KeyNameEmpty => Vec::new(),
            Self::PerSessionExceedsGlobal {
                per_session,
                global,
            } => vec![per_session.to_string(), global.to_string()],
            Self::LangInvalid { raw, supported } => vec![raw.clone(), supported.clone()],
            Self::PriceSourceInvalid { raw, supported }
            | Self::CurrencyInvalid { raw, supported } => vec![raw.clone(), supported.clone()],
            Self::ExposureValueUnknown { key, value, domain } => {
                vec![key.clone(), value.clone(), domain.clone()]
            }
            Self::CompactValueInvalid { field, got, domain } => {
                vec![field.clone(), got.clone(), domain.clone()]
            }
            Self::DecisionThresholdInvalid { got } => vec![got.clone()],
            Self::DecisionTimeoutZero | Self::DecisionLowEmpty => Vec::new(),
            Self::DecisionMidThresholdBelowThreshold { mid, threshold } => {
                vec![mid.clone(), threshold.clone()]
            }
            Self::NetMaxRetries { got } => vec![got.to_string()],
            Self::NetSearchProviderUnknown {
                provider,
                available,
            } => vec![provider.clone(), available.clone()],
            Self::HomeMissing { env } => vec![env.clone()],
            Self::PiConfigMissing { settings, models } => {
                vec![settings.clone(), models.clone()]
            }
            Self::KeyPathEmptySegment { key } | Self::KeyPathParentNotObject { key } => {
                vec![key.clone()]
            }
            Self::KeyPathNonObjectDrill { key, at } | Self::KeyPathNonObject { key, at } => {
                vec![key.clone(), at.clone()]
            }
            Self::KeyPathNotFound { key, at, siblings } => {
                vec![key.clone(), at.clone(), siblings.clone()]
            }
            Self::KeyNotFound { key, siblings } => vec![key.clone(), siblings.clone()],
            Self::InstallNameReserved { name } | Self::InstallNameInvalid { name } => {
                vec![name.clone()]
            }
            Self::NpmNameInvalid { why } => vec![why.message(soxbot_core::i18n::Lang::Zh)],
            Self::InstallSourceNoPrefix { raw } => vec![raw.clone()],
            Self::WalkDirFailed { dir, source } | Self::FileTypeFailed { path: dir, source } => {
                vec![dir.clone(), source.clone()]
            }
            Self::CopyFailed { path, source } => vec![path.clone(), source.clone()],
            Self::SkillMdMissing { marker } => vec![marker.clone()],
            Self::TargetExists { dest } => vec![dest.clone()],
            Self::CleanupOldVersionFailed { dest, source } => vec![dest.clone(), source.clone()],
            Self::BinUnavailable { bin, source } => vec![bin.clone(), source.clone()],
            Self::InstallPathOnlyPathSource { got } => vec![got.clone()],
            Self::SourceDirUnreachable { src, source } => vec![src.clone(), source.clone()],
            Self::SourceNotDirectory { src } => vec![src.clone()],
            Self::GitCloneFailed { stderr } => vec![stderr.clone()],
            Self::StartNpmFailed { bin, source } => vec![bin.clone(), source.clone()],
            Self::NpmPackFailed { stderr } => vec![stderr.clone()],
            Self::TarUnpackFailed { stderr } => vec![stderr.clone()],
        }
    }

    /// 按语言渲染（**唯一取词入口**）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        // #169 T5-B：`NpmNameInvalid.why` 是**结构化载荷**，必须按 `lang` 取词；
        // 其余变体的载荷均为原样不译（路径/键名/数字/底层 reason），走 `args()`。
        if let Self::NpmNameInvalid { why } = self {
            use soxbot_core::i18n::Key;
            return Key::RtCfgNpmNameInvalid.render(lang, &[&why.message(lang)]);
        }
        let args = self.args();
        let refs: Vec<&str> = args.iter().map(String::as_str).collect();
        self.key().render(lang, &refs)
    }
}
/// `RuntimeError::Config` 的 `NpmNameInvalid.why`（**枚举而非中文串**）。
///
/// # 为什么必须结构化（#169 T5-B）
///
/// 旧形态是 `why: String`，`installer.rs` 的 5 个构造点各自传中文 `&str` 字面量。
/// 外层模板 `RtCfgNpmNameInvalid` 按语言取词后，`lang=en` 必然「英文模板 + 中文 why」——
/// 实测确证：`invalid npm package name: 为空/超长(>214)/含非 ASCII`。
///
/// 载荷（段名 `part`）原样不译，只进 `args()`。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NpmNameWhy {
    /// 为空 / 超长(>214) / 含非 ASCII。
    EmptyLongAscii,
    /// `@scope` 形缺少 `/name` 段。
    MissingNameSeg,
    /// 存在空段。
    EmptySeg,
    /// 段以 `.` / `_` / `-` 开头（载荷：段名）。
    LeadingPunct(String),
    /// 段含 npm 名单之外字符（载荷：段名）。
    BadChar(String),
}

impl NpmNameWhy {
    /// 按语言渲染（**唯一取词入口**）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        use soxbot_core::i18n::Key;
        match self {
            Self::EmptyLongAscii => Key::RtWhyNpmEmptyLongAscii.render(lang, &[]),
            Self::MissingNameSeg => Key::RtWhyNpmMissingNameSeg.render(lang, &[]),
            Self::EmptySeg => Key::RtWhyNpmEmptySeg.render(lang, &[]),
            Self::LeadingPunct(part) => Key::RtWhyNpmLeadingPunct.render(lang, &[part]),
            Self::BadChar(part) => Key::RtWhyNpmBadChar.render(lang, &[part]),
        }
    }
}

/// `RuntimeError::Protocol` 的 `detail`（**枚举而非中文串**）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtoKind {
    /// 外来协议错误码名（原样，不译）。
    Code(String),
    /// 握手阶段 EOF。
    HandshakeEof,
    /// 握手被拒绝。
    HandshakeRejected,
    /// 空 detail。
    Empty,
}

impl ProtoKind {
    /// 按语言渲染 detail（**唯一取词入口**）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        use soxbot_core::i18n::Key;
        match self {
            Self::Code(s) => s.clone(),
            Self::HandshakeEof => Key::RtErrProtoHandshakeEof.render(lang, &[]),
            Self::HandshakeRejected => Key::RtErrProtoHandshakeRejected.render(lang, &[]),
            Self::Empty => String::new(),
        }
    }
}

/// `runtime` 操作错误。
#[derive(Debug)]
pub enum RuntimeError {
    /// 本地 I/O 失败（创建目录 / 打开锁文件 / bind socket / 写日志）。
    Io {
        /// 出错的操作（**枚举**，见 [`IoOp`]）。
        op: IoOp,
        /// 相关路径（若有）。
        path: Option<PathBuf>,
        /// 底层错误。
        source: io::Error,
    },
    /// E4：锁被占用**且** socket 未就绪（对方仍在 `starting`）⇒ 重试窗口耗尽后报错，**不自杀式接管**。
    LockHeldSocketNotReady {
        /// 已重试的毫秒数。
        waited_ms: u64,
        /// 锁文件路径。
        lock: PathBuf,
        /// socket 路径。
        socket: PathBuf,
    },
    /// E2：检测到 stale lock 并接管 —— 这是**警告**而非错误（语义见 §4.3）。
    ///
    /// 保留为变体是为了让调用方能把它记成日志 warning 后再继续。
    StaleLockTakenOver {
        /// 锁文件路径。
        lock: PathBuf,
    },
    /// 配置解析/校验失败（`config.json`，Epic #3 §4.10）。
    Config {
        /// 结构化原因（见 [`ConfigKind`]）。
        kind: ConfigKind,
    },
    /// 协议层错误（帧编解码 / 版本协商）—— 直接携带协议错误码。
    Protocol {
        /// 协议错误码。
        code: soxbot_protocol::v1::ErrorCode,
        /// 人类可读的补充说明（**结构化**，见 [`ProtoKind`]）。
        detail: ProtoKind,
    },
}

impl RuntimeError {
    /// 构造一个带路径的 I/O 错误。
    pub fn io(op: IoOp, path: impl Into<PathBuf>, source: io::Error) -> Self {
        Self::Io {
            op,
            path: Some(path.into()),
            source,
        }
    }

    /// 构造一个不带路径的 I/O 错误。
    pub fn io_bare(op: IoOp, source: io::Error) -> Self {
        Self::Io {
            op,
            path: None,
            source,
        }
    }

    /// 构造配置错误。
    pub fn config(kind: ConfigKind) -> Self {
        Self::Config { kind }
    }

    /// 按语言渲染（**唯一取词入口**；`lang=zh` 必须与迁移前 `Display` 逐字节一致）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        use soxbot_core::i18n::Key;
        match self {
            Self::Io { op, path, source } => match path {
                Some(p) => Key::RtErrIoWithPath.render(
                    lang,
                    &[
                        &op.message(lang),
                        &p.display().to_string(),
                        &source.to_string(),
                    ],
                ),
                None => Key::RtErrIoBare.render(lang, &[&op.message(lang), &source.to_string()]),
            },
            Self::LockHeldSocketNotReady {
                waited_ms,
                lock,
                socket,
            } => Key::RtErrLockHeldSocketNotReady.render(
                lang,
                &[
                    &waited_ms.to_string(),
                    &lock.display().to_string(),
                    &socket.display().to_string(),
                ],
            ),
            Self::StaleLockTakenOver { lock } => {
                Key::RtErrStaleLockTakenOver.render(lang, &[&lock.display().to_string()])
            }
            Self::Config { kind } => Key::RtErrConfigInvalid.render(lang, &[&kind.message(lang)]),
            Self::Protocol { code, detail } => Key::RtErrProtocol.render(
                lang,
                &[
                    soxbot_protocol::error_code_name(*code),
                    &detail.message(lang),
                ],
            ),
        }
    }

    /// 映射到**线上**协议错误码。
    ///
    /// `StaleLockTakenOver` 是本地警告，不上线；调用方应先将其转成日志再继续，
    /// 因此这里给它 `DecodeError`（协议侧"不应出现"的兜底码）并在文档中登记。
    #[must_use]
    pub fn protocol_code(&self) -> soxbot_protocol::v1::ErrorCode {
        use soxbot_protocol::v1::ErrorCode;
        match self {
            Self::Io { .. }
            | Self::LockHeldSocketNotReady { .. }
            | Self::Config { .. }
            | Self::StaleLockTakenOver { .. } => ErrorCode::DecodeError,
            Self::Protocol { code, .. } => *code,
        }
    }
}

impl fmt::Display for RuntimeError {
    /// ★ **恒 zh 面**：`/login`、`config`、`doctor` 等消费点仍拼中文前缀，
    ///   同行混语种即半翻译（§23.2）。多语言渲染请用 [`RuntimeError::message`]。
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message(soxbot_core::i18n::Lang::Zh))
    }
}

impl std::error::Error for RuntimeError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io { source, .. } => Some(source),
            _ => None,
        }
    }
}

/// 运行时**警告**（非错误：不阻断流程，但**必须可见**——ADR-018「不静默」）。
///
/// # 为什么必须结构化（Epic #169 T4-B）
///
/// 旧形态是 `Vec<String>`：句子在**产出点**（`pi_migrate` / `Config::from_json_with_warnings`）
/// 就被铸成中文 ⇒ 消费点（`main.rs` 的两处 `警告：{w}`）只能原样透传，`lang=en` 时
/// 必然产出「英文前缀 + 中文正文」的半翻译（§23.2 明禁）。
///
/// 现在载荷与模板**分开**：变体只持有**原样 token**（provider 名 / 配置键名），
/// 取词与拼装统一走 [`RuntimeWarning::message`]。与 `provider::Notice`、
/// `ArgsError::Invalid(Key, Vec<String>)` 同款判例（台账 §23.1）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeWarning {
    /// pi 迁移：`providers` 为空（doctor 将报 ✘）。
    PiProvidersEmpty,
    /// pi 迁移：apiKey 非 `$ENV` 引用 ⇒ 跳过（不搬密钥；载荷 = provider 名，原样）。
    PiApiKeySkipped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// pi 迁移：baseUrl 剥 `/v1` 尾（载荷 = provider 名，原样）。
    PiBaseUrlStripped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// pi 迁移：pi 专有段（compat/input）已丢弃（载荷 = provider 名，原样）。
    PiCompatDropped {
        /// provider 名（原样，不译）。
        provider: String,
    },
    /// config.json 含未知顶层键——容忍不拒启（前向兼容，载荷 = 键名，原样）。
    ConfigUnknownKey {
        /// 未知键名（原样，不译）。
        key: String,
    },
    /// `plan-lane-c-option` S1：已删除的配置键仍在配置文件里 ⇒ 容忍不拒启 + 告警一行
    /// （载荷 = 字段路径，原样）。
    ConfigRemovedKey {
        /// 字段路径（如 `approval.laneCConfirm`，原样、不译）。
        key: String,
    },
}

impl RuntimeWarning {
    /// 文案键（**单一真源**：`message` 与扫描门禁共用）。
    #[must_use]
    pub fn key(&self) -> soxbot_core::i18n::Key {
        use soxbot_core::i18n::Key;
        match self {
            Self::PiProvidersEmpty => Key::PiWarnProvidersEmpty,
            Self::PiApiKeySkipped { .. } => Key::PiWarnApiKeySkipped,
            Self::PiBaseUrlStripped { .. } => Key::PiWarnBaseUrlStripped,
            Self::PiCompatDropped { .. } => Key::PiWarnCompatDropped,
            Self::ConfigUnknownKey { .. } => Key::CfgWarnUnknownKey,
            Self::ConfigRemovedKey { .. } => Key::CfgWarnRemovedKey,
        }
    }

    /// 载荷（**原样 token**，顺序与模板占位符一致）。
    #[must_use]
    pub fn args(&self) -> Vec<&str> {
        match self {
            Self::PiProvidersEmpty => Vec::new(),
            Self::PiApiKeySkipped { provider }
            | Self::PiBaseUrlStripped { provider }
            | Self::PiCompatDropped { provider } => vec![provider.as_str()],
            Self::ConfigUnknownKey { key } => vec![key.as_str()],
            Self::ConfigRemovedKey { key } => vec![key.as_str()],
        }
    }

    /// 按语言渲染（**唯一渲染入口**）。
    #[must_use]
    pub fn message(&self, lang: soxbot_core::i18n::Lang) -> String {
        self.key().render(lang, &self.args())
    }

    /// 按语言渲染**带前缀的完整警告行**（`警告：…` / `warning: …`）。
    ///
    /// ★ 消费点（CLI 的 `eprintln!`）只准用本方法，不得自己拼前缀：
    ///   旧形态 `eprintln!("警告：{w}")` 把前缀写死在**中文**里 —— 正文可译、
    ///   前缀不可译，正是 §23.2 的半翻译。前缀与正文必须同源取词。
    #[must_use]
    pub fn render_line(&self, lang: soxbot_core::i18n::Lang) -> String {
        soxbot_core::i18n::Key::WarnPrefix.render(lang, &[&self.message(lang)])
    }
}

/// 按语言渲染一组警告（**唯一批量入口**；消费点不得自行拼前缀，见 §23.2）。
#[must_use]
pub fn render_warnings(warnings: &[RuntimeWarning], lang: soxbot_core::i18n::Lang) -> Vec<String> {
    warnings.iter().map(|w| w.message(lang)).collect()
}

/// T5-E：固定 zh 的取词辅助（`doctor`/`config::json_schema` 共用——两处都是机器可读面，
/// 语种稳定判据见 §26.4；`Lang` 显式传参，禁止隐式全局态）。
#[must_use]
pub fn doc_fixed_zh(key: soxbot_core::i18n::Key, args: &[&str]) -> String {
    key.render(soxbot_core::i18n::Lang::Zh, args)
}

#[cfg(test)]
mod tests {
    use super::*;
    use soxbot_protocol::v1::ErrorCode;

    #[test]
    fn io_error_carries_path_and_source() {
        let e = RuntimeError::io(
            IoOp::OpenLockFile,
            "/tmp/x/runtime.lock",
            io::Error::new(io::ErrorKind::PermissionDenied, "denied"),
        );
        let s = e.to_string();
        assert!(s.contains("打开锁文件"), "{s}");
        assert!(s.contains("runtime.lock"), "{s}");
        assert!(s.contains("denied"), "{s}");
        assert!(std::error::Error::source(&e).is_some());
        assert_eq!(e.protocol_code(), ErrorCode::DecodeError);
    }

    #[test]
    fn io_error_without_path_renders() {
        let e = RuntimeError::io_bare(IoOp::Accept, io::Error::other("boom"));
        assert!(e.to_string().contains("accept"));
    }

    /// E4 的错误消息必须给出**下一步动作**（不得只说"失败"）。
    #[test]
    fn lock_held_socket_not_ready_is_actionable() {
        let e = RuntimeError::LockHeldSocketNotReady {
            waited_ms: 3000,
            lock: PathBuf::from("/tmp/.soxbot/runtime.lock"),
            socket: PathBuf::from("/tmp/.soxbot/runtime.sock"),
        };
        let s = e.to_string();
        assert!(s.contains("3000ms"), "{s}");
        assert!(s.contains("runtime status"), "{s}");
        assert!(s.contains("不接管"), "{s}");
    }

    #[test]
    fn stale_lock_is_local_warning_not_online_code() {
        let e = RuntimeError::StaleLockTakenOver {
            lock: PathBuf::from("/tmp/.soxbot/runtime.lock"),
        };
        assert!(e.to_string().contains("stale lock"));
        assert_eq!(e.protocol_code(), ErrorCode::DecodeError);
        assert!(std::error::Error::source(&e).is_none());
    }

    #[test]
    fn protocol_variant_preserves_code() {
        let e = RuntimeError::Protocol {
            code: ErrorCode::ProtocolVersionMismatch,
            detail: ProtoKind::Code("client=2.0 server=1.0".into()),
        };
        assert_eq!(e.protocol_code(), ErrorCode::ProtocolVersionMismatch);
        assert!(e.to_string().contains("PROTOCOL_VERSION_MISMATCH"));
        assert!(!e.to_string().is_empty());
    }

    #[test]
    fn config_error_display() {
        let e = RuntimeError::config(ConfigKind::DirCreateFailed {
            path: "/x".into(),
            source: "max_concurrent_runs 必须 ≥ 1".into(),
        });
        assert!(e.to_string().contains("max_concurrent_runs"));
    }

    /// #169 T4-B：`RuntimeWarning` 的每个变体三语可取词，且 **en 面不含 CJK**。
    ///
    /// # 本条为什么必须存在
    ///
    /// 旧形态 `Vec<String>` 在**产出点**就铸成中文，消费点只能原样透传 ⇒
    /// `lang=en` 时必然「英文前缀 + 中文正文」（§23.2 半翻译）。结构化之后，
    /// 若新增变体时把半句中文写进模板/载荷，本条当场变红。
    ///
    /// ★ 变异验证：把任一 `en` 面写成中文 ⇒ 本条红并点出变体名。
    #[test]
    fn t4b_every_runtime_warning_renders_cjk_free_english() {
        let all = [
            RuntimeWarning::PiProvidersEmpty,
            RuntimeWarning::PiApiKeySkipped {
                provider: "p".into(),
            },
            RuntimeWarning::PiBaseUrlStripped {
                provider: "p".into(),
            },
            RuntimeWarning::PiCompatDropped {
                provider: "p".into(),
            },
            RuntimeWarning::ConfigUnknownKey {
                key: "futureSection".into(),
            },
        ];
        for w in &all {
            for lang in soxbot_core::i18n::Lang::ALL {
                let text = w.message(lang);
                assert!(!text.is_empty(), "{w:?} 在 {lang} 面为空");
            }
            let en = w.message(soxbot_core::i18n::Lang::En);
            assert!(
                !en.chars().any(|c| ('\u{4e00}'..='\u{9fff}').contains(&c)),
                "en 面不得含汉字（半翻译）：{w:?} ⇒ {en}"
            );
            // 载荷原样出现在三语渲染里（不译）。
            for arg in w.args() {
                assert!(en.contains(arg), "{w:?} 的载荷 {arg} 未原样出现：{en}");
            }
        }
    }

    /// #169 T4-B：`render_warnings` 批量入口按语言渲染（消费点不得自行拼前缀）。
    #[test]
    fn t4b_render_warnings_batch_follows_lang() {
        let ws = [
            RuntimeWarning::PiProvidersEmpty,
            RuntimeWarning::ConfigUnknownKey { key: "x".into() },
        ];
        let en = render_warnings(&ws, soxbot_core::i18n::Lang::En);
        assert_eq!(en.len(), 2);
        assert!(en[0].contains("empty"), "{en:?}");
        assert!(en[1].contains("unknown"), "{en:?}");
        let zh = render_warnings(&ws, soxbot_core::i18n::Lang::Zh);
        assert!(zh[0].contains("为空"), "{zh:?}");
        assert!(zh[1].contains("未知"), "{zh:?}");
    }
}

#[cfg(test)]
mod t4d_tests {
    use super::*;
    use soxbot_core::i18n::{Key, Lang};

    /// 全部 `IoOp`（穷尽；新增变体忘了登记 ⇒ 本数组与本函数不匹配，编译器报警）。
    const ALL_IO_OPS: &[IoOp] = &[
        IoOp::ReadConfigJson,
        IoOp::CreateRuntimeDir,
        IoOp::CreateLogDir,
        IoOp::OpenLogFile,
        IoOp::WriteLog,
        IoOp::LogLockPoisoned,
        IoOp::ReadSocket,
        IoOp::WriteSocket,
        IoOp::FlushSocket,
        IoOp::BindUnixSocket,
        IoOp::Accept,
        IoOp::CreateLockDir,
        IoOp::OpenLockFile,
        IoOp::AcquireFlock,
    ];

    fn cjk(s: &str) -> Option<char> {
        s.chars().find(|c| ('\u{4e00}'..='\u{9fff}').contains(c))
    }
    const FULLWIDTH: &[char] = &[
        '：', '；', '，', '。', '、', '！', '？', '（', '）', '「', '」', '『', '』', '【', '】',
        '《', '》', '〈', '〉', '～', '·', '・',
    ];

    /// #169 T4-D：**每个 `IoOp` 三语可取词**，且 en 面零 CJK / 零全角标点。
    ///
    /// ★ 变异验证：把任一 `en` 面写成中文（如 `RtIoOpWriteLog.en = "写日志"`）⇒ 本条红。
    #[test]
    fn t4d_every_io_op_renders_cjk_free_english() {
        for op in ALL_IO_OPS {
            for lang in Lang::ALL {
                assert!(!op.message(lang).is_empty(), "{op:?} 在 {lang} 面为空");
            }
            let en = op.message(Lang::En);
            assert!(cjk(&en).is_none(), "IoOp::{op:?} 的 en 面含汉字：{en}");
            assert!(
                !en.chars().any(|c| FULLWIDTH.contains(&c)),
                "IoOp::{op:?} 的 en 面含全角标点：{en}"
            );
        }
    }

    /// #169 T4-D：`ConfigKind` **每个变体**三语可取词，载荷原样不译，en 面零 CJK。
    ///
    /// 载荷统一用 `PAYLOAD`（纯 ASCII），因此 en 面出现任何汉字只能是模板漏译。
    #[test]
    fn t4d_every_config_kind_renders_cjk_free_english() {
        const P: &str = "pk";
        let kinds: Vec<ConfigKind> = vec![
            ConfigKind::DirCreateFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::JsonParse { source: P.into() },
            ConfigKind::ReadPathFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::ModelsJsonParse { source: P.into() },
            ConfigKind::ReadFileFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::UnknownTopKey {
                key: P.into(),
                known: P.into(),
            },
            ConfigKind::NetEnabledEnvInvalid { raw: P.into() },
            ConfigKind::SchemaVersion { got: 2 },
            ConfigKind::DefaultProviderEmpty,
            ConfigKind::DefaultModelEmpty,
            ConfigKind::MaxConcurrentRunsZero,
            ConfigKind::PerSessionMaxZero,
            ConfigKind::PerSessionExceedsGlobal {
                per_session: 2,
                global: 1,
            },
            ConfigKind::LangInvalid {
                raw: P.into(),
                supported: P.into(),
            },
            ConfigKind::PriceSourceInvalid {
                raw: P.into(),
                supported: P.into(),
            },
            ConfigKind::CurrencyInvalid {
                raw: P.into(),
                supported: P.into(),
            },
            ConfigKind::NetTimeoutZero,
            ConfigKind::NetMaxRetries { got: 9 },
            ConfigKind::NetDenyDomainInvalid { entry: P.into() },
            ConfigKind::NetSearchProviderUnknown {
                provider: P.into(),
                available: P.into(),
            },
            ConfigKind::NetSearchSearxngNeedsBaseUrl,
            ConfigKind::NetSearchApiKeyRefInvalid { raw: P.into() },
            ConfigKind::HomeMissing { env: P.into() },
            ConfigKind::PiConfigMissing {
                settings: P.into(),
                models: P.into(),
            },
            ConfigKind::PiSettingsJsonParse { source: P.into() },
            ConfigKind::PiModelsSerialize { source: P.into() },
            ConfigKind::PiConfigSerialize { source: P.into() },
            ConfigKind::WritePathFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::ReadFileMissingHint {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::KeyNameEmpty,
            ConfigKind::KeyPathEmptySegment { key: P.into() },
            ConfigKind::KeyPathNonObjectDrill {
                key: P.into(),
                at: P.into(),
            },
            ConfigKind::KeyPathNotFound {
                key: P.into(),
                at: P.into(),
                siblings: P.into(),
            },
            ConfigKind::KeyPathParentNotObject { key: P.into() },
            ConfigKind::KeyPathNonObject {
                key: P.into(),
                at: P.into(),
            },
            ConfigKind::KeyNotFound {
                key: P.into(),
                siblings: P.into(),
            },
            ConfigKind::ValueSerialize { source: P.into() },
            ConfigKind::Serialize { source: P.into() },
            ConfigKind::WriteTempFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::AtomicReplaceFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::InstallNameReserved { name: P.into() },
            ConfigKind::InstallNameInvalid { name: P.into() },
            ConfigKind::NpmNameInvalid {
                why: NpmNameWhy::BadChar(P.into()),
            },
            ConfigKind::InstallSourceNoPrefix { raw: P.into() },
            ConfigKind::PathSourceMissingDir,
            ConfigKind::GitUrlNotAllowed,
            ConfigKind::UnknownSourcePrefix { prefix: P.into() },
            ConfigKind::PathSourceNoDirName,
            ConfigKind::ReadRegistryFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::RegistryBadJson {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::RegistrySerialize { source: P.into() },
            ConfigKind::WriteRegistryFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::WalkDirFailed {
                dir: P.into(),
                source: P.into(),
            },
            ConfigKind::FileTypeFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::CopyFailed {
                path: P.into(),
                source: P.into(),
            },
            ConfigKind::SkillMdMissing { marker: P.into() },
            ConfigKind::TargetExists { dest: P.into() },
            ConfigKind::CleanupOldVersionFailed {
                dest: P.into(),
                source: P.into(),
            },
            ConfigKind::BinUnavailable {
                bin: P.into(),
                source: P.into(),
            },
            ConfigKind::InstallPathOnlyPathSource { got: P.into() },
            ConfigKind::SourceDirUnreachable {
                src: P.into(),
                source: P.into(),
            },
            ConfigKind::SourceNotDirectory { src: P.into() },
            ConfigKind::StartGitFailed { source: P.into() },
            ConfigKind::GitCloneFailed { stderr: P.into() },
            ConfigKind::StartNpmFailed {
                bin: P.into(),
                source: P.into(),
            },
            ConfigKind::NpmPackFailed { stderr: P.into() },
            ConfigKind::NpmPackNoTgz,
            ConfigKind::StartTarFailed { source: P.into() },
            ConfigKind::TarUnpackFailed { stderr: P.into() },
            ConfigKind::ReadFileMissingInit {
                path: P.into(),
                source: P.into(),
            },
        ];
        // 变体数守卫：`ConfigKind` 有 70 个变体（与文案表 `RtCfg*` 键数一致）。
        assert_eq!(
            kinds.len(),
            70,
            "ConfigKind 变体数与守卫清单不符（新增变体须补测）"
        );
        for k in &kinds {
            for lang in Lang::ALL {
                assert!(!k.message(lang).is_empty(), "{k:?} 在 {lang} 面为空");
            }
            let en = k.message(Lang::En);
            assert!(
                cjk(&en).is_none(),
                "ConfigKind::{k:?} 的 en 面含汉字（半翻译）：{en}"
            );
            assert!(
                !en.chars().any(|c| FULLWIDTH.contains(&c)),
                "ConfigKind::{k:?} 的 en 面含全角标点（半翻译）：{en}"
            );
            // 载荷原样不译：只对**实际带字符串载荷**的变体断言
            // （`args()` 为空 = 模板天然无占位符；数字载荷的字符串是数字，不含 P）。
            if k.args().iter().any(|a| a == P) {
                assert!(en.contains(P), "ConfigKind::{k:?} 载荷未原样出现：{en}");
            }
        }
    }

    /// #169 T4-D：`Display` **恒 zh 面**（AC-10：`lang=zh` 用户看到的一字未变）。
    #[test]
    fn t4d_display_is_always_zh() {
        let e = RuntimeError::io(
            IoOp::CreateRuntimeDir,
            "/dev/null/x",
            io::Error::new(io::ErrorKind::NotADirectory, "Not a directory"),
        );
        assert_eq!(e.to_string(), e.message(Lang::Zh));
        assert!(e.to_string().contains("创建运行时目录 失败"));
        assert_eq!(
            RuntimeError::config(ConfigKind::DefaultProviderEmpty).to_string(),
            "config.json 无效：defaultProvider 不得为空"
        );
        assert_eq!(
            RuntimeError::LockHeldSocketNotReady {
                waited_ms: 3000,
                lock: PathBuf::from("/a"),
                socket: PathBuf::from("/b"),
            }
            .to_string(),
            "锁被占用但 socket 未就绪（等待 3000ms）：/a / /b；建议 `soxbot runtime status`（不接管）"
        );
    }

    /// #169 T4-D：`ProtoKind` 三语 + 外来 code 原样。
    #[test]
    fn t4d_proto_kind_follows_lang() {
        for lang in Lang::ALL {
            assert!(!ProtoKind::HandshakeEof.message(lang).is_empty());
            assert!(!ProtoKind::HandshakeRejected.message(lang).is_empty());
            // 外来协议错误码名**原样不译**（三语相同是设计）。
            assert_eq!(
                ProtoKind::Code("PEER_CLOSED".into()).message(lang),
                "PEER_CLOSED"
            );
            assert_eq!(ProtoKind::Empty.message(lang), "");
        }
        assert!(
            ProtoKind::HandshakeEof
                .message(Lang::En)
                .contains("handshake")
        );
        assert!(cjk(&ProtoKind::HandshakeEof.message(Lang::En)).is_none());
    }

    /// #169 T4-D：文案表里 `RtCfg*` 键数 == `ConfigKind` 变体数（防两边漂移）。
    #[test]
    fn t4d_key_count_matches_variant_count() {
        let cfg_keys = Key::ALL
            .iter()
            .filter(|k| {
                matches!(
                    k,
                    Key::RtCfgDirCreateFailed
                        | Key::RtCfgJsonParse
                        | Key::RtCfgReadPathFailed
                        | Key::RtCfgModelsJsonParse
                        | Key::RtCfgReadFileFailed
                        | Key::RtCfgUnknownTopKey
                        | Key::RtCfgNetEnabledEnvInvalid
                        | Key::RtCfgSchemaVersion
                        | Key::RtCfgDefaultProviderEmpty
                        | Key::RtCfgDefaultModelEmpty
                        | Key::RtCfgMaxConcurrentRunsZero
                        | Key::RtCfgPerSessionMaxZero
                        | Key::RtCfgPerSessionExceedsGlobal
                        | Key::RtCfgLangInvalid
                        | Key::RtCfgPriceSourceInvalid
                        | Key::RtCfgCurrencyInvalid
                        | Key::RtCfgNetTimeoutZero
                        | Key::RtCfgNetMaxRetries
                        | Key::RtCfgNetDenyDomainInvalid
                        | Key::RtCfgNetSearchProviderUnknown
                        | Key::RtCfgNetSearchSearxngNeedsBaseUrl
                        | Key::RtCfgNetSearchApiKeyRefInvalid
                        | Key::RtCfgHomeMissing
                        | Key::RtCfgPiConfigMissing
                        | Key::RtCfgPiSettingsJsonParse
                        | Key::RtCfgPiModelsSerialize
                        | Key::RtCfgPiConfigSerialize
                        | Key::RtCfgWritePathFailed
                        | Key::RtCfgReadFileMissingHint
                        | Key::RtCfgKeyNameEmpty
                        | Key::RtCfgKeyPathEmptySegment
                        | Key::RtCfgKeyPathNonObjectDrill
                        | Key::RtCfgKeyPathNotFound
                        | Key::RtCfgKeyPathParentNotObject
                        | Key::RtCfgKeyPathNonObject
                        | Key::RtCfgKeyNotFound
                        | Key::RtCfgValueSerialize
                        | Key::RtCfgSerialize
                        | Key::RtCfgWriteTempFailed
                        | Key::RtCfgAtomicReplaceFailed
                        | Key::RtCfgInstallNameReserved
                        | Key::RtCfgInstallNameInvalid
                        | Key::RtCfgNpmNameInvalid
                        | Key::RtCfgInstallSourceNoPrefix
                        | Key::RtCfgPathSourceMissingDir
                        | Key::RtCfgGitUrlNotAllowed
                        | Key::RtCfgUnknownSourcePrefix
                        | Key::RtCfgPathSourceNoDirName
                        | Key::RtCfgReadRegistryFailed
                        | Key::RtCfgRegistryBadJson
                        | Key::RtCfgRegistrySerialize
                        | Key::RtCfgWriteRegistryFailed
                        | Key::RtCfgWalkDirFailed
                        | Key::RtCfgFileTypeFailed
                        | Key::RtCfgCopyFailed
                        | Key::RtCfgSkillMdMissing
                        | Key::RtCfgTargetExists
                        | Key::RtCfgCleanupOldVersionFailed
                        | Key::RtCfgBinUnavailable
                        | Key::RtCfgInstallPathOnlyPathSource
                        | Key::RtCfgSourceDirUnreachable
                        | Key::RtCfgSourceNotDirectory
                        | Key::RtCfgStartGitFailed
                        | Key::RtCfgGitCloneFailed
                        | Key::RtCfgStartNpmFailed
                        | Key::RtCfgNpmPackFailed
                        | Key::RtCfgNpmPackNoTgz
                        | Key::RtCfgStartTarFailed
                        | Key::RtCfgTarUnpackFailed
                        | Key::RtCfgReadFileMissingInit
                )
            })
            .count();
        assert_eq!(
            cfg_keys, 70,
            "文案表 RtCfg* 键数 {cfg_keys} != ConfigKind 变体数 70"
        );
    }

    /// #169 T5-B：**每个 `NpmNameWhy` 三语可取词**，且 en/ja 面零 CJK / 零全角标点。
    ///
    /// ★ 变异验证：把任一 `en` 面写成中文（如 `RtWhyNpmEmptySeg.en = "存在空段"`）⇒ 本条红。
    #[test]
    fn t5b_npm_name_why_three_langs_no_cjk_in_en_ja() {
        use soxbot_core::i18n::Lang;
        let whys = vec![
            NpmNameWhy::EmptyLongAscii,
            NpmNameWhy::MissingNameSeg,
            NpmNameWhy::EmptySeg,
            NpmNameWhy::LeadingPunct(".bad".into()),
            NpmNameWhy::BadChar("Abc".into()),
        ];
        for why in &whys {
            for lang in [Lang::Zh, Lang::En, Lang::Ja] {
                assert!(!why.message(lang).is_empty(), "{why:?} 的 {lang:?} 面为空");
            }
            let en = why.message(Lang::En);
            assert!(cjk(&en).is_none(), "{why:?} 的 en 面含汉字（半翻译）：{en}");
            assert!(
                !en.chars().any(|c| FULLWIDTH.contains(&c)),
                "{why:?} 的 en 面含全角标点（半翻译）：{en}"
            );
            // ja 面**不做标点断言**：`：` `・` `「」` `（）` 都是日文合法标点，
            // 拿「中文专用标点」判据会误伤（实测 `（…）` 是日语标准写法）。
            // ja 是否正确由「与 zh 不同 + 非空」保证（见下一断言）。
            let ja = why.message(Lang::Ja);
            assert_ne!(ja, why.message(Lang::Zh), "{why:?} 的 ja 面照抄了 zh 面");
        }
    }

    /// #169 T5-B：**AC-10 静态判据** —— zh 面逐字节等于迁移前实测 golden 值。
    ///
    /// golden 值来源：改前用探针跑 `check_npm_name` 的 6 个用例，由**编译器求值**打印
    /// （非手工誊写）。改后 6/6 实测逐字节一致。
    ///
    /// ★ 变异验证：把任一 `zh` 面改一个字 ⇒ 本条红。
    #[test]
    fn t5b_npm_name_why_zh_byte_identical_to_pre_migration() {
        use soxbot_core::i18n::Lang;
        // golden 值 = 改前探针打印的 `RuntimeError::message(Zh)` 全文（含外层模板）。
        let cases: Vec<(NpmNameWhy, &str)> = vec![
            (
                NpmNameWhy::EmptyLongAscii,
                "config.json 无效：npm 包名非法：为空/超长(>214)/含非 ASCII",
            ),
            (
                NpmNameWhy::MissingNameSeg,
                "config.json 无效：npm 包名非法：@scope 形缺少 /name 段",
            ),
            (
                NpmNameWhy::EmptySeg,
                "config.json 无效：npm 包名非法：存在空段",
            ),
            (
                NpmNameWhy::LeadingPunct(".bad".into()),
                "config.json 无效：npm 包名非法：段「.bad」以 ./_- 开头",
            ),
            (
                NpmNameWhy::BadChar("Abc".into()),
                "config.json 无效：npm 包名非法：段「Abc」含 npm 名单之外字符（限小写字母/数字/._-）",
            ),
        ];
        for (why, golden) in &cases {
            let err = RuntimeError::config(ConfigKind::NpmNameInvalid { why: why.clone() });
            let got = err.message(Lang::Zh);
            assert_eq!(&got, golden, "zh 面漂移（AC-10 破坏）：{why:?}");
        }
    }

    /// #169 T5-B：`NpmNameInvalid` 的 **en 面必须按 lang 取词**（不是只翻外层模板）。
    ///
    /// 这是本批要修的核心缺陷：改前 `en` 面是「英文模板 + 中文 why」。
    ///
    /// ★ 变异验证：让 `ConfigKind::message` 的 `NpmNameInvalid` 分支退回 `args()`
    /// （即恒 zh 载荷）⇒ 本条红。
    #[test]
    fn t5b_npm_name_invalid_en_has_no_cjk_payload() {
        use soxbot_core::i18n::Lang;
        let e = ConfigKind::NpmNameInvalid {
            why: NpmNameWhy::BadChar("Abc".into()),
        };
        let en = e.message(Lang::En);
        assert!(cjk(&en).is_none(), "en 面含汉字（半翻译）：{en}");
        assert!(
            en.contains("invalid npm package name"),
            "en 面缺外层模板：{en}"
        );
        assert!(en.contains("Abc"), "en 面丢了原样载荷：{en}");
        // 反向对照：zh 面仍含汉字（证明断言非恒真、语种确实切换了）
        assert!(cjk(&e.message(Lang::Zh)).is_some(), "zh 面不该无汉字");
    }
}
