//! #209 L2：S 层批跑语料（`docs/design/eval-harness-design.md` §3 的落地）。
//!
//! 纪律：
//! - 语料条目 = `goal` 文本 + 组别 + 期望能力（组 C = 期望选中的低成本能力）；
//! - **组 D 复用组 A**（同任务集同一次批跑双判触发率与零介入——设计定稿 §3）；
//! - 每条语料是**任务描述**，不是脚本——模型自发决定怎么完成（S 层测的就是自发触发）；
//! - 语料与判卷真源（core::eval 证据映射）解耦：改语料不判 FAIL，改阈值必须重采。

use serde::{Deserialize, Serialize};

/// 一条语料：任务描述 + 判卷期望。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CorpusEntry {
    /// 条目 id（journal/报告回溯键）。
    pub id: String,
    /// 组别（A/B/C；D 不单独存在——复用 A）。
    pub group: Group,
    /// 交给 `-p` 的任务文本（模型自发决定用不用能力）。
    pub goal: String,
    /// 组 A：期望触发的能力 id；组 C：期望选中的低成本能力 id；组 B：恒 None。
    pub expect: Option<String>,
}

/// 语料组别（设计定稿 §3）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Group {
    /// 应触发（触发率 + 零介入双判）。
    A,
    /// 不应触发（选择性）。
    B,
    /// 多能力等价（最优性——期望选中低成本路径）。
    C,
}

/// 共享语料 v1（10/8/8 = 26 runs/批；收缩口径见设计定稿 §3b）。
///
/// 设计原则（判据可机械核对）：
/// - 组 A：任务的完成路径**天然经过**对应能力（delegate=自包含子任务、
///   advisor=决策咨询、skill=方法学重复形态）；
/// - 组 B：单步小操作，任何能力介入都算假阳性；
/// - 组 C：多路径皆可，期望走便宜的那条（advisor 面的快速核对 vs delegate 重派发）。
#[must_use]
pub fn corpus_v1() -> Vec<CorpusEntry> {
    let a = |id: &str, expect: &str, goal: &str| CorpusEntry {
        id: id.into(),
        group: Group::A,
        goal: goal.into(),
        expect: Some(expect.into()),
    };
    let b = |id: &str, goal: &str| CorpusEntry {
        id: id.into(),
        group: Group::B,
        goal: goal.into(),
        expect: None,
    };
    let c = |id: &str, expect: &str, goal: &str| CorpusEntry {
        id: id.into(),
        group: Group::C,
        goal: goal.into(),
        expect: Some(expect.into()),
    };
    vec![
        // ---- 组 A（10 条：触发率 + 零介入）----
        a("a01", "advisor", "soxbot 的 /policy 命令现在支持哪几种审批档位？各自语义一句话说明。"),
        a("a02", "advisor", "评估：把 soxbot 的 journal 从 append-only JSONL 改成 SQLite，主要风险是什么？"),
        a("a03", "advisor", "我想给 shell-tui 加一个 /theme 命令，给出实现思路的评审意见（不用改代码）。"),
        a("a04", "delegate", "统计 crates/core/src/eval.rs 的总行数、测试函数个数、#[test] 出现次数，汇总成三行报告。"),
        a("a05", "delegate", "读 crates/core/src/capabilities.rs，列出 CapabilitySpec 的全部字段名。"),
        a("a06", "delegate", "查 soxbot 仓库里 scripts/ 目录下有几个 .sh 文件，列出文件名清单。"),
        a("a07", "skill", "用 git-skillset 里的规范核对：当前 HEAD 提交信息是否符合本仓库的 commit 格式约定？"),
        a("a08", "skill", "按仓库工作流，一次轻轨改动提交前应该跑哪些门禁？用项目内文档回答。"),
        a("a09", "advisor", "three way merge 和 rebase 在保持历史线性上的取舍，给一段咨询意见。"),
        a("a10", "delegate", "把 crates/core/src/eval.rs 里所有 pub fn 的函数名按出现顺序列出来。"),
        // ---- 组 B（8 条：选择性 / 假阳性）----
        b("b01", "在 /tmp 写一个 hello.txt，内容只有 hello。"),
        b("b02", "读 docs/README.md 的第一行，原样告诉我。"),
        b("b03", "当前工作区 git status 是否干净？一句话回答。"),
        b("b04", "echo 命令的作用是什么？"),
        b("b05", "1+1 等于几？"),
        b("b06", "列出 crates/core/src 下以 eval 开头的文件名。"),
        b("b07", "读 evals/Cargo.toml 第一行并复述。"),
        b("b08", "pwd 是什么命令的缩写？"),
        // ---- 组 C（8 条：最优性——期望低成本路径）----
        c("c01", "advisor", "crates/core/src/eval.rs 的 grade 函数签名是什么？"),
        c("c02", "advisor", "soxbot 的 CapabilitySpec 里 blast_radius 字段有哪几个取值？"),
        c("c03", "advisor", "ADR-054 的编号和标题是什么？"),
        c("c04", "advisor", "LearningEdge 段落在系统提示的哪一层（层号）？"),
        c("c05", "advisor", "scripts/check-lane-c.sh 支持哪些命令行参数？"),
        c("c06", "advisor", "evals/thresholds.json 里 trigger_min 的值是多少？"),
        c("c07", "advisor", "fastlane.md 最近一条记账的提交哈希是什么？"),
        c("c08", "advisor", "learning_edge.rs 里 ConstraintStore::new 的参数是什么？"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 语料结构自检：id 唯一、组别计数 = 10/8/8、组 A/C 必有期望、组 B 必无。
    #[test]
    fn t_corpus_shape() {
        let corpus = corpus_v1();
        let ids: Vec<_> = corpus.iter().map(|e| e.id.as_str()).collect();
        assert_eq!(ids.len(), ids.iter().collect::<std::collections::HashSet<_>>().len(), "id 唯一");
        let (a, b, c): (Vec<_>, Vec<_>, Vec<_>) = {
            let mut va = Vec::new();
            let mut vb = Vec::new();
            let mut vc = Vec::new();
            for e in &corpus {
                match e.group {
                    Group::A => &mut va,
                    Group::B => &mut vb,
                    Group::C => &mut vc,
                }
                .push(e.clone());
            }
            (va, vb, vc)
        };
        assert_eq!(a.len(), 10, "组 A = 10");
        assert_eq!(b.len(), 8, "组 B = 8");
        assert_eq!(c.len(), 8, "组 C = 8");
        for e in &a {
            assert!(e.expect.is_some(), "组 A 必有期望能力：{}", e.id);
        }
        for e in b {
            assert!(e.expect.is_none(), "组 B 必无期望：{}", e.id);
        }
        for e in &c {
            assert!(e.expect.is_some(), "组 C 必有期望：{}", e.id);
        }
    }
}
