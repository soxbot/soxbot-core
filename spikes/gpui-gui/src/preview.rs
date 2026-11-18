//! V2 独立预览窗 —— 多窗口独立性验证（⌘N 再开一窗，两窗各自响应）。
use std::time::Duration;

use gpui::{
    Animation, AnimationExt as _, App, Bounds, Context, Render, SharedString, Window, WindowBounds,
    WindowOptions, bounce, div, ease_in_out, prelude::*, px, rgb, size,
};

pub struct PreviewView {
    pub index: usize,
}

impl Render for PreviewView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .justify_center()
            .items_center()
            .gap_4()
            .bg(rgb(0x000000))
            .text_color(rgb(0x999999))
            .child(format!("Preview Window #{}", self.index))
            .child(
                // 方块 repeat 动画，验证每窗独立动画时钟（0.2.2 Div 无 with_transformation，用缩放脉动）
                div()
                    .size_24()
                    .rounded(px(8.0))
                    .bg(rgb(0x39c5bb))
                    .with_animation(
                        SharedString::from(format!("spin-{}", self.index)),
                        Animation::new(Duration::from_secs(3))
                            .repeat()
                            .with_easing(bounce(ease_in_out)),
                        |el, delta| el.opacity(0.35 + 0.65 * delta),
                    ),
            )
            .child("⌘N 再开一窗 · 关闭本窗不影响其他窗")
    }
}

pub fn open_preview(cx: &mut App, index: usize) {
    let bounds = Bounds::centered(None, size(px(480.0), px(360.0)), cx);
    cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(gpui::TitlebarOptions {
                title: Some(SharedString::from(format!("Preview #{}", index))),
                ..Default::default()
            }),
            ..Default::default()
        },
        |_, cx| cx.new(|_| PreviewView { index }),
    )
    .unwrap();
}

/// ⌘N / 菜单入口：开下一个编号的预览窗。
pub fn handle_new_preview(cx: &mut App) {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static NEXT: AtomicUsize = AtomicUsize::new(3);
    let i = NEXT.fetch_add(1, Ordering::SeqCst);
    open_preview(cx, i);
}
