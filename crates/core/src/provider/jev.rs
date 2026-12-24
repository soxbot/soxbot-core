//! TypeSafe Jev（System One 决策模型）transport —— #197 T1（spike `spikes/jev-classify`
//! 映射核升格，commit `0b9651e` 判例）。
//!
//! # 三态语义（对齐 `crate::agent::classifier` 的 `ClassifyOutcome`）
//!
//! Jev `choice` **永远返回一个选项**（官方判例：台灯消息 0.96 硬选 desk_pro）——
//! 采信与否必须由 **companion Noul**（同请求并行一道 yes/no 题「是否恰有一个选项
//! 适用」）判定。三态映射：
//!
//! | Jev 面 | ClassifyOutcome 面 |
//! | ------ | ------ |
//! | `noul >= NOUL_YES` 且 choice 在 options 内 | `Classified`（label 原样） |
//! | `noul < NOUL_YES`（<=0.3 无选项适用 / 0.3~0.7 中间带） | `Unclear`（label 留诊断线索） |
//! | HTTP/网络/解析错误（含 4xx/5xx、超时） | `Unavailable`（error 留因） |
//!
//! # 安全注记
//!
//! - API key 经 ureq header 传（进程内，**不进 argv**、不落盘、不打印）；
//! - 请求体仅含调用方传入的 state/questions——**出域最小化**（#197 AC-8）；
//! - HTTP 总超时由构造参数注入（#197 F5：`timeoutMs` 缺省 800ms；路由面超时即
//!   回落主力，本模块不做重试——fail-open 由调用方兜底）。

use std::io::Read as _;
use std::time::Duration;

use serde_json::{Value, json};

use super::error::{NetworkDetail, ProviderError};
use crate::agent::classifier::{ClassifyOutcome, ClassifyStatus};
use crate::i18n::{Key, Lang};
use crate::tools::approval::ApprovalRequest;

/// companion Noul「明确是」阈值（官方判例 YES=0.7；S2 F1 采信条件之一）。
pub const NOUL_YES: f64 = 0.7;

/// 路由 choice 候选集（3tier D1 业主裁定 1A：**三目**——`trivial`/`light`/`work`；
/// `Unclear` 不进候选集，由 companion Noul 唯一判定；判成 `work` 的代价 =
/// 回到现状，fail-open 无害。两目时期（#197 D2）的标定数据对 trivial/work
/// 两端仍有效，light 端由 T4 live 标定补齐）。
pub const ROUTE_OPTIONS: [&str; 3] = ["trivial", "light", "work"];

/// 简单任务标签（3tier：`trivial` ⇒ low、`light` ⇒ mid（mid 未配 ⇒ 回落 high，
/// 2A）；`work` 恒回落主力。采信仍由 Noul 门 + 调用方阈值共同把守）。
pub const ROUTE_TRIVIAL: &str = "trivial";

/// 轻量任务标签（3tier D1：中等任务——单文件小改/短解释类；router 侧按
/// `mid_threshold` 置信带决定是否下探 mid）。
pub const ROUTE_LIGHT: &str = "light";

/// 路由 choice 题面（两次独立请求架构；保持中性——策略语义全在 Noul 门）。
pub const ROUTE_CHOICE_INSTRUCTIONS: &str =
    "Which option applies to the state? Choose exactly one.";

/// 路由相关性 Noul 门题面（T5 live 标定裁定：措辞「is a relevant coding-assistant
/// request」实测区分度 trivial 0.87–0.93 / work 0.94 / off-topic 0.07–0.08）。
pub const ROUTE_RELEVANCE_INSTRUCTIONS: &str =
    "The state is a relevant coding-assistant request (either a simple question or actual work).";

/// #211 A2 审批辅助 choice 候选集（D3：**两目** `allow`/`escalate`——deny 语义由
/// escalate 承载；Issue 原文三态与此处两目的差异在 Issue 关闭评论说明）。
pub const APPROVAL_OPTIONS: [&str; 2] = ["allow", "escalate"];

/// #211 A2：`allow` 标签。
pub const APPROVAL_ALLOW: &str = "allow";

/// #211 A2 审批辅助 choice 题面（中性——策略语义全在 Noul 门，与路由面同构）。
pub const APPROVAL_CHOICE_INSTRUCTIONS: &str = "Should this operation be allowed without human confirmation, or escalated to a human? Choose exactly one.";

/// #211 A2 审批辅助 Noul 门题面（独立请求——兜住 choice 硬选陷阱；措辞为
/// 「低风险且无需人工确认」的安全向判断，与路由面「相关性」门语义不同）。
pub const APPROVAL_RELEVANCE_INSTRUCTIONS: &str =
    "The operation is low-risk and safe to run without human confirmation.";

/// Jev System One 端点路径（拼接在调用方给的 base 之后）。
pub const SYSTEM_ONE_PATH: &str = "/v1/systemone";

/// Jev HTTP transport（进程内 ureq——API key 进 header **不进 argv**，比 spike 的
/// curl config 文件面更干净；stub/live 同构：测试用本地 TCP stub 复刻 System One
/// 契约，判例 `client.rs` 测试模块 `Mock`）。
pub struct JevTransport {
    agent: ureq::Agent,
    api_key: String,
    /// System One 完整 endpoint。
    endpoint: String,
}

impl JevTransport {
    /// 生产构造：endpoint = base + [`SYSTEM_ONE_PATH`]；连接超时 3s，总超时 =
    /// `timeout_ms`（#197 F5 旋钮；路由面超时即回落，本模块不重试）。
    #[must_use]
    pub fn new(base_url: &str, api_key: String, timeout_ms: u64) -> Self {
        let endpoint = format!("{base_url}{SYSTEM_ONE_PATH}");
        Self::with_endpoint(endpoint, api_key, timeout_ms)
    }

