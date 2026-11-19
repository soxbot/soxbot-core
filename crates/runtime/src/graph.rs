//! Run 图结构与非法图校验（#100-T2，Issue #100 §2.1/§4.4/AC-8）。
//!
//! **双结构语义**（F11.6 预留的 M1b 落位）：
//! * **聚合树**（`parent_id`/`child_ids`）——子结果回填父上下文的包含关系；单父（≤1），互为反向边。
//! * **执行 DAG**（`edges`）——拓扑执行序；节点可有多个执行前驱（菱形重汇聚）。
//!   两结构**独立校验**：树互证一致 + 树无环（父链可终止于根）；DAG 端点存在 + 无自环 + Kahn 无环。
//!
//! **fail-closed 口径**：构造即校验，任一非法类命中即拒绝，错误信息含违规元素定位；
//! **不存在"带病图"**（无第二构造路径）。
//!
//! **落位说明**：runtime 已依赖 protocol ⇒ 直接以 `v1::Node`/`v1::Edge` 为模型
//! （protocol 为叶子不可反向依赖；core 无内部依赖亦不可承载）——F11.6 预留结构的
//! M1b 落位，无需迁移。
//!
//! **校验范围登记**（Issue §4.5 接受面）：重复 id / 空 id / 自引用（边自环 + 父指自身）/
//! 悬空 edge 端点 / 悬空 parent_id·child_ids / 树互证不一致 / 树环（父链）+ DAG 环（Kahn）。
//! 重复 edge 不在 AC-8 类内（对执行序无影响，容忍）；多根（森林）合法（调度器按根集驱动）。

use soxbot_protocol::v1;
use std::collections::{HashMap, HashSet, VecDeque};
use std::fmt;

/// 非法图错误（闭合枚举，无第三态；信息含违规元素定位）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GraphError {
    /// 节点 id 为空串（寻址不可判定 ⇒ fail-closed）。
    EmptyNodeId,
    /// 重复 node_id。
    DuplicateNode { node_id: String },
    /// 自引用：边自环（`from == to`）或 `parent_id` 指向自身。
    SelfReference { node_id: String },
    /// 悬空 edge：任一端点引用不存在的节点。
    DanglingEdge { from: String, to: String },
    /// 悬空邻接：`parent_id` / `child_ids` 引用不存在的节点。
    DanglingAdjacency {
        node_id: String,
        field: &'static str,
        target: String,
    },
    /// 邻接三方不一致：声明 `child_ids` ≠ 边导出子集 ≠ 按 `parent_id` 反推子集。
    ChildListMismatch { node_id: String },
    /// 环（Kahn 判定后剩余节点集；顺序 = 声明序）。
    Cycle { node_ids: Vec<String> },
}

impl fmt::Display for GraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // T5-E：文案走 [`soxbot_core::i18n::Key`]（`RtGraph*`），固定 zh（内部不变量诊断面）。
        use soxbot_core::i18n::Key;
        let z = |k: Key, a: &[&str]| crate::error::doc_fixed_zh(k, a);
        match self {
            Self::EmptyNodeId => write!(f, "{}", z(Key::RtGraphEmptyNodeId, &[])),
            Self::DuplicateNode { node_id } => {
                write!(
                    f,
                    "{}",
                    z(Key::RtGraphDupNodeId, &[&format!("{node_id:?}")])
                )
            }
            Self::SelfReference { node_id } => {
                write!(f, "{}", z(Key::RtGraphSelfRef, &[&format!("{node_id:?}")]))
            }
            Self::DanglingEdge { from, to } => write!(
                f,
                "{}",
                z(
                    Key::RtGraphDanglingEdge,
                    &[&format!("{from:?}"), &format!("{to:?}")]
                )
            ),
            Self::DanglingAdjacency {
                node_id,
                field,
                target,
            } => write!(
                f,
                "{}",
                z(
                    Key::RtGraphMissingRef,
                    &[&format!("{node_id:?}"), field, &format!("{target:?}")]
                )
            ),
            Self::ChildListMismatch { node_id } => write!(
                f,
                "{}",
                z(Key::RtGraphTriInconsistent, &[&format!("{node_id:?}")])
            ),
            Self::Cycle { node_ids } => {
                write!(f, "{}", z(Key::RtGraphCycle, &[&format!("{node_ids:?}")]))
            }
        }
    }
}

impl std::error::Error for GraphError {}

