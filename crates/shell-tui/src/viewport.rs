//! 视口（#142 DOC-1）：**文档 → 视口 → 帧** 单向数据流里的「看哪一段」。
//!
//! 文档（`soxbot-cli::tui_document`）是唯一可变状态；视口只描述**窗口位置**，
//! 不持有内容 ⇒ 折叠/重排/换主题只是「重算帧」+ [`Viewport::clamp`]（**照 pi
//! `ScrollView.updateLayout`**：跟随 ⇒ 钉底，否则只夹紧、不做位移补偿；#142 DOC-3）。
//!
//! ⚠️ 曾有 `shift()`（按位移锚定）——那是自拟语义，DOC-3 依 pi 源码实测**撤回**。
//!
//! 本模块是**纯逻辑**（无 IO、无终端）：单测直接构造行数与屏高推演。

/// 文档视口：`top` = 屏顶对应的文档行号（0 基）。
///
/// `stick_bottom` = **贴底跟随**：文档尾部增长（流式输出）时自动跟着走；
/// 用户一旦手动上滚即**脱离跟随**（新内容不再抢视口，pi 同口径），
/// 滚回底部即恢复跟随。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Viewport {
    top: usize,
    stick_bottom: bool,
}

impl Default for Viewport {
    fn default() -> Self {
        Self {
            top: 0,
            stick_bottom: true,
        }
    }
}

impl Viewport {
    /// 新建：贴底跟随（缺省语义）。
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// 屏顶对应的文档行号。
    #[must_use]
    pub fn top(&self) -> usize {
        self.top
    }

    /// 是否贴底跟随。
    #[must_use]
    pub fn stick_bottom(&self) -> bool {
        self.stick_bottom
    }

    /// 最小 `top`：文档装得下屏时恒 0，否则 = `total - height`。
    #[must_use]
    pub fn max_top(total: usize, height: usize) -> usize {
        total.saturating_sub(height)
    }

    /// 夹紧到合法范围（贴底 ⇒ 直接钉最大 = 看尾部）。
    pub fn clamp(&mut self, total: usize, height: usize) {
        let max = Self::max_top(total, height);
        self.top = if self.stick_bottom {
            max
        } else {
            self.top.min(max)
        };
    }

    /// 用户滚动：`delta > 0` = 向下（看更新的内容），`< 0` = 向上。
    ///
    /// **任何手动滚动都脱离跟随**；滚到（或越过）底部则**恢复跟随**。
    pub fn scroll(&mut self, delta: i64, total: usize, height: usize) {
        self.stick_bottom = false;
        let next = self.top as i64 + delta;
        self.top = next.max(0) as usize;
        self.clamp(total, height);
        if self.top >= Self::max_top(total, height) {
            self.stick_bottom = true;
        }
    }

    /// 直接设置屏顶行号（pi `ScrollView.scrollTo`）；**滚到底即恢复跟随**（pi 在
    /// `updateLayout` 里以 `currentScrollTop === maxScrollTop` 复位 `followingEnd`）——DOC-4
    /// 滚动条拖拽用它。
    pub fn set_top(&mut self, top: usize, total: usize, height: usize) {
        self.top = top;
        self.stick_bottom = false;
        self.clamp(total, height);
        if self.top >= Self::max_top(total, height) {
            self.stick_bottom = true;
        }
    }

    /// 跳文档顶部（脱离跟随）。
    pub fn to_top(&mut self) {
        self.top = 0;
        self.stick_bottom = false;
    }

    /// 跳文档底部（**恢复跟随**）。
    pub fn to_bottom(&mut self, total: usize, height: usize) {
        self.stick_bottom = true;
        self.clamp(total, height);
    }

