//! # TUI LayoutSpec（TUI-layout M1）
//!
//! **声明式行数预算表**——帧内各区域的行数预算收敛于这一处常量表，
//! [`crate::render::build_frame`] 的 `reserved` 求和以本表为唯一真源
//! （此前六项散落 `build_frame` 内连加；M2/M4 的预算调整只改本表）。
//!
//! 纪律（与 `render.rs` 一致）：`build_frame` 保持纯函数；本模块**零依赖
//! 运行时状态**，只承载常量——改帧布局的判据表唯一真源。
//!
//! # 数值口径（M2 后现行值）
//!
//! - reserved 基数 4（[`FRAME_BASE_LINES`]）= 输入框上边框 1 + 下边框 1
//!   + token 统计行 1 + footer 1（M2 起统计行与 footer **都在输入框下方**，
//!   footer 瘦身为 1 行——业主 Q2 裁定的「输入框下面的区域」）；
//! - 状态区行数 = 树实际绘制行数（**M2 起不再含上方分隔空行**——树紧贴下边框，
//!   下边框即视觉分隔），由 [`crate::status_area::MAX_LINES`] 自封顶；
//!   本表仅登记上限口径镜像；
//! - 正文保底 4 行（[`LayoutSpec::BODY_MIN_LINES`]——**已生效**：`render::build_frame`
//!   在 reserved 把正文挤到低于此值时折叠状态区）；
//! - 淡出阈值 30s（[`LayoutSpec::SHELL_TASK_RETAIN_SECS`]——**已生效**：
//!   `cli::tui_session` 的 `ShellToolTracker` 按它收走已完成节点）；
//! - 小屏阈值 14 行（[`LayoutSpec::SMALL_SCREEN_MIN`]——**已生效**：低于此值
//!   状态树 / events / hint 让位，只留统计行 + 输入框 + footer）。

/// reserved 基数（M2 现行）：输入框上边框 1 + 下边框 1 + token 统计行 1 + footer 1。
pub const FRAME_BASE_LINES: usize = 4;

/// **TUI-layout M1**：声明式行数预算表（唯一真源；M2/M4 调整只动这里）。
pub struct LayoutSpec;
/// **TUI-layout M1**：一帧的 reserved 各项实测值（`build_frame` 算出后交本结构求和）。
///
/// 唯一目的：把「六项散加」变成一个有名字、可单测的累积器——M2/M4 往预算里
/// 增删区域时，只改这里与调用点的取值，不再满地找 `+ xxx_reserved`。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FrameBudget {
    /// 基础（[`FRAME_BASE_LINES`] + 输入行拓行数）。
    pub base: usize,
    /// 补全菜单可见行数。
    pub completions: usize,
    /// 输入框上方固定 spacer 行数。
    pub spacer: usize,
    /// 后台任务摘要行（**M2 起恒 0**——摘要行已退役，槽位保留以维持七项
    /// 预算面稳定；下边框即视觉分隔）。
    pub bg: usize,
    /// 状态区树绘制行数（含上方分隔空行）。
    pub tree: usize,
    /// 阶段提示行（0/1）。
    pub hint: usize,
    /// current events 行数。
    pub events: usize,
    /// warning 区域行数（输入框下方；见 [`crate::render::WarningEntry`]）。
    pub warnings: usize,
}

impl FrameBudget {
    /// reserved 总和（**唯一入口**；`build_frame` 的 `body_lines` 由此推）。
    #[must_use]
    pub const fn reserved_total(&self) -> usize {
        self.base
            + self.completions
            + self.spacer
            + self.bg
            + self.tree
            + self.hint
            + self.events
            + self.warnings
    }
}

impl LayoutSpec {
    /// 正文活动区保底可见行数（`render::build_frame` 在 reserved 挤掉正文到低于此值时
    /// 折叠状态区——已生效）。
    pub const BODY_MIN_LINES: usize = 4;
    /// 状态区（subagent / shell 任务树）行数上限口径（**真源** =
    /// [`crate::status_area::MAX_LINES`]，此处登记镜像值供 layout 预算引用）。
    pub const STATUS_MAX_LINES: usize = crate::status_area::MAX_LINES;
    /// **M4**：小屏阈值——帧高度 < 本值 ⇒ 只留统计行 + 输入框（+footer），
    /// 状态树 / events / hint 全部让位（正文与输入是底线功能）。
    ///
    /// 口径：`build_frame` 自身把高度 clamp 到 `max(12)`（防退化尺寸），故阈值
    /// 必须 > 12 才有意义——取 14 ⇒ 实际覆盖 12/13 行的极小终端。
    pub const SMALL_SCREEN_MIN: usize = 14;
    /// 完成任务淡出阈值（秒）（M3 落地）。
    pub const SHELL_TASK_RETAIN_SECS: u64 = 30;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// M1 数值口径钉死测试：任何调整先改这里（防误动）。
    #[test]
    fn layout_spec_constants_pinned() {
        assert_eq!(FRAME_BASE_LINES, 4);
        assert_eq!(LayoutSpec::BODY_MIN_LINES, 4);
        // 状态区上限真源在 status_area::MAX_LINES；镜像必须一致。
        assert_eq!(LayoutSpec::STATUS_MAX_LINES, crate::status_area::MAX_LINES);
        assert_eq!(LayoutSpec::SHELL_TASK_RETAIN_SECS, 30);
        assert_eq!(LayoutSpec::SMALL_SCREEN_MIN, 14);
    }

    /// M1 核心：六项求和经 `FrameBudget::reserved_total` 与旧式手写连加**等价**。
    #[test]
    fn frame_budget_total_matches_legacy_sum() {
        let b = FrameBudget {
            base: 5,
            completions: 5,
            spacer: 1,
            bg: 1,
            tree: 7,
            hint: 1,
            events: 3,
            warnings: 2,
        };
        // 旧式（build_frame 曾用）：逐项连加
        let legacy = 5 + 5 + 1 + 1 + 7 + 1 + 3 + 2;
        assert_eq!(b.reserved_total(), legacy);
        assert_eq!(b.reserved_total(), 25);
    }

    /// warning 区域计入 reserved：折叠 1 行、选中展开多出 detail 折行。
    #[test]
    fn frame_budget_counts_warnings() {
        use crate::render::{warning_lines, WarningEntry};
        let collapsed = [WarningEntry { summary: "s", detail: "d", selected: false, expanded: false }];
        assert_eq!(warning_lines(&collapsed, 80), 1);
        let expanded = [WarningEntry { summary: "s", detail: "detail text", selected: true, expanded: true }];
        assert_eq!(warning_lines(&expanded, 80), 2);
        // 未选中即使 expanded 也不多占行（展开只属于选中条）。
        let unselected = [WarningEntry { summary: "s", detail: "detail text", selected: false, expanded: true }];
        assert_eq!(warning_lines(&unselected, 80), 1);
    }

    /// 空预算 = 只有 base（无任何区域占行）。
    #[test]
    fn frame_budget_empty_is_base_only() {
        let b = FrameBudget {
            base: FRAME_BASE_LINES,
            ..Default::default()
        };
        assert_eq!(b.reserved_total(), FRAME_BASE_LINES);
    }
}