/// 已校验的 Run 图（构造即合法；邻接索引就绪，供 T3 拓扑驱动直接消费）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunGraph {
    nodes: Vec<v1::Node>,
    edges: Vec<v1::Edge>,
    index: HashMap<String, usize>,
    /// 边导出直接子节点（保持声明 `child_ids` 顺序）。
    children: HashMap<String, Vec<String>>,
    parents: HashMap<String, String>,
    roots: Vec<String>,
    in_degree: HashMap<String, usize>,
}

impl RunGraph {
    /// 从 F11.6 预留结构构造并校验（fail-closed）。
    ///
    /// # Errors
    /// 任一非法类命中即返回 [`GraphError`]（见模块级校验范围登记）。
    pub fn build(nodes: &[v1::Node], edges: &[v1::Edge]) -> Result<Self, GraphError> {
        // ① 逐节点：id 非空 + 唯一 + 父非自身。
        let mut index: HashMap<String, usize> = HashMap::new();
        for (i, node) in nodes.iter().enumerate() {
            if node.id.is_empty() {
                return Err(GraphError::EmptyNodeId);
            }
            if index.contains_key(&node.id) {
                return Err(GraphError::DuplicateNode {
                    node_id: node.id.clone(),
                });
            }
            if node.parent_id == node.id {
                return Err(GraphError::SelfReference {
                    node_id: node.id.clone(),
                });
            }
            index.insert(node.id.clone(), i);
        }
        // ② 边：端点存在 + 非自环（空端点按悬空报）。
        for edge in edges {
            if edge.from == edge.to {
                return Err(GraphError::SelfReference {
                    node_id: edge.from.clone(),
                });
            }
            let from_ok = !edge.from.is_empty() && index.contains_key(&edge.from);
            let to_ok = !edge.to.is_empty() && index.contains_key(&edge.to);
            if !from_ok || !to_ok {
                return Err(GraphError::DanglingEdge {
                    from: edge.from.clone(),
                    to: edge.to.clone(),
                });
            }
        }
        // ③ 邻接悬空：parent_id / child_ids 目标存在（树结构）。
        for node in nodes {
            if !node.parent_id.is_empty() && !index.contains_key(&node.parent_id) {
                return Err(GraphError::DanglingAdjacency {
                    node_id: node.id.clone(),
                    field: "parent_id",
                    target: node.parent_id.clone(),
                });
            }
            for child in &node.child_ids {
                if !index.contains_key(child) {
                    return Err(GraphError::DanglingAdjacency {
                        node_id: node.id.clone(),
                        field: "child_ids",
                        target: child.clone(),
                    });
                }
            }
        }
        // ④ 树互证（双向）：c ∈ N.child_ids ⇔ c.parent_id == N.id。
        //    违例归属声明方：声明了但子不回指 ⇒ mismatch{N}；子回指但未声明 ⇒ mismatch{子.parent}。
        for node in nodes {
            let declared: HashSet<&str> = node.child_ids.iter().map(String::as_str).collect();
            let back_pointing: HashSet<&str> = nodes
                .iter()
                .filter(|m| m.parent_id == node.id)
                .map(|m| m.id.as_str())
                .collect();
            if declared != back_pointing {
                return Err(GraphError::ChildListMismatch {
                    node_id: node.id.clone(),
                });
            }
        }
        // ④b 树无环：沿 parent 链必须终止于根（parent_id 单父语义下的环在此拦截；
        //      防御深度上限 = 节点数，超过即环）。
        for node in nodes {
            let mut cur = node.parent_id.as_str();
            let mut hops = 0usize;
            while !cur.is_empty() {
                hops += 1;
                if hops > nodes.len() {
                    return Err(GraphError::Cycle {
                        node_ids: vec![node.id.clone()],
                    });
                }
                cur = nodes
                    .iter()
                    .find(|m| m.id == cur)
                    .map(|m| m.parent_id.as_str())
                    .unwrap_or("");
            }
        }
        // ⑤ Kahn 环判定 + 索引装配（全部静态检查通过后才建，"无第二构造路径"）。
        let mut in_degree: HashMap<String, usize> =
            nodes.iter().map(|n| (n.id.clone(), 0)).collect();
        for edge in edges {
            match in_degree.get_mut(&edge.to) {
                // ② 已校验端点存在；此臂不可达，仍 fail-closed（不入 panic 路径）。
                Some(d) => *d += 1,
                None => {
                    return Err(GraphError::DanglingEdge {
                        from: edge.from.clone(),
                        to: edge.to.clone(),
                    });
                }
            }
        }
        let mut work = in_degree.clone(); // Kahn 工作副本（存储保留初始入度）
        let mut ready: VecDeque<&str> = nodes
            .iter()
            .filter(|n| work[&n.id] == 0)
            .map(|n| n.id.as_str())
            .collect();
        let mut seen: usize = 0;
        while let Some(id) = ready.pop_front() {
            seen += 1;
            for edge in edges.iter().filter(|e| e.from == id) {
                match work.get_mut(&edge.to) {
                    // 同上：fail-closed 对待不可达。
                    Some(d) => {
                        *d -= 1;
                        if *d == 0 {
                            ready.push_back(&edge.to);
                        }
                    }
                    None => {
                        return Err(GraphError::DanglingEdge {
                            from: edge.from.clone(),
                            to: edge.to.clone(),
                        });
                    }
                }
            }
        }
        if seen < nodes.len() {
            let remaining: Vec<String> = nodes
                .iter()
                .filter(|n| work[&n.id] > 0)
                .map(|n| n.id.clone())
                .collect();
            return Err(GraphError::Cycle {
                node_ids: remaining,
            });
        }
        // ⑥ 邻接索引（children 保持声明序；roots 保持声明序）。
        let mut children: HashMap<String, Vec<String>> = HashMap::new();
        let mut parents: HashMap<String, String> = HashMap::new();
        let mut roots: Vec<String> = Vec::new();
        for node in nodes {
            children.insert(node.id.clone(), node.child_ids.clone());
            if node.parent_id.is_empty() {
                roots.push(node.id.clone());
            } else {
                parents.insert(node.id.clone(), node.parent_id.clone());
            }
        }
        Ok(Self {
            nodes: nodes.to_vec(),
            edges: edges.to_vec(),
            index,
            children,
            parents,
            roots,
            in_degree,
        })
    }

