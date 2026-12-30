//! 检查分级（agent-autonomy-loop S3；plan Q12=A / Q13=A）。
//!
//! 三档语义（与双轨纪律同构，零新概念）：
//! - **L0**（每迭代）：受影响面的**便宜集**，机械选择——沿用
//!   `scripts/classify-change.sh` 的「路径 ⇒ 门禁」映射范式，但只保留单次
//!   迭代可承受的门禁（见 [`L0_CHEAP_GATES`]）。
//! - **L1**（收口）：全量门禁（`scripts/gate.sh all` 的 11 项，见 [`L1_ALL_GATES`]）。
//! - **L2**（发布）：发布门——本模块只登记档位，执行归 `scripts/release-gate.sh`。
//!
//! **L0 成本上限**（Q13）：L0 超时/超预算视为**门禁故障**，不是「通过」：
//! 结果记为 [`CheckOutcome::Degraded`] 并在 [`CheckLedger`] 留欠账，收口（L1）
//! 必须补跑。静默跳过 = 违反 R3（禁止为收口而弱化门禁）。
//!
//! **与 classify-change.sh 的关系**：该脚本是 bash，本模块无法 import，故在
//! Rust 侧复刻其 `gates_for_path` 映射；`l0_mapping_matches_classify_paradigm`
//! 测试以固定样例锚定两边一致。脚本侧规则变更时**必须**同步本模块并更新该测试。

use std::collections::BTreeSet;

/// L0 便宜集：`unit`（正确性底线）+ `i18n`（裸中文棘轮——同根因两次失守的
/// 结构性缺口，见 gate.sh 对 3d188722 / 08c87fd1 的事故注记）。
/// `coverage` 需 llvm-cov 全量插桩，不便宜，留 L1。
pub const L0_CHEAP_GATES: &[&str] = &["i18n", "unit"];

/// L1 全量集：与 `scripts/gate.sh` 的 `GATES_ALL` 同源（顺序即 gate.sh 的
/// `GATE_ORDER`）。`EXPECTED_GATE_COUNT=11` 由 `l1_matches_gate_sh_all` 锚定。
pub const L1_ALL_GATES: &[&str] = &[
    "unit",
    "coverage",
    "conformance",
    "smoke",
    "perf",
    "e2e",
    "ci-check",
    "standard",
    "locale-robust",
    "mapping",
    "i18n",
];

/// 检查档位。
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckLevel {
    /// 每迭代：受影响面便宜集。
    L0,
    /// 收口：全量门禁。
    L1,
    /// 发布：发布门（本模块只登记档位）。
    L2,
}

impl CheckLevel {
    /// 档位名（记账/日志用）。
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::L0 => "L0",
            Self::L1 => "L1",
            Self::L2 => "L2",
        }
    }
}

/// 一次检查的结论。`Degraded` 与 `Failed` **都不是**通过。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CheckOutcome {
    /// 全部所选门禁通过。
    Passed,
    /// L0 超成本上限：本次**未完成**检查，欠账已登记，收口必须补跑。
    Degraded {
        /// 超限原因（超时 / 超预算），记账可见。
        reason: String,
    },
    /// 门禁执行失败。
    Failed {
        /// 失败门禁名。
        gate: &'static str,
    },
}

/// 单条 L0 欠账（降级记录）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckDebt {
    /// 发生降级的迭代序号（由调用方编号）。
    pub iteration: u64,
    /// 降级原因。
    pub reason: String,
    /// 降级时**应跑而未跑完**的门禁集合（收口补跑的对照清单）。
    pub owed_gates: BTreeSet<&'static str>,
}

/// L0 欠账台账：回答「到收口时有没有没跑完的检查」。
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct CheckLedger {
    debts: Vec<CheckDebt>,
}

impl CheckLedger {
    /// 新建空台账。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 登记一条降级欠账。
    pub fn record_debt(&mut self, debt: CheckDebt) {
        self.debts.push(debt);
    }

    /// 全部欠账（按登记顺序）。
    #[must_use]
    pub fn debts(&self) -> &[CheckDebt] {
        &self.debts
    }

