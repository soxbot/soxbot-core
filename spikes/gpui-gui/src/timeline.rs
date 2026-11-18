//! V1 自绘时间线 —— 交互密度与跟手性验证。
//!
//! 结构：底层 `canvas`（低层 paint API 画轨道/刻度）+ 绝对定位 `div` 叠片段（文本免费）。
//! 拖拽：容器级 `on_mouse_down/move/up` + 命中测试，Move / ResizeRight 两种模式。
use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, Context, Hsla, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Point, Render,
    Window, canvas, div, fill, hsla, point, prelude::*, px, rgb, rgba, size,
};

const TRACKS: usize = 4;
const TRACK_H: f32 = 56.0;
const RULER_H: f32 = 24.0;
const LEFT_MARGIN: f32 = 12.0;
const PX_PER_SEC: f32 = 60.0;
const DURATION_S: f32 = 12.0;
const RESIZE_GRAB_PX: f32 = 8.0;

struct Clip {
    id: usize,
    track: usize,
    start_s: f32,
    dur_s: f32,
    label: &'static str,
}

#[derive(Clone, Copy, PartialEq)]
enum DragMode {
    Move,
    ResizeRight,
}

struct Drag {
    clip: usize,
    mode: DragMode,
    start_pos: Point<Pixels>,
    orig_start_s: f32,
    orig_dur_s: f32,
}

pub struct TimelineView {
    clips: Vec<Clip>,
    selected: Option<usize>,
    drag: Option<Drag>,
    /// timeline 容器在窗口坐标系中的原点（canvas 布局相闭包逐帧写入）。
    /// 命中测试必须先把 `e.position`（窗口坐标）减去它，否则错位一个工具条高度。
    origin: Rc<Cell<Point<Pixels>>>,
}

fn track_color(track: usize) -> Hsla {
    match track % 4 {
        0 => hsla(0.58, 0.85, 0.55, 1.0), // blue
        1 => hsla(0.33, 0.70, 0.50, 1.0), // green
        2 => hsla(0.10, 0.90, 0.55, 1.0), // amber
        _ => hsla(0.78, 0.65, 0.60, 1.0), // purple
    }
}

fn clip_geometry(c: &Clip) -> (f32, f32, f32, f32) {
    let left = LEFT_MARGIN + c.start_s * PX_PER_SEC;
    let top = RULER_H + c.track as f32 * TRACK_H + 6.0;
    (left, top, c.dur_s * PX_PER_SEC, TRACK_H - 12.0)
}

fn hit_test(clips: &[Clip], pos: Point<Pixels>) -> Option<(usize, DragMode)> {
    for c in clips {
        let (left, top, w, h) = clip_geometry(c);
        if pos.x >= px(left) && pos.x <= px(left + w) && pos.y >= px(top) && pos.y <= px(top + h) {
            let near_right = pos.x >= px(left + w - RESIZE_GRAB_PX);
            return Some((c.id, if near_right { DragMode::ResizeRight } else { DragMode::Move }));
        }
    }
    None
}

fn track_index_at(y: Pixels) -> Option<usize> {
    let idx = (f32::from(y) - RULER_H) / TRACK_H;
    if idx < 0.0 || idx >= TRACKS as f32 {
        None
    } else {
        Some(idx as usize)
    }
}

impl TimelineView {
    pub fn new(_window: &mut Window, _cx: &mut Context<Self>) -> Self {
        Self {
            clips: vec![
                Clip { id: 0, track: 0, start_s: 0.5, dur_s: 4.0, label: "A1 · 主镜头" },
                Clip { id: 1, track: 0, start_s: 5.0, dur_s: 3.5, label: "A2 · 插入" },
                Clip { id: 2, track: 1, start_s: 1.0, dur_s: 6.0, label: "B1 · 旁白" },
                Clip { id: 3, track: 2, start_s: 2.0, dur_s: 5.5, label: "M1 · 背景乐" },
                Clip { id: 4, track: 3, start_s: 4.0, dur_s: 4.5, label: "S1 · 字幕" },
            ],
            selected: None,
            drag: None,
            origin: Rc::new(Cell::new(point(px(0.0), px(0.0)))),
        }
    }

    fn on_down(&mut self, e: &MouseDownEvent, _window: &mut Window, cx: &mut Context<Self>) {
        // e.position 是窗口坐标；片段几何是容器局部坐标——先减容器原点再命中。
        let local = e.position - self.origin.get();
        match hit_test(&self.clips, local) {
            Some((id, mode)) => {
                let c = &self.clips[id];
                self.selected = Some(id);
                self.drag = Some(Drag {
                    clip: id,
                    mode,
                    start_pos: e.position,
                    orig_start_s: c.start_s,
                    orig_dur_s: c.dur_s,
                });
            }
            None => self.selected = None,
        }
        cx.notify();
    }