    /// 全部节点（声明序）。
    #[must_use]
    pub fn nodes(&self) -> &[v1::Node] {
        &self.nodes
    }

    /// 按 id 取节点。
    #[must_use]
    pub fn node(&self, id: &str) -> Option<&v1::Node> {
        self.index.get(id).map(|&i| &self.nodes[i])
    }

    /// 直接子节点（声明序；无子 = 空切片）。
    #[must_use]
    pub fn children(&self, id: &str) -> &[String] {
        self.children.get(id).map(Vec::as_slice).unwrap_or(&[])
    }

    /// 父节点 id（根返回 None）。
    #[must_use]
    pub fn parent(&self, id: &str) -> Option<&str> {
        self.parents.get(id).map(String::as_str)
    }

    /// 根集（声明序）。
    #[must_use]
    pub fn roots(&self) -> &[String] {
        &self.roots
    }

    /// 入度（调度器初始就绪判定）。
    #[must_use]
    pub fn in_degree(&self, id: &str) -> usize {
        self.in_degree.get(id).copied().unwrap_or(0)
    }

    /// 边导出直接后继（DAG 调度传播面；声明序去重——与树 `children` 解耦）。
    #[must_use]
    pub fn successors(&self, id: &str) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for e in self.edges_iter() {
            if e.from == id && !out.contains(&e.to) {
                out.push(e.to.clone());
            }
        }
        out
    }

    /// 边迭代（build 时快照的声明序）。
    fn edges_iter(&self) -> impl Iterator<Item = &v1::Edge> {
        self.edges.iter()
    }

    /// 节点数。
    #[must_use]
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// 空图判定（M1b 多节点语义下仅测试构造可达）。
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }
}

