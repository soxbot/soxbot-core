//! sox.bot gpui GUI spike —— 三个验证面：
//! V1 自绘时间线（拖拽/交互密度）· V2 独立预览窗（⌘N 多窗）· V3 中文 IME 输入。
//! 结论登记：spikes/gpui-gui/README.md（业主实测后填写）。
mod ime;
mod preview;
mod timeline;

use gpui::{
    App, Application, Bounds, Context, KeyBinding, Menu, MenuItem, Render, SharedString,
    SystemMenuType, Window, WindowBounds, WindowOptions, actions, div, prelude::*, px, rgb, size,
};
use ime::ImeInput;

actions!(spike, [NewPreview, QuitApp]);

pub struct MainView {
    timeline: gpui::Entity<timeline::TimelineView>,
    ime: gpui::Entity<ImeInput>,
    window_index: usize,
}

impl Render for MainView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x141414))
            .text_color(rgb(0xdddddd))
            // 顶部：V2 预览窗说明
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .h(px(34.0))
                    .px_3()
                    .bg(rgb(0x0f2027))
                    .text_size(px(12.0))
                    .child(format!(
                        "V2 预览窗：⌘N 开新窗（当前主窗 #{}, File 菜单也有）",
                        self.window_index
                    ))
                    .child(
                        div()
                            .rounded(px(4.0))
                            .px_2()
                            .py_0p5()
                            .bg(rgb(0x1f3a3d))
                            .child("V1 时间线见下方 · V3 输入框在最底"),
                    ),
            )
            // V1 时间线
            .child(self.timeline.clone())
            // V3 IME 输入区
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .p_2()
                    .bg(rgb(0x1a1a1a))
                    .text_size(px(11.0))
                    .text_color(rgb(0x888888))
                    .child("V3 中文 IME：点输入框 → 切中文输入法 → 输入混合串并确认候选（preedit 应带下划线）")
                    .child(self.ime.clone()),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.activate(true);

        // 菜单（macOS）：File → New Preview Window（⌘N）+ 系统服务 + Quit
        cx.on_action(|_: &NewPreview, cx| preview::handle_new_preview(cx));
        cx.on_action(|_: &QuitApp, cx| cx.quit());
        cx.bind_keys([
            KeyBinding::new("cmd-n", NewPreview, None),
            KeyBinding::new("cmd-q", QuitApp, None),
        ]);
        cx.set_menus(vec![
            Menu {
                name: "spike".into(),
                items: vec![
                    MenuItem::os_submenu("Services", SystemMenuType::Services),
                    MenuItem::separator(),
                    MenuItem::action("New Preview Window", NewPreview),
                    MenuItem::separator(),
                    MenuItem::action("Quit", QuitApp),
                ],
            },
            Menu {
                name: "Edit".into(),
                items: vec![MenuItem::action("Edit Placeholder", QuitApp)],
            },
            Menu {
                name: "Window".into(),
                items: vec![MenuItem::action("Window Placeholder", QuitApp)],
            },
        ]);

        ime::bind_keys(cx);

        let bounds = Bounds::centered(None, size(px(1040.0), px(560.0)), cx);
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(gpui::TitlebarOptions {
                    title: Some(SharedString::from("soxbot gpui spike · V1/V2/V3")),
                    ..Default::default()
                }),
                ..Default::default()
            },
            |window, cx| {
                let timeline = cx.new(|cx| timeline::TimelineView::new(window, cx));
                let ime = cx.new(|cx| ime::new_input(cx));
                cx.new(|_| MainView { timeline, ime, window_index: 1 })
            },
        )
        .unwrap();

        // 预开 1 个预览窗（V2 双窗对照）
        preview::open_preview(cx, 2);
    });
}