    fn on_move(&mut self, e: &MouseMoveEvent, _window: &mut Window, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.as_ref() else { return };
        let dt = (f32::from(e.position.x) - f32::from(drag.start_pos.x)) / PX_PER_SEC;
        let clip = &mut self.clips[drag.clip];
        match drag.mode {
            DragMode::Move => {
                clip.start_s = (drag.orig_start_s + dt).max(0.0);
                let track_y = e.position.y - self.origin.get().y;
                if let Some(t) = track_index_at(track_y) {
                    clip.track = t;
                }
            }
            DragMode::ResizeRight => {
                clip.dur_s = (drag.orig_dur_s + dt).max(0.2);
            }
        }
        cx.notify();
    }

    fn on_up(&mut self, _e: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        self.drag = None;
        cx.notify();
    }
}

impl Render for TimelineView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let clips_snapshot: Vec<(usize, f32, f32, f32, f32, bool, usize)> = self
            .clips
            .iter()
            .map(|c| {
                let (l, t, w, h) = clip_geometry(c);
                (c.id, l, t, w, h, self.selected == Some(c.id), c.track)
            })
            .collect();

        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(rgb(0x141414))
            .text_color(rgb(0xdddddd))
            .child(
                // 工具条
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .px_3()
                    .h(px(36.0))
                    .bg(rgb(0x1c1c1c))
                    .text_size(px(12.0))
                    .child("V1 时间线 —— 拖片段移动 / 拖右缘改长 / 点空白取消选中")
                    .child(
                        div()
                            .rounded(px(4.0))
                            .px_2()
                            .py_1()
                            .bg(rgb(0x2a2a2a))
                            .child(match self.drag.as_ref() {
                                Some(d) => format!(
                                    "dragging #{} ({})",
                                    d.clip,
                                    if d.mode == DragMode::Move { "move" } else { "resize" }
                                ),
                                None => "idle".to_string(),
                            }),
                    ),
            )
            .child(
                div()
                    .id("timeline")
                    .flex_1()
                    .relative()
                    .overflow_hidden()
                    .on_mouse_down(gpui::MouseButton::Left, cx.listener(Self::on_down))
                    .on_mouse_move(cx.listener(Self::on_move))
                    .on_mouse_up(gpui::MouseButton::Left, cx.listener(Self::on_up))
                    // 轨道背景 + 标尺刻度（低层 paint）
                    .child(canvas(
                        {
                            let origin = self.origin.clone();
                            move |bounds, _window, _cx| {
                                origin.set(bounds.origin);
                                bounds
                            }
                        },
                        move |bounds, _bounds_pre, window, _cx| {
                            // Pixels(f32) 构造字段私有（0.2.2）：f32→Pixels 走 From，Pixels→f32 走 f32::from
                            let ox = f32::from(bounds.origin.x);
                            let oy = f32::from(bounds.origin.y);
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            for t in 0..TRACKS {
                                let y = oy + RULER_H + t as f32 * TRACK_H;
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(ox), px(y)),
                                        size(px(w), px(TRACK_H)),
                                    ),
                                    if t % 2 == 0 { rgb(0x1e1e1e) } else { rgb(0x232323) },
                                ));
                            }
                            // 标尺：每秒一根刻度
                            let mut s = 0.0;
                            while s <= DURATION_S {
                                let x = ox + LEFT_MARGIN + s * PX_PER_SEC;
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(px(x), px(oy)),
                                        size(px(1.0), px(RULER_H)),
                                    ),
                                    rgb(0x555555),
                                ));
                                s += 1.0;
                            }
                            // 播放头（8s 处，静态）
                            let ph = ox + LEFT_MARGIN + 8.0 * PX_PER_SEC;
                            window.paint_quad(fill(
                                Bounds::new(
                                    point(px(ph), px(oy)),
                                    size(px(2.0), px(h)),
                                ),
                                rgb(0xff5555),
                            ));
                        },
                    ))
                    // 片段：绝对定位 div（文本免费）
                    .children(clips_snapshot.into_iter().map(move |(id, l, t, w, h, sel, track)| {
                        div()
                            .absolute()
                            .left(px(l))
                            .top(px(t))
                            .w(px(w))
                            .h(px(h))
                            .rounded(px(5.0))
                            .bg(track_color(track))
                            .border_2()
                            .when(sel, |d| d.border_color(rgb(0xffffff)))
                            .when(!sel, |d| d.border_color(rgba(0xffffff40)))
                            .px_2()
                            .text_size(px(11.0))
                            .text_color(rgb(0x101010))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .child(format!("{}", self.clip_label(id)))
                    })),
            )
    }
}

impl TimelineView {
    fn clip_label(&self, id: usize) -> String {
        self.clips
            .iter()
            .find(|c| c.id == id)
            .map(|c| c.label.to_string())
            .unwrap_or_default()
    }
}
