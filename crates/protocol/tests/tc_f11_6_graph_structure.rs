//! TC-F11-6（T13 #85）：`Run`/`Node` 单节点图结构——节点可挂边与父子。
//!
//! Epic §4.9/F11：结构测试。`common.proto` 的 `Run{nodes,edges}` + `Node
//! {parent_id, child_ids}` + `Edge{from,to}` 是父子/边/图三要素的**预留结构**；
//! **M1a 约定：恰好 1 个节点、`child_ids` 为空**（根节点 `parent_id` 空串）。
//! M1b 多节点编排落位于此结构上，无需迁移。

use soxbot_protocol::v1;

/// TC-F11-6：结构测试——单节点约定 + 父子/边结构可挂载（M1b 预留不迁移）。
#[test]
fn tc_f11_6_run_node_graph_structure() {
    // ── M1a 约定：恰好 1 个根节点，child_ids 空 ──
    let root = v1::Node {
        id: "n-root".to_string(),
        parent_id: String::new(), // 空串 = 根（不设 optional，见 proto 注释）
        child_ids: vec![],        // M1a：空
        kind: v1::NodeKind::Run as i32,
        goal: "结构验证".to_string(),
    };
    let run = v1::Run {
        id: "r-1".to_string(),
        goal: "结构验证".to_string(),
        status: v1::RunStatus::Running as i32,
        nodes: vec![root.clone()],
        edges: vec![],
        orchestration: None, // 预留 ①：M1a 不填
    };
    assert_eq!(run.nodes.len(), 1, "M1a 恰 1 节点");
    assert!(run.nodes[0].child_ids.is_empty(), "M1a child_ids 空");
    assert!(run.nodes[0].parent_id.is_empty(), "根节点 parent_id 空串");
    assert!(run.edges.is_empty());

    // ── 结构预留：父子（冗余但一致）与边可挂载（M1b 落位，无需迁移） ──
    let child = v1::Node {
        id: "n-child".to_string(),
        parent_id: root.id.clone(), // 子指向父
        child_ids: vec![],
        kind: v1::NodeKind::Agent as i32,
        goal: "子目标".to_string(),
    };
    let mut multi = root.clone();
    multi.child_ids.push(child.id.clone()); // 父记录子（反向边一致）
    let edge = v1::Edge {
        from: root.id.clone(),
        to: child.id.clone(),
    };
    let graph = v1::Run {
        id: "r-2".to_string(),
        goal: "多节点结构预留".to_string(),
        status: v1::RunStatus::Running as i32,
        nodes: vec![multi.clone(), child.clone()],
        edges: vec![edge.clone()],
        orchestration: None,
    };
    // 父子互指一致：child.parent_id == root.id 且 root.child_ids ⊇ {child.id}
    let root_node = graph
        .nodes
        .iter()
        .find(|n| n.parent_id.is_empty())
        .expect("恰一根");
    assert_eq!(child.parent_id, root_node.id);
    assert!(root_node.child_ids.contains(&child.id));
    // 边与父子同向
    assert_eq!(graph.edges[0].from, root_node.id);
    assert_eq!(graph.edges[0].to, child.id);
    // 冗余但一致的三要素齐备（§4.2 预留 ⑤）
    assert_eq!(
        graph.nodes.len() - graph.edges.len(),
        1,
        "树形：节点数-边数=1"
    );
}