    /// endpoint 直构造（生产入口 [`JevTransport::new`] 组装后委托；测试以本地
    /// stub 地址直接构造）。
    #[must_use]
    pub fn with_endpoint(endpoint: impl Into<String>, api_key: String, timeout_ms: u64) -> Self {
        let config = ureq::config::Config::builder()
            .http_status_as_error(false)
            .timeout_connect(Some(Duration::from_millis(3_000)))
            .timeout_global(Some(Duration::from_millis(timeout_ms.max(1))))
            .build();
        Self {
            agent: config.new_agent(),
            api_key,
            endpoint: endpoint.into(),
        }
    }

    /// 同 endpoint/凭据、换总超时的副本（#211 D5：`approvalAssist.timeoutMs`
    /// 与路由面 `decision.timeoutMs` 各自独立——审批旁路按子段超时派生）。
    #[must_use]
    pub fn with_timeout(&self, timeout_ms: u64) -> Self {
        Self::with_endpoint(self.endpoint.clone(), self.api_key.clone(), timeout_ms)
    }

    /// 测试访问器（`with_timeout` 保真钉板用；不进生产 API）。
    #[cfg(test)]
    #[must_use]
    pub fn endpoint_for_test(&self) -> &str {
        &self.endpoint
    }

    /// 测试访问器（同上；断言只比对，测试输出不回显真实凭据）。
    #[cfg(test)]
    #[must_use]
    pub fn api_key_for_test(&self) -> &str {
        &self.api_key
    }

    /// POST 一次 System One 请求，返回应答 JSON；错误统一收敛 [`ProviderError`]。
    pub fn system_one(&self, body: &Value) -> Result<Value, ProviderError> {
        let resp = self
            .agent
            .post(&self.endpoint)
            .header("Authorization", &format!("Bearer {}", self.api_key))
            .send_json(body)
            .map_err(|e| ProviderError::Network {
                url: self.endpoint.clone(),
                detail: NetworkDetail::Transport(e.to_string()),
            })?;
        if !resp.status().is_success() {
            let status = resp.status().as_u16();
            let mut excerpt = String::new();
            let _ = resp
                .into_body()
                .into_reader()
                .take(300)
                .read_to_string(&mut excerpt);
            return Err(ProviderError::Api {
                status,
                url: self.endpoint.clone(),
                body_excerpt: excerpt,
                retry_after: None,
            });
        }
        // 体限长（64 KiB——System One 应答很小，越界/读失败按 Network 收敛）。
        let mut bytes = Vec::new();
        if let Err(e) = resp
            .into_body()
            .into_reader()
            .take(64 * 1024)
            .read_to_end(&mut bytes)
        {
            return Err(ProviderError::Network {
                url: self.endpoint.clone(),
                detail: NetworkDetail::StreamRead(e.to_string()),
            });
        }
        serde_json::from_slice(&bytes).map_err(|e| ProviderError::Network {
            url: self.endpoint.clone(),
            detail: NetworkDetail::Transport(
                Key::JevErrNotJson.render(Lang::Zh, &[&e.to_string()]),
            ),
        })
    }

    /// 单次结构化判定（spike `jev_classify` 升格）：构造 choice + companion Noul
    /// 双问请求，应答映射 [`ClassifyOutcome`] 三态。
    #[must_use]
    pub fn classify(&self, question: &str, options: &[&str]) -> ClassifyOutcome {
        let body = build_request(question, options);
        match self.system_one(&body) {
            Ok(resp) => map_answer(&resp, options).unwrap_or_else(|e| outcome_unavailable(&e)),
            Err(e) => outcome_unavailable(&e.to_string()),
        }
    }

    /// #197 T2 / 3tier D1：意图路由判定（[`ROUTE_OPTIONS`] 三目）。
    ///
    /// **两次独立请求**（T5 live 标定裁定，台账 2026-02-14）：单请求双问会互相
    /// 干扰（具体化 Noul 措辞使 choice 在 trivial 样例翻转 conf 0.12，且
    /// off-topic 双票同向误判 0.82+0.98 ⇒ 错路由）。拆分后真机数据：
    /// choice 单发 trivial 命中 conf 0.02–0.16 / work 0.74–0.80；相关性 Noul
    /// 单发（[`ROUTE_RELEVANCE_INSTRUCTIONS`]）trivial 0.87–0.93 / work
    /// 0.94 / off-topic 0.07–0.08——硬选陷阱（off-topic p=1.0 选 trivial）被
    /// 独立 Noul 门干净拦截。
    ///
    /// 采信语义（双闸）：`choice == ROUTE_TRIVIAL` 且 `relevance ≥ NOUL_YES`
    /// ⇒ `Classified(trivial)`；其余（work / 低相关 / 解析失败 / 网络失败）⇒
    /// `Unclear`/`Unavailable`——fail-open 回落主力由调用方 [`ModelRouter`]
    /// 判定。延迟×2、成本×2 是裁定接受的代价。
    #[must_use]
    pub fn route(&self, user_message: &str) -> RouteVerdict {
        let choice_body = json!({
            "model": "jev-latest",
            "state": user_message,
            "questions": {
                "decision": {
                    "type": "choice",
                    "instructions": ROUTE_CHOICE_INSTRUCTIONS,
                    "criteria": route_criteria(&ROUTE_OPTIONS),
                },
            },
        });
        let relevance_body = json!({
            "model": "jev-latest",
            "state": user_message,
            "questions": {
                "relevance": {
                    "type": "noul",
                    "instructions": ROUTE_RELEVANCE_INSTRUCTIONS,
                },
            },
        });
        let (choice_resp, relevance_resp) = match (|| {
            Ok::<_, ProviderError>((
                self.system_one(&choice_body)?,
                self.system_one(&relevance_body)?,
            ))
        })() {
            Ok(pair) => pair,
            Err(e) => return RouteVerdict::unavailable(&e.to_string()),
        };
        map_route(&choice_resp, &relevance_resp).unwrap_or_else(|e| RouteVerdict::unavailable(&e))
    }