/// 编排模式桥接校验（#100 AC-2/D-2）：`None` = M1a 单节点默认放行；
/// `Some(o)` 的 `mode` 必须在值域内（协议侧 fail-closed）。
///
/// **T5-G**：错误结构化（[`soxbot_protocol::OrchestrationModeError`]）——
/// 本函数负责渲染（runtime 边；zh 面走 `core::i18n` catalog，恒 zh 不随 locale 漂移）。
///
/// # Errors
/// 值域外返回含合法值域说明的错误文本（不得静默降级）。
pub fn validate_orchestration(orch: Option<&v1::Orchestration>) -> Result<(), String> {
    match orch {
        None => Ok(()),
        Some(o) => soxbot_protocol::parse_orchestration_mode(&o.mode).map_err(|e| {
            let quoted = format!("{:?}", e.mode);
            soxbot_core::i18n::Key::OrchestrationModeInvalid
                .render(soxbot_core::i18n::Lang::Zh, &[quoted.as_str()])
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn node(id: &str, parent: &str, children: &[&str]) -> v1::Node {
        v1::Node {
            id: id.into(),
            parent_id: parent.into(),
            child_ids: children.iter().map(|s| (*s).into()).collect(),
            kind: v1::NodeKind::Run as i32,
            goal: String::new(),
        }
    }

    fn edge(from: &str, to: &str) -> v1::Edge {
        v1::Edge {
            from: from.into(),
            to: to.into(),
        }
    }

    /// TC-B8-1 合法对照：三节点链 + 菱形（T3 调度 fixture 同源）。
    #[test]
    fn tc_b8_1_valid_chain_and_diamond() {
        // 链：a → b → c（根 a）。
        let chain = RunGraph::build(
            &[
                node("a", "", &["b"]),
                node("b", "a", &["c"]),
                node("c", "b", &[]),
            ],
            &[edge("a", "b"), edge("b", "c")],
        )
        .expect("链式合法");
        assert_eq!(chain.roots(), ["a"]);
        assert_eq!(chain.children("a"), ["b"]);
        assert_eq!(chain.in_degree("c"), 1);
        assert_eq!(chain.parent("c"), Some("b"));
        assert_eq!(chain.len(), 3);

        // 菱形：a → b,c → d。
        // 菱形：树（a 包含 b,c,d，单父）+ DAG（b,c 并行后双前驱汇 d —— 树与 DAG 解耦的样例）。
        let diamond = RunGraph::build(
            &[
                node("a", "", &["b", "c", "d"]),
                node("b", "a", &[]),
                node("c", "a", &[]),
                node("d", "a", &[]),
            ],
            &[
                edge("a", "b"),
                edge("a", "c"),
                edge("b", "d"),
                edge("c", "d"),
            ],
        )
        .expect("菱形合法（非环）");
        assert_eq!(diamond.in_degree("d"), 2);
        assert_eq!(diamond.roots(), ["a"]);
        // 多根森林合法。
        let forest =
            RunGraph::build(&[node("r1", "", &[]), node("r2", "", &[])], &[]).expect("森林合法");
        assert_eq!(forest.roots(), ["r1", "r2"]);
    }

    /// AC-8 四类负向逐格：重复 id / 空 id / 自引用（边自环 + 父指自身）。
    #[test]
    fn tc_b8_1_duplicate_empty_self_reference() {
        let dup = RunGraph::build(&[node("a", "", &[]), node("a", "", &[])], &[]);
        assert_eq!(
            dup,
            Err(GraphError::DuplicateNode {
                node_id: "a".into()
            })
        );
        assert!(RunGraph::build(&[node("", "", &[])], &[]) == Err(GraphError::EmptyNodeId));
        // 边自环。
        let loop_edge = RunGraph::build(&[node("a", "", &[])], &[edge("a", "a")]);
        assert_eq!(
            loop_edge,
            Err(GraphError::SelfReference {
                node_id: "a".into()
            })
        );
        // 父指自身。
        let parent_self = RunGraph::build(&[node("a", "a", &[])], &[]);
        assert_eq!(
            parent_self,
            Err(GraphError::SelfReference {
                node_id: "a".into()
            })
        );
    }

    /// AC-8 悬空：edge 端点缺 / parent_id 缺 / child_ids 缺。
    #[test]
    fn tc_b8_1_dangling() {
        let dangle_to = RunGraph::build(&[node("a", "", &[])], &[edge("a", "ghost")]);
        assert_eq!(
            dangle_to,
            Err(GraphError::DanglingEdge {
                from: "a".into(),
                to: "ghost".into()
            })
        );
        let dangle_from = RunGraph::build(&[node("b", "", &[])], &[edge("ghost", "b")]);
        assert!(matches!(dangle_from, Err(GraphError::DanglingEdge { .. })));
        let dangle_parent = RunGraph::build(&[node("a", "ghost", &[])], &[]);
        assert_eq!(
            dangle_parent,
            Err(GraphError::DanglingAdjacency {
                node_id: "a".into(),
                field: "parent_id",
                target: "ghost".into()
            })
        );
        let dangle_child = RunGraph::build(&[node("a", "", &["ghost"])], &[]);
        assert_eq!(
            dangle_child,
            Err(GraphError::DanglingAdjacency {
                node_id: "a".into(),
                field: "child_ids",
                target: "ghost".into()
            })
        );
    }

    /// AC-8 三方邻接不一致（T2 对 proto 注释「由 T2 保证一致」的机械兑现）。
    #[test]
    fn tc_b8_1_adjacency_mismatch() {
        // 声明 child_ids 有 b 但 b 不回指（树互证单向破）。
        let no_back = RunGraph::build(&[node("a", "", &["b"]), node("b", "", &[])], &[]);
        assert_eq!(
            no_back,
            Err(GraphError::ChildListMismatch {
                node_id: "a".into()
            })
        );
        // 树一致但无边：新语义下合法（聚合树与执行 DAG 独立；执行面由调度器消费 edges）。
        assert!(RunGraph::build(&[node("a", "", &["b"]), node("b", "a", &[])], &[]).is_ok());
        // 有边但未声明 child_ids。
        let no_decl = RunGraph::build(
            &[node("a", "", &[]), node("b", "a", &[])],
            &[edge("a", "b")],
        );
        assert_eq!(
            no_decl,
            Err(GraphError::ChildListMismatch {
                node_id: "a".into()
            })
        );
        // child 的 parent_id 不指向声明者。
        let wrong_parent = RunGraph::build(
            &[
                node("a", "", &["b"]),
                node("b", "c", &[]),
                node("c", "", &[]),
            ],
            &[edge("a", "b")],
        );
        assert!(matches!(
            wrong_parent,
            Err(GraphError::ChildListMismatch { .. })
        ));
    }

    /// AC-8 环：二元环 / 三元环报出成员；菱形不误报。
    /// T7 补盖：GraphError Display 契约（逐变体钉住消息面——调试输出可见性）。
    #[test]
    fn graph_error_display_matrix() {
        let e = GraphError::EmptyNodeId.to_string();
        assert!(e.contains("空节点 id"), "{e}");
        let e = GraphError::DuplicateNode {
            node_id: "a".into(),
        }
        .to_string();
        assert!(e.contains("重复 node_id") && e.contains("\"a\""), "{e}");
        let e = GraphError::SelfReference {
            node_id: "a".into(),
        }
        .to_string();
        assert!(e.contains("自引用") && e.contains("\"a\""), "{e}");
        let e = GraphError::DanglingEdge {
            from: "a".into(),
            to: "z".into(),
        }
        .to_string();
        assert!(e.contains("悬空 edge") && e.contains("\"z\""), "{e}");
        let e = GraphError::DanglingAdjacency {
            node_id: "a".into(),
            field: "child_ids",
            target: "z".into(),
        }
        .to_string();
        assert!(e.contains("child_ids") && e.contains("不存在的节点"), "{e}");
        let e = GraphError::ChildListMismatch {
            node_id: "a".into(),
        }
        .to_string();
        assert!(e.contains("三方不一致"), "{e}");
        let e = GraphError::Cycle {
            node_ids: vec!["a".into(), "b".into()],
        }
        .to_string();
        assert!(e.contains("环含节点") && e.contains("a"), "{e}");
    }

    #[test]
    fn tc_b8_1_cycle() {
        // 三方一致（b 声明 a 为子、a 为根）——环由拓扑纯构成，Kahn 判定兜底。
        // 树为干净链（互证通过）；DAG 额外回边 b→a 构成拓扑环 ⇒ Kahn 兜底。
        let two = RunGraph::build(
            &[node("a", "", &["b"]), node("b", "a", &[])],
            &[edge("a", "b"), edge("b", "a")],
        );
        assert_eq!(
            two,
            Err(GraphError::Cycle {
                node_ids: vec!["a".into(), "b".into()]
            })
        );
        let three = RunGraph::build(
            &[
                node("a", "", &["b"]),
                node("b", "a", &["c"]),
                node("c", "b", &[]),
            ],
            &[edge("a", "b"), edge("b", "c"), edge("c", "a")],
        );
        assert!(matches!(three, Err(GraphError::Cycle { ref node_ids }) if node_ids.len() == 3));
        // 菱形含汇聚点但无环（in_degree 2 不等于环）。
        let diamond = RunGraph::build(
            &[
                node("a", "", &["b", "c", "d"]),
                node("b", "a", &[]),
                node("c", "a", &[]),
                node("d", "a", &[]),
            ],
            &[
                edge("a", "b"),
                edge("a", "c"),
                edge("b", "d"),
                edge("c", "d"),
            ],
        );
        assert!(diamond.is_ok(), "菱形不是环");
    }

    /// 编排模式桥接：None 放行（M1a 默认）；sequential 过；值域外拒（D-2）。
    #[test]
    fn tc_b8_1_orchestration_bridge() {
        assert_eq!(validate_orchestration(None), Ok(()));
        let seq = v1::Orchestration {
            mode: "sequential".into(),
        };
        assert_eq!(validate_orchestration(Some(&seq)), Ok(()));
        let par = v1::Orchestration {
            mode: "parallel".into(),
        };
        let err = validate_orchestration(Some(&par)).expect_err("parallel → M4");
        assert!(err.contains("sequential"));
    }
}
