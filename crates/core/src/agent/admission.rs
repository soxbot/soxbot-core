//! pre-step 准入 waterfall（#201 S4，采纳 DSH 4.3 重 registry 形态）。
//!
//! **语义**（对照 `docs/research/deepseek-harness-agent-loop.md` §2.3 + Issue #201 D6~D9）：
//! 准入先于任何 durable 写入——hook 拒绝 ⇒ **开轮不开步**：零模型调用、零史写入
//!（messages 不追加、bg/steer 注入不执行）、终局 `Failed(reason)` 结算。
//!
//! **决策词汇（D8）**：双词 [`GateDecision`]——`Allow` / `Reject { reason }`。
//! `reason` 投给模型结算文本（模型-visible 必 logged：DSH「失败的模型必须知道自己
//! 被拦及原因」），并派发 [`crate::agent::RunEvent::PreStepRejected`]（ADR-018 不静默）。
//!
//! **注册与生命周期（D9）**：构建期注册——[`crate::agent::AgentLoop::with_pre_step_hooks`]
//! 一次性注入，进入 `run` loop 后**冻结**（无增删 API、无运行期可见性——准入规则在
//! 轮中途变化本身是难调试来源）。Registry 排序一次性完成（`new` 时按 `order`
//! 稳定排序），`pre_step` 遍历时零分配。
//!
//! **执行序（D7）**：显式序数 `order: u32`，小者先执行；**拒绝短路**——首个
//! `Reject` 即停，后续 hook 不再执行（与 DSH waterfall 一致：门禁顺序即语义）。
//!
//! **零配置判据（TC-2）**：空 registry = 直通 = 字节级不变（run loop 仅多一次
//! `hooks.is_empty()` 检查）。

use crate::i18n::Key;

/// 钩子决策（D8 双词：Allow / Reject(Reason)；拒绝短路 + Reason 结算可见）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GateDecision {
    /// 放行（继续下一钩子；全部放行 = 进入请求组装）。
    Allow,
    /// 拒绝本轮（开轮不开步）。`reason` = 结算文本（zh 判据：机器结算面恒 zh）。
    Reject { reason: String },
}

/// pre-step 准入钩子（每轮开始、`RoundStarted` 后、bg/steer 注入前调用）。
///
/// 实现 §（contract §4）：
/// - 实现不得有副作用（准入是**只读判定**——重写批次能力按 D8 决议未采纳，
///   本接口刻意不传 messages 可变引用）；
/// - `order` 注册期固定（D9 冻结）；运行期排序已由 [`PreStepRegistry::new`] 完成。
pub trait PreStepHook: std::fmt::Debug {
    /// 钩子名（journal 留痕 / 调试定位；注册期查重）。
    fn name(&self) -> &str;
    /// 显式序数（D7：小者先执行；注册期稳定排序）。
    fn order(&self) -> u32;
    /// 本轮准入判定。
    fn pre_step(&self) -> GateDecision;
}

/// 拒绝记录（D6 命名形态的价值兑现：留痕可定位**是哪道门禁**拦的）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rejection {
    /// 拦截钩子名（journal / 事件载荷 / 结算文本共用）。
    pub hook: String,
    /// 钩子给出的原始原因（未渲染）。
    pub reason: String,
}

impl Rejection {
    /// 结算文本（D8：Reason 投给模型——机器结算面恒 zh）。
    #[must_use]
    pub fn text(&self) -> String {
        rejection_note(&self.hook, &self.reason)
    }
}

/// 内置零配置直通钩子（TC-2 判据的实现侧锚点——空 registry 即直通，本类型
/// 供显式装配与测试引用；生产默认不需要注入任何钩子）。
#[derive(Debug, Default, Clone, Copy)]
pub struct PassthroughHook;

impl PreStepHook for PassthroughHook {
    fn name(&self) -> &str {
        "passthrough"
    }
    fn order(&self) -> u32 {
        u32::MAX
    }
    fn pre_step(&self) -> GateDecision {
        GateDecision::Allow
    }
}

/// pre-step waterfall registry（D6 重形态：命名 + 序数 + 拒绝短路 + 构建期冻结）。
///
/// 排序在 `new` 一次性完成（稳定排序——同 `order` 保注册序，判定可预测）；
/// 进入 run loop 后不可增删（D9 冻结；无 mutation API——类型层面钉死）。
#[derive(Debug, Default)]
pub struct PreStepRegistry {
    hooks: Vec<Box<dyn PreStepHook>>,
}

impl PreStepRegistry {
    /// 构建期组装：按 `order` 稳定排序（同序保注册序）；同名钩子拒绝（重复注册 =
    /// 装配错误，fail-loud 而非静默覆盖）。
    ///
    /// # Panics
    /// 同名钩子重复（装配期缺陷应尽早暴露，不在每轮静默吞掉）。
    pub fn new(mut hooks: Vec<Box<dyn PreStepHook>>) -> Self {
        hooks.sort_by_key(|h| h.order());
        let mut seen = std::collections::BTreeSet::new();
        for h in &hooks {
            assert!(
                seen.insert(h.name().to_string()),
                "pre-step 钩子重名：{}（装配期缺陷，fail-loud）",
                h.name()
            );
        }
        Self { hooks }
    }

    /// 空 registry（生产默认 = 直通 = 字节级不变）。
    pub fn empty() -> Self {
        Self { hooks: Vec::new() }
    }

    /// 是否无钩子（run loop 直通判断；TC-2 判据）。
    pub fn is_empty(&self) -> bool {
        self.hooks.is_empty()
    }