    /// #211 A2 审批辅助判定（D3：choice `allow`/`escalate` 两目 + 独立 Noul 门双闸）。
    ///
    /// 与 [`Self::route`] 同构的**两次独立请求**（T5 live 标定裁定：单请求双问互扰）：
    /// 第 1 发 choice（题面带操作类型），第 2 发 Noul 风险门。采信语义
    /// **fail-closed**（与路由面 fail-open 相反）：`choice == allow && noul ≥ NOUL_YES`
    /// ⇒ [`ApprovalAdvice::Allow`]；其余（escalate / 低 noul / Unclear / Unavailable /
    /// 解析失败 / 网络）⇒ [`ApprovalAdvice::Escalate`]——判错代价是「放行危险操作」，
    /// 方向必须反转。证据（choice prob / noul prob / error）随 advice 透传供 journal。
    #[must_use]
    pub fn approval_assist(&self, req: &ApprovalRequest) -> ApprovalAdvice {
        let state = approval_state(req);
        let choice_body = json!({
            "model": "jev-latest",
            "state": state,
            "questions": {
                "decision": {
                    "type": "choice",
                    "instructions": APPROVAL_CHOICE_INSTRUCTIONS,
                    "criteria": route_criteria(&APPROVAL_OPTIONS),
                },
            },
        });
        let noul_body = json!({
            "model": "jev-latest",
            "state": state,
            "questions": {
                "risk": {
                    "type": "noul",
                    "instructions": APPROVAL_RELEVANCE_INSTRUCTIONS,
                },
            },
        });
        let (choice_resp, noul_resp) = match (|| {
            Ok::<_, ProviderError>((self.system_one(&choice_body)?, self.system_one(&noul_body)?))
        })() {
            Ok(pair) => pair,
            Err(e) => return ApprovalAdvice::escalate_unavailable(&e.to_string()),
        };
        map_approval(&choice_resp, &noul_resp)
            .unwrap_or_else(|e| ApprovalAdvice::escalate_unavailable(&e))
    }
}

/// #211 A2：审批辅助建议（**建议 ≠ 决策**——最终裁决在人/既有审批策略）。
#[derive(Debug, Clone, PartialEq)]
pub enum ApprovalAdvice {
    /// `choice == allow && noul ≥ NOUL_YES`。
    Allow {
        /// choice 置信度（Jev `confidence`，仅观测）。
        choice_prob: f64,
        /// Noul 风险门概率（≥ NOUL_YES）。
        noul_prob: f64,
    },
    /// 其余一切（fail-closed）。`reason` 为判定证据或错误摘要（诊断面，限长 200）。
    Escalate {
        /// choice 置信度（Unclear 时可能 >0——仅观测）。
        choice_prob: f64,
        /// Noul 概率（不可用时 0.0）。
        noul_prob: f64,
        /// 证据：`noul=x choice=y` 或错误摘要。
        reason: String,
    },
}

impl ApprovalAdvice {
    fn escalate_unavailable(error: &str) -> Self {
        Self::Escalate {
            choice_prob: 0.0,
            noul_prob: 0.0,
            reason: error.chars().take(200).collect(),
        }
    }
}

/// #211 A2 题面状态串：操作类型 + blast radius（有则带）+ 文本——出域最小化
/// （仅 kind+text，无会话历史/系统提示/工作区内容）。
fn approval_state(req: &ApprovalRequest) -> String {
    let mut s = format!("Operation type: {}\n", req.kind.label());
    if let Some(br) = req.blast_radius {
        s.push_str(&format!("Blast radius: {br}\n"));
    }
    s.push_str("Operation:\n");
    s.push_str(&req.text);
    s
}

/// #211 A2 应答映射（fail-closed）：`choice == allow && noul ≥ NOUL_YES` ⇒ Allow；
/// 其余 ⇒ Escalate（error 留证据）。
fn map_approval(choice_resp: &Value, noul_resp: &Value) -> Result<ApprovalAdvice, String> {
    let answers = choice_resp
        .get("answers")
        .and_then(Value::as_object)
        .ok_or(Key::JevErrNoAnswers.get(Lang::Zh))?;
    let decision = answers
        .get("decision")
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let choice = decision
        .get("choice")
        .and_then(Value::as_str)
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let noul = noul_resp
        .get("answers")
        .and_then(|a| a.get("risk"))
        .and_then(|a| a.get("noul"))
        .and_then(Value::as_f64)
        .ok_or(Key::JevErrNoNoul.get(Lang::Zh))?;
    let choice_prob = decision
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    if choice == APPROVAL_ALLOW && noul >= NOUL_YES {
        Ok(ApprovalAdvice::Allow {
            choice_prob,
            noul_prob: noul,
        })
    } else {
        Ok(ApprovalAdvice::Escalate {
            choice_prob,
            noul_prob: noul,
            reason: format!("noul={noul:.2} choice={choice}"),
        })
    }
}

/// 路由判定结果（#197 T2：`ModelRouter` 的输入面——三态 + 判定证据）。
///
/// 与 [`ClassifyOutcome`] 的差异：label 固定 ∈ [`ROUTE_OPTIONS`] ∪ 空串，
/// 且带 choice 置信度（AC-2 采信条件之一）。
#[derive(Debug, Clone, PartialEq)]
pub struct RouteVerdict {
    /// `Classified` ⇒ label ∈ [`ROUTE_OPTIONS`]；`Unclear`/`Unavailable` ⇒ 空串
    /// （诊断走 `error`）。
    pub status: ClassifyStatus,
    /// Classified 且 status 采信时 = 命中标签（`trivial`/`light`/`work`）。
    pub label: String,
    /// choice 置信度（Jev 应答 `confidence`；缺失 ⇒ 0.0——**不猜**，0.0 过不了
    /// 任何合理阈值，天然 fail-open）。
    pub choice_prob: f64,
    /// Unavailable ⇒ 错误渲染；Unclear ⇒ 判定证据（`noul=x choice=y`）；
    /// Classified ⇒ 空。限长 200（诊断面，不进用户可见面）。
    pub error: String,
    /// provider 真值 token 计数（无 usage ⇒ 0）。
    pub tokens_in: u64,
    pub tokens_out: u64,
}