    /// 是否无欠账（收口放行的前置条件之一）。
    #[must_use]
    pub fn is_clear(&self) -> bool {
        self.debts.is_empty()
    }

    /// 收口必须补跑的门禁并集（所有欠账的 `owed_gates` 合并）。
    #[must_use]
    pub fn owed_gates(&self) -> BTreeSet<&'static str> {
        self.debts
            .iter()
            .flat_map(|d| d.owed_gates.iter().copied())
            .collect()
    }
}

/// 单个路径 ⇒ L0 门禁集合。复刻 `scripts/classify-change.sh` 的 `gates_for_path`
/// 对 `crates/*` / `tests/*` / `Cargo.toml` 的测试面规则，再按
/// [`L0_CHEAP_GATES`] 过滤——**非 crate 源码的改动在 L0 不触发门禁**（纯文档
/// 改动 L0 为空集，与 classify 的「纯文档 ⇒ gates=none」一致）。
///
/// **与 classify 的对应（业主 2026-12 改口径）**：classify 对 `crates/*` /
/// `tests/*` / `Cargo.toml` 现在给 `scoped`（`scripts/test-scoped.sh`，开发期只跑
/// 改动文件 / 模块的测试），不再给全量 `unit coverage`。本模块的 `unit` 是同一
/// 「测试面」在 L0 便宜集里的名字，语义 = 局部测试（与 `scoped` 对齐）；全量
/// `cargo test --workspace` 与 `coverage` 留给专用测试机与发布门，不在 L0。
#[must_use]
pub fn l0_gates_for_path(path: &str) -> BTreeSet<&'static str> {
    let hits_unit_coverage_i18n = matches!(path, p if p.starts_with("crates/")
        || p.starts_with("proto/")
        || p.starts_with("tests/")
        || p == "Cargo.toml"
        || p == "Cargo.lock");
    let hits_i18n = path.starts_with("crates/");
    let mut out = BTreeSet::new();
    for g in L0_CHEAP_GATES {
        let hit = match *g {
            "unit" | "coverage" => hits_unit_coverage_i18n,
            "i18n" => hits_i18n,
            _ => false,
        };
        if hit {
            out.insert(*g);
        }
    }
    out
}

/// 一组改动路径 ⇒ L0 门禁并集。空列表 ⇒ 空集（无改动不跑门禁）。
#[must_use]
pub fn l0_gates_for_paths<'a, I>(paths: I) -> BTreeSet<&'static str>
where
    I: IntoIterator<Item = &'a str>,
{
    paths.into_iter().flat_map(l0_gates_for_path).collect()
}

/// L0 成本上限判定：给定实际耗时与预算，决定本次 L0 的结论。
///
/// 超限 ⇒ [`CheckOutcome::Degraded`]（**不是**通过）；未超限 ⇒ [`CheckOutcome::Passed`]。
/// 预算为零表示「无预算即必超限」——不允许用零预算绕过检查。
#[must_use]
pub fn l0_outcome_within_budget(elapsed_ms: u128, budget_ms: u128) -> CheckOutcome {
    if budget_ms == 0 || elapsed_ms > budget_ms {
        CheckOutcome::Degraded {
            reason: format!("L0 elapsed {elapsed_ms}ms exceeds budget {budget_ms}ms"),
        }
    } else {
        CheckOutcome::Passed
    }
}