    /// 执行 waterfall（D7：序数序 + 首个 Reject 短路）。
    ///
    /// 返回 `Some(rejection)` = 被拒（含拦截钩子名 + 原始原因）；`None` = 全部放行。
    /// 空 registry 直通（零分配零遍历）。
    pub fn run(&self) -> Option<Rejection> {
        for hook in &self.hooks {
            if let GateDecision::Reject { reason } = hook.pre_step() {
                return Some(Rejection {
                    hook: hook.name().to_string(),
                    reason,
                });
            }
        }
        None
    }

    /// 已注册钩子名清单（journal `prestep.rejected` 留痕用：记录是哪个钩子拦的）。
    pub fn hook_names(&self) -> Vec<&str> {
        self.hooks.iter().map(|h| h.name()).collect()
    }
}

/// 拒绝结算文本（D8：Reason 投给模型——模型-visible 结算面恒 zh，同
/// `AgToolLoopGuard` 判例；载荷 = 钩子名 + 原因）。
pub fn rejection_note(hook: &str, reason: &str) -> String {
    Key::AgPreStepRejected.render(crate::i18n::Lang::Zh, &[hook, reason])
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 测试钩子：固定判定 + 可控 order/name。
    #[derive(Debug)]
    struct Stub {
        name: String,
        order: u32,
        decision: GateDecision,
    }
    impl PreStepHook for Stub {
        fn name(&self) -> &str {
            &self.name
        }
        fn order(&self) -> u32 {
            self.order
        }
        fn pre_step(&self) -> GateDecision {
            self.decision.clone()
        }
    }
    fn allow(name: &str, order: u32) -> Stub {
        Stub {
            name: name.into(),
            order,
            decision: GateDecision::Allow,
        }
    }
    fn reject(name: &str, order: u32) -> Stub {
        Stub {
            name: name.into(),
            order,
            decision: GateDecision::Reject {
                reason: format!("{name} 拦截"),
            },
        }
    }

    /// TC-4a：执行序 = 序数序（小者先），拒绝短路（首个 Reject 后不再执行后续）。
    #[test]
    fn order_ascending_and_short_circuit() {
        // 被执行的钩子记名（观测短路）。
        struct Recorder {
            order: u32,
            decision: GateDecision,
            log: std::sync::Arc<std::sync::Mutex<Vec<&'static str>>>,
            tag: &'static str,
        }
        impl std::fmt::Debug for Recorder {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.debug_struct("Recorder").finish()
            }
        }
        impl PreStepHook for Recorder {
            fn name(&self) -> &str {
                self.tag
            }
            fn order(&self) -> u32 {
                self.order
            }
            fn pre_step(&self) -> GateDecision {
                self.log.lock().expect("log").push(self.tag);
                self.decision.clone()
            }
        }
        let log = std::sync::Arc::new(std::sync::Mutex::new(Vec::new()));
        let reg = PreStepRegistry::new(vec![
            Box::new(Recorder {
                order: 100,
                decision: GateDecision::Allow,
                log: log.clone(),
                tag: "late-allow",
            }),
            Box::new(Recorder {
                order: 10,
                decision: GateDecision::Reject {
                    reason: "先拦".into(),
                },
                log: log.clone(),
                tag: "early-reject",
            }),
            Box::new(Recorder {
                order: 200,
                decision: GateDecision::Allow,
                log: log.clone(),
                tag: "never",
            }),
        ]);
        let d = reg.run().expect("应拒");
        assert_eq!(d.hook, "early-reject", "返回首个 Reject 的钩子名");
        assert_eq!(d.reason, "先拦");
        assert_eq!(
            *log.lock().expect("log"),
            vec!["early-reject"],
            "order=10 先执行且短路：order=100/200 未执行"
        );
    }

    /// TC-4b：空 registry = 直通（None）。
    #[test]
    fn empty_registry_passes_through() {
        assert!(PreStepRegistry::empty().run().is_none());
        assert!(PreStepRegistry::empty().is_empty());
    }

    /// TC-4c：同名钩子注册 fail-loud（装配期缺陷早暴露）。
    #[test]
    #[should_panic(expected = "pre-step 钩子重名")]
    fn duplicate_name_panics() {
        let _ = PreStepRegistry::new(vec![Box::new(allow("dup", 1)), Box::new(allow("dup", 2))]);
    }

    /// TC-4d：PassthroughHook 判定恒 Allow。
    #[test]
    fn passthrough_allows() {
        let reg = PreStepRegistry::new(vec![Box::new(PassthroughHook)]);
        assert_eq!(reg.run(), None);
    }

    /// TC-4e：rejection_note 取词恒 zh（结算面判据）。
    #[test]
    fn rejection_note_is_zh() {
        let note = rejection_note("plan-gate", "只读模式下禁写");
        assert!(note.contains("plan-gate"));
        assert!(note.contains("只读模式下禁写"));
    }

    /// `hook_names` 按执行序（序数升序）列出全部钩子名；空注册表 ⇒ 空。
    /// 同时覆盖 `PassthroughHook::order`（默认 `u32::MAX`，排最后）。
    #[test]
    fn hook_names_reflect_order_including_passthrough() {
        let reg = PreStepRegistry::new(vec![
            Box::new(allow("b", 20)),
            Box::new(allow("a", 10)),
            Box::new(PassthroughHook),
        ]);
        assert_eq!(reg.hook_names(), vec!["a", "b", "passthrough"]);

        let empty = PreStepRegistry::empty();
        assert!(empty.is_empty());
        assert!(empty.hook_names().is_empty());
    }
}