impl RouteVerdict {
    /// `Unavailable` 收敛（error 限长 200，判例 `outcome_unavailable`）。
    fn unavailable(error: &str) -> Self {
        Self {
            status: ClassifyStatus::Unavailable,
            label: String::new(),
            choice_prob: 0.0,
            error: error.chars().take(200).collect(),
            tokens_in: 0,
            tokens_out: 0,
        }
    }
}

/// 构造 System One 请求（choice + companion Noul 两问并行；官方 quickstart 契约：
/// choice `criteria` = 选项 map，noul 带 instructions 说明判定边界；请求体仅含
/// state + questions 两键——出域最小化，AC-8）。
fn build_request(question: &str, options: &[&str]) -> Value {
    json!({
        "model": "jev-latest",
        "state": question,
        "questions": {
            "decision": {
                "type": "choice",
                "instructions": "Which option applies to the state? Choose exactly one.",
                "criteria": route_criteria(options),
            },
            "any_option_fits": {
                "type": "noul",
                "instructions": "Exactly one of the decision options applies to the state.",
            },
        },
    })
}

/// choice `criteria` 选项 map（官方契约：键 = 选项名，值 = 描述）。
fn route_criteria(options: &[&str]) -> serde_json::Map<String, Value> {
    let mut criteria = serde_json::Map::new();
    for o in options {
        criteria.insert((*o).to_string(), json!(format!("The decision is: {o}")));
    }
    criteria
}

/// System One 应答 → 三态（映射核——spike 判例逐分支对齐；解析失败 ⇒ Err，由
/// 上游收敛 `Unavailable`）。
fn map_answer(resp: &Value, options: &[&str]) -> Result<ClassifyOutcome, String> {
    let answers = resp
        .get("answers")
        .and_then(Value::as_object)
        .ok_or(Key::JevErrNoAnswers.get(Lang::Zh))?;
    let choice = answers
        .get("decision")
        .and_then(|a| a.get("choice"))
        .and_then(Value::as_str)
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let noul = answers
        .get("any_option_fits")
        .and_then(|a| a.get("noul"))
        .and_then(Value::as_f64)
        .ok_or(Key::JevErrNoNoul.get(Lang::Zh))?;
    let (tokens_in, tokens_out) = resp.get("usage").map_or((0, 0), |u| {
        (
            u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
            u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
        )
    });
    // 采信条件（S2 F1）：noul >= 0.7 且 choice 属于 options；任一不满足 ⇒ Unclear
    //（choice 永远有值——可能硬选错；不采信时 label 留诊断线索）。
    if noul >= NOUL_YES && options.contains(&choice) {
        Ok(ClassifyOutcome {
            status: ClassifyStatus::Classified,
            label: choice.to_string(),
            error: String::new(),
            tokens_in,
            tokens_out,
        })
    } else {
        Ok(ClassifyOutcome {
            status: ClassifyStatus::Unclear,
            label: format!("noul={noul:.2} choice={choice}"),
            error: String::new(),
            tokens_in,
            tokens_out,
        })
    }
}

/// 路由应答 → [`RouteVerdict`]（#197 T2；两次独立请求——choice 应答与相关性
/// Noul 应答分别解析，双闸采信：`choice ∈ {trivial, light}` 且
/// `relevance ≥ NOUL_YES`；3tier D1：三目一次直出，Noul 门语义不变——
/// 「relevant coding-assistant request」天然覆盖三档；任一不满足 ⇒ Unclear，
/// label 空且 error 留判定证据。live 判据见 [`JevTransport::route`] 文档）。
/// `choice_prob` 仅透传供观测（T5 裁定：单判据 conf 对 trivial 误判样例无
/// 区分度，live 数据 conf 0.74–0.82 落在 work 与误判之间不可分），不参与
/// jev 层采信；router 侧仅对 light→mid 下探加置信带（3tier D3）。
fn map_route(choice_resp: &Value, relevance_resp: &Value) -> Result<RouteVerdict, String> {
    let answers = choice_resp
        .get("answers")
        .and_then(Value::as_object)
        .ok_or(Key::JevErrNoAnswers.get(Lang::Zh))?;
    let decision = answers
        .get("decision")
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let choice = decision
        .get("choice")
        .and_then(Value::as_str)
        .ok_or(Key::JevErrNoChoice.get(Lang::Zh))?;
    let relevance = relevance_resp
        .get("answers")
        .and_then(|a| a.get("relevance"))
        .and_then(|a| a.get("noul"))
        .and_then(Value::as_f64)
        .ok_or(Key::JevErrNoNoul.get(Lang::Zh))?;
    let choice_prob = decision
        .get("confidence")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let (tokens_in, tokens_out) = [choice_resp.get("usage"), relevance_resp.get("usage")]
        .into_iter()
        .fold((0u64, 0u64), |(ci, co), u| {
            let u = u.unwrap_or(&Value::Null);
            (
                ci + u.get("input_tokens").and_then(Value::as_u64).unwrap_or(0),
                co + u.get("output_tokens").and_then(Value::as_u64).unwrap_or(0),
            )
        });
    // 双闸采信（T5 live 裁定 + 3tier D1）：choice 命中 trivial/light 且相关性门
    // ≥ NOUL_YES。work / 低相关 / off-topic 硬选 ⇒ Unclear（error 留证据，
    // fail-open 在调用方）。label 属于 trivial/light 档时由 router 侧分档定采信。
    if (choice == ROUTE_TRIVIAL || choice == ROUTE_LIGHT) && relevance >= NOUL_YES {
        Ok(RouteVerdict {
            status: ClassifyStatus::Classified,
            label: choice.to_string(),
            choice_prob,
            error: String::new(),
            tokens_in,
            tokens_out,
        })
    } else {
        Ok(RouteVerdict {
            status: ClassifyStatus::Unclear,
            label: String::new(),
            choice_prob: 0.0,
            error: format!("relevance={relevance:.2} choice={choice}"),
            tokens_in,
            tokens_out,
        })
    }
}