    /// 当前窗口的半开行范围 `(start, end)`（`end ≤ total`，`end - start ≤ height`）。
    #[must_use]
    pub fn window(&self, total: usize, height: usize) -> (usize, usize) {
        let max = Self::max_top(total, height);
        let top = if self.stick_bottom {
            max
        } else {
            self.top.min(max)
        };
        (top, (top + height).min(total))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 文档装得下屏：窗口恒为全文档、`top` 恒 0、无越界。
    #[test]
    fn window_clamps_when_document_fits() {
        let mut v = Viewport::new();
        v.clamp(5, 30);
        assert_eq!(v.top(), 0);
        assert_eq!(v.window(5, 30), (0, 5));
        // 滚动也不越界（全文档可见时无「上面」可看）。
        v.scroll(-100, 5, 30);
        assert_eq!(v.window(5, 30), (0, 5));
        assert_eq!(Viewport::max_top(5, 30), 0);
    }

    /// 贴底跟随：文档增长 ⇒ 窗口跟着尾部走（流式输出不抢屏）。
    #[test]
    fn stick_bottom_follows_growth() {
        let mut v = Viewport::new();
        v.clamp(10, 4);
        assert_eq!(v.window(10, 4), (6, 10));
        // 文档涨到 12 行 ⇒ 窗口自动到尾部。
        v.clamp(12, 4);
        assert_eq!(v.window(12, 4), (8, 12));
        assert!(v.stick_bottom());
    }

    /// 手动上滚 ⇒ 脱离跟随；新内容**不**抢视口（pi 同口径）。
    #[test]
    fn scroll_up_detaches_and_new_content_does_not_steal() {
        let mut v = Viewport::new();
        v.clamp(100, 10);
        assert_eq!(v.window(100, 10), (90, 100));
        v.scroll(-5, 100, 10);
        assert_eq!(v.window(100, 10), (85, 95));
        assert!(!v.stick_bottom());
        // 新内容到达（total 增长）⇒ 窗口不动。
        v.clamp(120, 10);
        assert_eq!(v.window(120, 10), (85, 95), "离底时新内容不得抢视口");
        assert!(!v.stick_bottom());
    }

    /// 滚回底部 ⇒ 恢复跟随。
    #[test]
    fn scroll_back_to_bottom_resumes_following() {
        let mut v = Viewport::new();
        v.clamp(50, 10); // 先贴底（top = 40）
        v.scroll(-3, 50, 10);
        assert!(!v.stick_bottom());
        v.scroll(3, 50, 10);
        assert!(v.stick_bottom(), "滚到底部即恢复跟随");
        assert_eq!(v.window(50, 10), (40, 50));
        // 越过底部同样恢复（夹紧 + 跟随）。
        v.scroll(-2, 50, 10);
        v.scroll(999, 50, 10);
        assert!(v.stick_bottom());
        assert_eq!(v.window(50, 10), (40, 50));
    }

    /// 顶/底跳转。
    #[test]
    fn to_top_and_bottom() {
        let mut v = Viewport::new();
        v.clamp(100, 10);
        v.to_top();
        assert_eq!(v.window(100, 10), (0, 10));
        assert!(!v.stick_bottom());
        v.to_bottom(100, 10);
        assert_eq!(v.window(100, 10), (90, 100));
        assert!(v.stick_bottom());
    }

    /// 空文档 / 零高屏：不 panic、窗口合法。
    #[test]
    fn degenerate_documents() {
        let mut v = Viewport::new();
        v.clamp(0, 24);
        assert_eq!(v.window(0, 24), (0, 0));
        v.scroll(-1, 0, 24);
        assert_eq!(v.window(0, 24), (0, 0));
        let mut v2 = Viewport::new();
        v2.clamp(10, 0);
        assert_eq!(v2.window(10, 0), (10, 10));
        assert_eq!(Viewport::max_top(10, 0), 10);
    }

    /// **#142 DOC-4**：`set_top`（pi `scrollTo`）——夹紧；**到底即恢复跟随**。
    #[test]
    fn set_top_clamps_and_refollows_at_bottom() {
        let mut v = Viewport::new();
        v.set_top(30, 100, 10);
        assert_eq!(v.window(100, 10), (30, 40));
        assert!(!v.stick_bottom(), "中间位置 ⇒ 脱离跟随");
        v.set_top(999, 100, 10);
        assert_eq!(v.window(100, 10), (90, 100), "越界夹紧到 max_top");
        assert!(
            v.stick_bottom(),
            "拖到底 ⇒ 恢复跟随（pi updateLayout 口径）"
        );
        v.set_top(0, 100, 10);
        assert_eq!(v.window(100, 10), (0, 10));
        assert!(!v.stick_bottom());
        // 文档装得下屏 ⇒ 恒贴底（top 0 = max 0）。
        let mut v2 = Viewport::new();
        v2.set_top(5, 3, 10);
        assert_eq!(v2.window(3, 10), (0, 3));
        assert!(v2.stick_bottom());
    }
}