/// 把一次 L0 结论落账：`Degraded` 登记欠账（ owed = 本次应跑门禁），
/// `Passed` / `Failed` 不登记（`Failed` 由调用方按失败处理，不是欠账）。
pub fn settle_l0(
    ledger: &mut CheckLedger,
    iteration: u64,
    outcome: &CheckOutcome,
    gates: &BTreeSet<&'static str>,
) {
    if let CheckOutcome::Degraded { reason } = outcome {
        ledger.record_debt(CheckDebt {
            iteration,
            reason: reason.clone(),
            owed_gates: gates.clone(),
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // ── 分级选择 ────────────────────────────────────────────────────────────

    /// TC-S3-1：crate 源码改动 ⇒ L0 = unit + i18n（coverage 不进便宜集）。
    #[test]
    fn l0_crate_source_selects_unit_and_i18n() {
        let gates = l0_gates_for_path("crates/core/src/agent/run.rs");
        assert_eq!(gates, BTreeSet::from(["i18n", "unit"]));
    }

    /// TC-S3-2：tests/ 改动 ⇒ 只有 unit（无 crate 源码 ⇒ 无 i18n）——与
    /// classify-change.sh「tests/* ⇒ unit coverage，不带 i18n」一致。
    #[test]
    fn l0_tests_dir_selects_unit_only() {
        let gates = l0_gates_for_path("tests/e2e/foo.rs");
        assert_eq!(gates, BTreeSet::from(["unit"]));
    }

    /// TC-S3-3：纯文档 / 脚本改动 ⇒ L0 空集（便宜集不含 scripts 面门禁）。
    #[test]
    fn l0_docs_and_scripts_select_nothing() {
        assert!(l0_gates_for_path("docs/tasks/fastlane.md").is_empty());
        assert!(l0_gates_for_path("scripts/gate.sh").is_empty());
        assert!(l0_gates_for_path("AGENTS.md").is_empty());
    }

    /// TC-S3-4：多路径取并集；空列表 ⇒ 空集。
    #[test]
    fn l0_paths_union_and_empty() {
        let both = l0_gates_for_paths(["crates/core/src/lib.rs", "tests/e2e/x.rs"]);
        assert_eq!(both, BTreeSet::from(["i18n", "unit"]));
        let docs_only = l0_gates_for_paths(["docs/a.md", "docs/b.md"]);
        assert!(docs_only.is_empty());
        let none = l0_gates_for_paths(std::iter::empty());
        assert!(none.is_empty());
    }

    /// 对照锚点：L0 映射与 classify-change.sh 范式一致——classify 对 `crates/*`
    /// 给 `scoped i18n`（局部测试 + 裸中文棘轮），L0 是其子集（`unit` 即局部测试面
    /// + `i18n`）；对 `tests/*` 给 `scoped`，L0 = 仅 `unit`。全量 `coverage` 不在 L0。
    /// 脚本侧规则变了必须同步这里（见模块文档）。
    #[test]
    fn l0_mapping_matches_classify_paradigm() {
        assert_eq!(
            L0_CHEAP_GATES,
            &["i18n", "unit"],
            "便宜集变更需同步本锚点与模块文档"
        );
        for p in ["crates/a.rs", "tests/a.rs", "proto/a.proto", "Cargo.toml"] {
            let l0 = l0_gates_for_path(p);
            assert!(l0.contains("unit"), "{p}: classify 给 scoped（测试面），L0 必含");
            assert!(!l0.contains("coverage"), "{p}: coverage 不在便宜集");
        }
        // classify 只对 crates/* 给 i18n；L0 同款。
        assert!(l0_gates_for_path("crates/a.rs").contains("i18n"));
        assert!(!l0_gates_for_path("tests/a.rs").contains("i18n"));
    }

    /// TC-S3-5：L1 全量集与 gate.sh `GATES_ALL` 同源（11 项，顺序即 GATE_ORDER）。
    #[test]
    fn l1_matches_gate_sh_all() {
        assert_eq!(L1_ALL_GATES.len(), 11, "gate.sh EXPECTED_GATE_COUNT=11");
        assert_eq!(
            L1_ALL_GATES,
            &[
                "unit",
                "coverage",
                "conformance",
                "smoke",
                "perf",
                "e2e",
                "ci-check",
                "standard",
                "locale-robust",
                "mapping",
                "i18n",
            ]
        );
        // 便宜集是全量集的子集（否则 L0 会跑 L1 都不跑的门禁）。
        for g in L0_CHEAP_GATES {
            assert!(L1_ALL_GATES.contains(g), "{g} 应在 L1 全量集");
        }
    }

    /// 档位序：L0 < L1 < L2（可比较，供「至少跑到哪一档」判定）。
    #[test]
    fn check_level_ordering() {
        assert!(CheckLevel::L0 < CheckLevel::L1 && CheckLevel::L1 < CheckLevel::L2);
        assert_eq!(CheckLevel::L0.name(), "L0");
        assert_eq!(CheckLevel::L2.name(), "L2");
    }

    // ── L0 超限降级路径 ─────────────────────────────────────────────────────

    /// TC-S3-6：预算内 ⇒ Passed。
    #[test]
    fn l0_within_budget_passes() {
        assert_eq!(l0_outcome_within_budget(100, 500), CheckOutcome::Passed);
        assert_eq!(l0_outcome_within_budget(500, 500), CheckOutcome::Passed);
    }

    /// TC-S3-7：超预算 ⇒ Degraded（不是 Passed，也不是静默）；原因含实测与预算。
    #[test]
    fn l0_over_budget_degrades() {
        let out = l0_outcome_within_budget(501, 500);
        assert!(matches!(out, CheckOutcome::Degraded { .. }), "超限必须降级");
        let CheckOutcome::Degraded { reason } = out else {
            unreachable!()
        };
        assert!(reason.contains("501") && reason.contains("500"), "{reason}");
    }

    /// TC-S3-8：零预算 = 必超限（不允许用零预算绕过检查）。
    #[test]
    fn l0_zero_budget_always_degrades() {
        assert!(matches!(
            l0_outcome_within_budget(0, 0),
            CheckOutcome::Degraded { .. }
        ));
    }

    /// TC-S3-9：降级落账——欠账记迭代号、原因、应跑门禁；收口补跑集 = 并集。
    #[test]
    fn ledger_records_debts_and_unions_owed_gates() {
        let mut ledger = CheckLedger::new();
        assert!(ledger.is_clear());
        let g1 = BTreeSet::from(["i18n", "unit"]);
        settle_l0(
            &mut ledger,
            1,
            &CheckOutcome::Degraded {
                reason: "timeout".into(),
            },
            &g1,
        );
        let g2 = BTreeSet::from(["unit"]);
        settle_l0(
            &mut ledger,
            2,
            &CheckOutcome::Degraded {
                reason: "over token budget".into(),
            },
            &g2,
        );
        assert!(!ledger.is_clear());
        assert_eq!(ledger.debts().len(), 2);
        assert_eq!(ledger.debts()[0].iteration, 1);
        assert_eq!(ledger.debts()[1].reason, "over token budget");
        assert_eq!(ledger.owed_gates(), BTreeSet::from(["i18n", "unit"]));
    }

    /// TC-S3-10：Passed / Failed 不产生欠账（Failed 是失败，由调用方处理；
    /// 只有「没跑完」才是欠账）。
    #[test]
    fn ledger_ignores_passed_and_failed() {
        let mut ledger = CheckLedger::new();
        let g = BTreeSet::from(["unit"]);
        settle_l0(&mut ledger, 1, &CheckOutcome::Passed, &g);
        settle_l0(&mut ledger, 2, &CheckOutcome::Failed { gate: "unit" }, &g);
        assert!(ledger.is_clear());
        assert!(ledger.owed_gates().is_empty());
    }

    /// 端到端：两次迭代，第二次超限 ⇒ 台账有一笔欠账，收口补跑集 = 第二次
    /// 应跑的门禁。这是 S6 `/loop` 收口前要查的形状。
    #[test]
    fn end_to_end_second_iteration_degrades() {
        let mut ledger = CheckLedger::new();
        let gates = l0_gates_for_paths(["crates/core/src/agent/run.rs"]);
        let it1 = l0_outcome_within_budget(200, 1000);
        settle_l0(&mut ledger, 1, &it1, &gates);
        assert!(ledger.is_clear());
        let it2 = l0_outcome_within_budget(1500, 1000);
        settle_l0(&mut ledger, 2, &it2, &gates);
        assert!(!ledger.is_clear());
        assert_eq!(ledger.owed_gates(), gates);
    }
}