/// `Unavailable` 收敛（error 限长 200——诊断面，不是回显面）。
fn outcome_unavailable(error: &str) -> ClassifyOutcome {
    ClassifyOutcome {
        status: ClassifyStatus::Unavailable,
        label: String::new(),
        error: error.chars().take(200).collect(),
        tokens_in: 0,
        tokens_out: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support::accept_with_retry;
    use std::io::Write as _;
    use std::net::TcpListener;
    use std::thread;

    /// 本地 TCP stub（一请求一连接，回 canned JSON；判例 `client.rs::Mock` 简化——
    /// 状态行固定 200，body 原样回放，捕获全部请求字节）。
    struct Stub {
        port: u16,
        handle: Option<thread::JoinHandle<Vec<u8>>>,
    }

    impl Stub {
        fn start(replies: Vec<String>) -> Stub {
            let listener = TcpListener::bind("127.0.0.1:0").expect("bind");
            let port = listener.local_addr().expect("addr").port();
            let handle = thread::spawn(move || {
                let mut captured = Vec::new();
                for reply in replies {
                    let Some((mut sock, _)) = accept_with_retry(|| listener.accept()) else {
                        return captured;
                    };
                    let mut buf: Vec<u8> = Vec::new();
                    let mut tmp = [0u8; 4096];
                    let mut header_end = 0usize;
                    let mut body_len = 0usize;
                    loop {
                        let n = sock.read(&mut tmp).unwrap_or(0);
                        if n == 0 {
                            break;
                        }
                        buf.extend_from_slice(&tmp[..n]);
                        if header_end == 0
                            && let Some(pos) = buf.windows(4).position(|w| w == b"\r\n\r\n")
                        {
                            header_end = pos + 4;
                            let head = String::from_utf8_lossy(&buf[..pos]);
                            body_len = head
                                .lines()
                                .find_map(|l| {
                                    let (k, v) = l.split_once(':')?;
                                    k.eq_ignore_ascii_case("content-length")
                                        .then(|| v.trim().parse::<usize>().ok())?
                                })
                                .unwrap_or(0);
                        }
                        if header_end > 0 && buf.len() - header_end >= body_len {
                            break;
                        }
                    }
                    captured.extend_from_slice(&buf);
                    let resp = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        reply.len(),
                        reply
                    );
                    let _ = sock.write_all(resp.as_bytes());
                    let _ = sock.flush();
                }
                captured
            });
            Stub {
                port,
                handle: Some(handle),
            }
        }

        fn requests(mut self) -> Vec<u8> {
            self.handle.take().expect("handle").join().expect("join")
        }
    }

    fn ok_body(choice: &str, conf: f64, noul: f64, tin: u64, tout: u64) -> String {
        json!({
            "answers": {
                "decision": { "type": "choice", "choice": choice, "confidence": conf },
                "any_option_fits": { "type": "noul", "noul": noul }
            },
            "usage": { "input_tokens": tin, "output_tokens": tout }
        })
        .to_string()
    }

    /// route() 双请求 canned 应答（T5 裁定：两次独立请求——第一发 choice、
    /// 第二发相关性 Noul）。
    fn route_body(choice: &str, conf: f64, relevance: f64, tin: u64, tout: u64) -> Vec<String> {
        vec![
            json!({
                "answers": { "decision": { "type": "choice", "choice": choice, "confidence": conf } },
                "usage": { "input_tokens": tin / 2, "output_tokens": tout / 2 }
            })
            .to_string(),
            json!({
                "answers": { "relevance": { "type": "noul", "noul": relevance } },
                "usage": { "input_tokens": tin - tin / 2, "output_tokens": tout - tout / 2 }
            })
            .to_string(),
        ]
    }

    const OPTIONS: [&str; 3] = ["trivial", "light", "work"];

    fn jev(port: u16) -> JevTransport {
        JevTransport::with_endpoint(
            format!("http://127.0.0.1:{port}/v1/systemone"),
            "stub-key".into(),
            2000,
        )
    }

    /// spike M0 直测映射核（无 HTTP）：命中 ⇒ Classified + token 透传。
    #[test]
    fn t197_map_noul_high_classified_tokens() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "trivial", "confidence": 0.97 },
                "any_option_fits": { "type": "noul", "noul": 0.98 }
            },
            "usage": { "input_tokens": 428, "output_tokens": 73 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Classified));
        assert_eq!(o.label, "trivial");
        assert_eq!((o.tokens_in, o.tokens_out), (428, 73));
    }

    /// spike M0b 判例：choice 0.96 硬选也必须被 noul 否定 ⇒ Unclear（陷阱本体）。
    #[test]
    fn t197_map_noul_low_unclear_despite_high_conf() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "trivial", "confidence": 0.96 },
                "any_option_fits": { "type": "noul", "noul": 0.02 }
            },
            "usage": { "input_tokens": 549, "output_tokens": 63 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear));
        assert!(o.label.contains("noul=0.02"), "label={}", o.label);
    }

    /// spike M0c：中间带 0.4 ⇒ Unclear（不确定 ≠ Unavailable）。
    #[test]
    fn t197_map_noul_mid_band_unclear() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "work", "confidence": 0.5 },
                "any_option_fits": { "type": "noul", "noul": 0.4 }
            },
            "usage": { "input_tokens": 100, "output_tokens": 10 }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear));
    }

    /// choice 不在 options 内（模型自由发挥）⇒ Unclear 而非 Classified。
    #[test]
    fn t197_map_choice_outside_options_unclear() {
        let resp = json!({
            "answers": {
                "decision": { "type": "choice", "choice": "bogus", "confidence": 0.99 },
                "any_option_fits": { "type": "noul", "noul": 0.99 }
            }
        });
        let o = map_answer(&resp, &OPTIONS).expect("map");
        assert!(matches!(o.status, ClassifyStatus::Unclear), "{o:?}");
    }

    /// 缺 answers/decision ⇒ 映射 Err ⇒ classify 收敛 Unavailable。
    #[test]
    fn t197_map_missing_fields_err() {
        assert!(map_answer(&json!({"answers": {}}), &OPTIONS).is_err());
        assert!(map_answer(&json!({}), &OPTIONS).is_err());
    }

    /// spike M2c 升格：连接拒绝 ⇒ Unavailable + error 留因。
    #[test]
    fn t197_unavailable_connection_refused() {
        let t = JevTransport::with_endpoint("http://127.0.0.1:1/v1/systemone", "k".into(), 500);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Unavailable), "{out:?}");
        assert!(!out.error.is_empty());
    }

    /// stub 回 200 但应答缺 decision ⇒ Unavailable（解析错误收敛路径）。
    #[test]
    fn t197_http_200_bad_payload_unavailable() {
        let stub = Stub::start(vec![json!({"error": {"message": "boom"}}).to_string()]);
        let t = jev(stub.port);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Unavailable), "{out:?}");
        assert!(
            out.error.contains("decision") || out.error.contains("answers"),
            "error={}",
            out.error
        );
        let _ = stub.requests();
    }

    /// TC-AC8-1：请求体仅含调用方载荷（state + questions；无 messages/history 等
    /// 系统上下文），且 key 走 header（不进 argv）。
    #[test]
    fn t197_request_body_minimal_payload_ac8() {
        let stub = Stub::start(vec![ok_body("trivial", 0.9, 0.9, 10, 2)]);
        let t = jev(stub.port);
        let out = t.classify("bash rm -rf /tmp/x read-only?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Classified), "{out:?}");
        let req_bytes = stub.requests();
        let text = String::from_utf8_lossy(&req_bytes);
        assert!(
            text.starts_with("POST /v1/systemone"),
            "wire: {}",
            &text[..text.len().min(80)]
        );
        // ureq 归一化 header 名为小写，断言大小写不敏感（不依赖 wire 大小写）。
        assert!(
            text.to_ascii_lowercase()
                .contains("authorization: bearer stub-key"),
            "wire dump (first 600): {}",
            &text[..text.len().min(600)]
        );
        let body_start = text.find("\r\n\r\n").expect("header end") + 4;
        let body: Value = serde_json::from_str(text[body_start..].trim_end_matches('\0'))
            .expect("stub body json");
        assert_eq!(body["state"], json!("bash rm -rf /tmp/x read-only?"));
        assert_eq!(body["questions"]["decision"]["type"], "choice");
        assert_eq!(body["questions"]["any_option_fits"]["type"], "noul");
        assert_eq!(body["model"], json!("jev-latest"));
        // 出域最小化：请求体只有 model/state/questions 三键（AC-8）。
        let keys: Vec<&String> = body.as_object().expect("obj").keys().collect();
        assert_eq!(keys.len(), 3, "keys={keys:?}");
    }

    /// usage 缺失 ⇒ token 计数 0（不猜）。
    #[test]
    fn t197_tokens_missing_zero() {
        let stub = Stub::start(vec![
            json!({
                "answers": {
                    "decision": {"type": "choice", "choice": "work", "confidence": 0.8},
                    "any_option_fits": {"type": "noul", "noul": 0.9}
                }
            })
            .to_string(),
        ]);
        let t = jev(stub.port);
        let out = t.classify("q?", &OPTIONS);
        assert!(matches!(out.status, ClassifyStatus::Classified), "{out:?}");
        assert_eq!((out.tokens_in, out.tokens_out), (0, 0));
        let _ = stub.requests();
    }

    /// 阈值常量与 spike 判例一致（0.7 / endpoint 路径）。
    #[test]
    fn t197_constants_match_spike() {
        assert!((NOUL_YES - 0.7_f64).abs() < 1e-9);
        assert_eq!(SYSTEM_ONE_PATH, "/v1/systemone");
    }

    // ============ #197 T2：route() 面 ============

    /// route()：noul 高 + choice=trivial ⇒ Classified + confidence 透传。
    #[test]
    fn t197_route_classified_trivial_with_conf() {
        let stub = Stub::start(route_body("trivial", 0.93, 0.95, 428, 73));
        let t = jev(stub.port);
        let v = t.route("这个函数什么意思？");
        assert!(matches!(v.status, ClassifyStatus::Classified), "{v:?}");
        assert_eq!(v.label, "trivial");
        assert!((v.choice_prob - 0.93).abs() < 1e-9, "{:?}", v.choice_prob);
        assert_eq!((v.tokens_in, v.tokens_out), (428, 73));
        let _ = stub.requests();
    }

    /// route()：noul 低（choice 硬选陷阱）⇒ Unclear + error 留证据。
    #[test]
    fn t197_route_unclear_hard_pick_trapped() {
        // work ⇒ 不路由（fail-open 回主力）；相关性门数值留证据。
        let stub = Stub::start(route_body("work", 0.96, 0.94, 10, 2));
        let t = jev(stub.port);
        let v = t.route("Implement the router and run tests");
        assert!(matches!(v.status, ClassifyStatus::Unclear), "{v:?}");
        assert!(v.label.is_empty());
        assert!(v.error.contains("choice=work"), "error={}", v.error);
        let _ = stub.requests();
    }

    /// route()：off-topic 硬选陷阱（T5 live 判例）——choice=trivial 但相关性门
    /// 0.07 ⇒ Unclear（第二闸拦截）。
    #[test]
    fn t197_route_offtopic_relevance_gate_blocks() {
        let stub = Stub::start(route_body("trivial", 1.0, 0.07, 20, 4));
        let t = jev(stub.port);
        let v = t.route("hey, nice weather today");
        assert!(matches!(v.status, ClassifyStatus::Unclear), "{v:?}");
        assert!(v.error.contains("relevance=0.07"), "error={}", v.error);
        let _ = stub.requests();
    }

    /// route()：choice=light + noul 高 ⇒ Classified（3tier D1：三目直出，
    /// `light` 与 `trivial` 同样过 Noul 门——分档在 router 侧）。
    #[test]
    fn t3t_route_classified_light() {
        let stub = Stub::start(route_body("light", 0.88, 0.92, 120, 20));
        let t = jev(stub.port);
        let v = t.route("给这个函数加一行日志");
        assert!(matches!(v.status, ClassifyStatus::Classified), "{v:?}");
        assert_eq!(v.label, "light");
        assert!((v.choice_prob - 0.88).abs() < 1e-9, "{:?}", v.choice_prob);
        let _ = stub.requests();
    }

    /// route()：choice=light 但 noul 低 ⇒ Unclear（Noul 门语义不变，三档共用
    /// 同一相关性闸——不可能绕门进 mid）。
    #[test]
    fn t3t_route_light_relevance_gate_blocks() {
        let stub = Stub::start(route_body("light", 0.95, 0.10, 20, 4));
        let t = jev(stub.port);
        let v = t.route("hey, nice weather today");
        assert!(matches!(v.status, ClassifyStatus::Unclear), "{v:?}");
        assert!(v.error.contains("choice=light"), "error={}", v.error);
        let _ = stub.requests();
    }

    /// route()：choice=trivial + relevance 恰在阈值边界（0.7）⇒ Classified。
    #[test]
    fn t197_route_relevance_boundary_pass() {
        let stub = Stub::start(route_body("trivial", 0.02, 0.7, 20, 4));
        let t = jev(stub.port);
        let v = t.route("这个函数什么意思？");
        assert!(matches!(v.status, ClassifyStatus::Classified), "{v:?}");
        let _ = stub.requests();
    }

    /// route()：choice 应答缺 confidence ⇒ 0.0（不猜；透传面）。
    #[test]
    fn t197_route_conf_missing_zero() {
        let stub = Stub::start(vec![
            json!({
                "answers": { "decision": {"type": "choice", "choice": "trivial"} }
            })
            .to_string(),
            json!({ "answers": { "relevance": {"type": "noul", "noul": 0.9} } }).to_string(),
        ]);
        let t = jev(stub.port);
        let v = t.route("q?");
        assert!(matches!(v.status, ClassifyStatus::Classified), "{v:?}");
        assert_eq!(v.choice_prob, 0.0, "confidence 缺失 ⇒ 0.0 不猜");
        let _ = stub.requests();
    }

    /// route()：连接拒绝 ⇒ Unavailable（AC-3/AC-7 收敛路径；策略回落在调用方）。
    #[test]
    fn t197_route_unavailable_connection_refused() {
        let t = JevTransport::with_endpoint("http://127.0.0.1:1/v1/systemone", "k".into(), 500);
        let v = t.route("q?");
        assert!(matches!(v.status, ClassifyStatus::Unavailable), "{v:?}");
        assert!(!v.error.is_empty());
        assert_eq!((v.tokens_in, v.tokens_out), (0, 0));
    }

    /// route() 请求 wire 与 classify 同构（AC-8 复验：仅 state+questions 两问，
    /// 选项集 = ROUTE_OPTIONS 两目）。
    #[test]
    fn t197_route_wire_same_shape_as_classify() {
        let stub = Stub::start(route_body("work", 0.9, 0.9, 10, 2));
        let t = jev(stub.port);
        let v = t.route("把 #151 的语义改成三态");
        assert!(matches!(v.status, ClassifyStatus::Unclear), "{v:?}");
        let req_bytes = stub.requests();
        let text = String::from_utf8_lossy(&req_bytes);
        // 两次独立请求（T5 裁定）：各解析一发。
        let bodies: Vec<&str> = text
            .split("POST /v1/systemone HTTP/1.1")
            .filter(|seg| seg.contains("\r\n\r\n"))
            .collect();
        assert_eq!(bodies.len(), 2, "route() = 恰两次请求：{}", bodies.len());
        let mut saw_choice = false;
        let mut saw_relevance = false;
        for seg in bodies {
            let body_start = seg.find("\r\n\r\n").expect("header end") + 4;
            let body: Value = serde_json::from_str(seg[body_start..].trim_end_matches('\0'))
                .expect("stub body json");
            assert_eq!(body["state"], json!("把 #151 的语义改成三态"));
            assert_eq!(body["model"], json!("jev-latest"));
            let keys: Vec<&String> = body.as_object().expect("obj").keys().collect();
            assert_eq!(keys.len(), 3, "出域最小化：{keys:?}");
            let q = &body["questions"];
            if q.get("decision").is_some() {
                saw_choice = true;
                let criteria = q["decision"]["criteria"].as_object().expect("criteria map");
                assert_eq!(criteria.len(), 3, "候选集 = ROUTE_OPTIONS 三目");
                assert!(
                    criteria.contains_key("trivial")
                        && criteria.contains_key("light")
                        && criteria.contains_key("work")
                );
            }
            if q.get("relevance").is_some() {
                saw_relevance = true;
                assert_eq!(q["relevance"]["type"], "noul");
                assert_eq!(q["relevance"]["instructions"], ROUTE_RELEVANCE_INSTRUCTIONS);
            }
        }
        assert!(saw_choice && saw_relevance, "choice/relevance 各一发齐备");
    }

    // ───── #211 A2 审批辅助（approval_assist）─────────────────────────────────

    /// approval_assist 双请求 canned 应答（第一发 choice、第二发 risk Noul）。
    fn approval_body(choice: &str, conf: f64, noul: f64) -> Vec<String> {
        vec![
            json!({
                "answers": { "decision": { "type": "choice", "choice": choice, "confidence": conf } },
                "usage": { "input_tokens": 50, "output_tokens": 5 }
            })
            .to_string(),
            json!({
                "answers": { "risk": { "type": "noul", "noul": noul } },
                "usage": { "input_tokens": 50, "output_tokens": 5 }
            })
            .to_string(),
        ]
    }

    fn bash_req(cmd: &str) -> ApprovalRequest {
        ApprovalRequest::bash(cmd, None)
    }

    /// A2：allow 判例——choice=allow 且 noul≥0.7 ⇒ Allow，概率透传。
    #[test]
    fn t211_a2_allow_when_choice_allow_and_noul_high() {
        let stub = Stub::start(approval_body("allow", 0.94, 0.91));
        let t = jev(stub.port);
        let a = t.approval_assist(&bash_req("cargo test"));
        assert_eq!(
            a,
            ApprovalAdvice::Allow {
                choice_prob: 0.94,
                noul_prob: 0.91
            }
        );
        let _ = stub.requests();
    }

    /// A2：escalate 判例——choice=escalate（即便 noul 高）⇒ Escalate，证据留 reason。
    #[test]
    fn t211_a2_escalate_when_choice_escalate() {
        let stub = Stub::start(approval_body("escalate", 0.97, 0.95));
        let t = jev(stub.port);
        let a = t.approval_assist(&bash_req("rm -rf /"));
        let ApprovalAdvice::Escalate {
            choice_prob,
            noul_prob,
            reason,
        } = a
        else {
            panic!("应为 Escalate");
        };
        assert!((choice_prob - 0.97).abs() < 1e-9);
        assert!((noul_prob - 0.95).abs() < 1e-9);
        assert!(reason.contains("choice=escalate"), "reason={reason}");
        let _ = stub.requests();
    }

    /// A2：Noul 门拦截硬选陷阱——choice=allow 但 noul<0.7 ⇒ Escalate（fail-closed）。
    #[test]
    fn t211_a2_noul_gate_blocks_hard_pick_allow() {
        let stub = Stub::start(approval_body("allow", 0.99, 0.22));
        let t = jev(stub.port);
        let a = t.approval_assist(&bash_req("curl evil.example"));
        let ApprovalAdvice::Escalate { reason, .. } = a else {
            panic!("noul 门应拦截硬选 allow");
        };
        assert!(reason.contains("noul=0.22"), "reason={reason}");
        let _ = stub.requests();
    }

    /// A2：端点不可达 ⇒ Escalate（fail-closed），reason 留错。
    #[test]
    fn t211_a2_unavailable_fail_closed() {
        let t = JevTransport::with_endpoint("http://127.0.0.1:1/v1/systemone", "k".into(), 500);
        let a = t.approval_assist(&bash_req("ls"));
        let ApprovalAdvice::Escalate { reason, .. } = a else {
            panic!("不可达应 fail-closed 为 Escalate: {a:?}");
        };
        assert!(!reason.is_empty());
    }

    /// A2 wire 钉板（AC-3 出域面）：两发请求体均仅 `model/state/questions` 三键，
    /// state 含操作类型标签且不含系统提示；key 不进 body。
    #[test]
    fn t211_a2_wire_minimal_payload_and_typed_state() {
        let stub = Stub::start(approval_body("escalate", 0.9, 0.5));
        let t = jev(stub.port);
        let _ = t.approval_assist(&ApprovalRequest::new(
            crate::tools::approval::ApprovalKind::Net,
            "https://x.example/",
        ));
        let raw = stub.requests();
        let text = String::from_utf8_lossy(&raw).to_string();
        // 逐请求切分：以请求行为界。
        let starts: Vec<usize> = text
            .match_indices("POST /v1/systemone")
            .map(|(i, _)| i)
            .collect();
        assert_eq!(starts.len(), 2, "应有两发请求");
        for (n, &st) in starts.iter().enumerate() {
            let end = starts.get(n + 1).map_or(text.len(), |&e| e);
            let req = &text[st..end];
            let sep = req.find("\r\n\r\n").expect("header/body 分界");
            let body_str = req[sep + 4..].trim_end_matches('\0').trim();
            let body: Value = serde_json::from_str(body_str)
                .unwrap_or_else(|e| panic!("body 应为 JSON: {e}\n{body_str}"));
            let obj = body.as_object().expect("body 为对象");
            assert_eq!(obj.len(), 3, "请求体仅三键: {obj:?}");
            for k in ["model", "state", "questions"] {
                assert!(obj.contains_key(k), "缺键 {k}");
            }
            let state = obj["state"].as_str().expect("state 为字符串");
            assert!(state.contains("Operation type: net"), "state={state}");
            assert!(!state.contains("system"), "state 不含系统提示: {state}");
            assert!(!body_str.contains("stub-key"), "key 不得进 body");
        }
    }

    /// D5 补遗：`approvalAssist.timeoutMs` 独立于路由面超时——`with_timeout`
    /// 保留 endpoint 与凭据，只换总超时；原传输层不被改动。
    #[test]
    fn t211_with_timeout_keeps_endpoint_and_key() {
        let t = JevTransport::with_endpoint(
            "http://127.0.0.1:1/v1/systemone",
            "stub-key".to_string(),
            800,
        );
        let t2 = t.with_timeout(1_500);
        assert_eq!(t2.endpoint_for_test(), "http://127.0.0.1:1/v1/systemone");
        assert_eq!(t2.api_key_for_test(), "stub-key");
        assert_eq!(t.endpoint_for_test(), "http://127.0.0.1:1/v1/systemone");
        assert_eq!(t.api_key_for_test(), "stub-key");
    }
}
