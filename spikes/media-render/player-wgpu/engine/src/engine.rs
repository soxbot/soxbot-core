// #2-T4 路径(ii) 引擎：场景状态机 + 渲染线程 + 时钟驱动（与路径(i) 同构契约）
//
// 口径对齐（spikes/media-render/README.md 登记版）：
//  - frames.csv 每行 = 一个 present() 返回的 surface 帧；(ii) 呈现回调语义 = wgpu present 返回（MR-1.14）
//  - S1 logical_id = t0（脉冲基准轨）；S2 = 活跃轨；boundary = 媒体时间跨过段边界后首个呈现帧（转移基）
//  - 音频 = seg1 音轨恒定（时钟基准 + 脉冲；S2/S3 活跃轨为静音轨，切换不改变音频流——登记于报告）
//  - M1 窗口 = [首帧 present 返回, +60s]（墙钟）；S2 = [首帧, total_s]；S3 只写 latency
//  - 渲染线程 = 信号驱动（host 显示链回调只发信号）；状态迁移全部在渲染线程（无跨线程单点）
use crate::artifacts::{now_ns, Artifacts};
use crate::audio::AudioClock;
use crate::decoder::TrackDecoder;
use crate::ffi;
use crate::render::{TextureBridge, SHADER};
use crate::scenario::{self, ScenarioDoc};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

const ONE_VSYNC: f64 = 1.0 / 60.0; // MR-1.13 兜底（refresh_hz 未知时 60Hz）；实际值由 cfg.refresh_hz 决定

#[derive(Clone, Copy, PartialEq)]
pub enum Phase {
    Idle,
    Preroll,
    Running,
    Done,
}

pub struct Config {
    pub scenario_path: String,
    pub scenario_name: String,
    pub sample_dir: String,
    pub assets_dir: String,
    pub s2_injection: String,
    pub s3_injection: String,
    pub layer: *mut std::os::raw::c_void,
    /// MR-1.13（R2 修订）：宿主透传窗口屏实测刷新率（120Hz ⇒ 半帧容差 8.33ms）
    pub refresh_hz: f64,
    /// 宿主透传的 surface 证据字段（T5-F5：层色彩空间/drawable/backing_scale，MR-1.17 记录用）
    pub extra: serde_json::Map<String, serde_json::Value>,
}

struct State {
    phase: Phase,
    start_wall: u64, // 首帧 present 返回墙钟锚
    active_track: usize,
    last_seg_idx: i64,
    s2_next: usize,
    s3_next: usize,
    frames_emitted: u64,
    last_input_wall: u64,
    colorspace_written: bool,
    surface_fail_logged: std::sync::atomic::AtomicBool,
    clamp_diag_logged: std::sync::atomic::AtomicBool,
    first_presented_written: bool,
    confirm_armed: bool,
    cgevent_seq: i64,
    cgevent_step: i64,
}

#[derive(Clone)]
struct PendingSeek {
    kind: PendingKind,
    target: f64,
}
#[derive(Clone)]
enum PendingKind {
    Jump(i64),
    Scrub(i64, Option<u64>),
}


pub struct Shared {
    pub gpu: Gpu,
    pub decoders: Vec<TrackDecoder>,
    pub audio: AudioClock,
}

pub struct Gpu {
    pub adapter: wgpu::Adapter,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub surface: wgpu::Surface<'static>,
    pub pipeline: wgpu::RenderPipeline,
    pub bind_layout: wgpu::BindGroupLayout,
    pub region_buf: wgpu::Buffer,
    pub sampler: wgpu::Sampler,
    pub bridge: TextureBridge,
}

pub struct Engine {
    cfg: Config,
    doc: ScenarioDoc,
    surface_fail_logged: std::sync::atomic::AtomicBool,
    clamp_diag_logged: std::sync::atomic::AtomicBool,
    writer: Artifacts,
    state: Mutex<State>,
    pending: Mutex<Option<PendingSeek>>,
    sem_rx: Mutex<std::sync::mpsc::Receiver<()>>,
    sem_tx: std::sync::mpsc::Sender<()>,
    done: AtomicBool,
    shared: OnceLock<Arc<Shared>>,
}

static T0: OnceLock<std::time::Instant> = OnceLock::new();
fn t0() -> std::time::Instant {
    *T0.get_or_init(std::time::Instant::now)
}
pub fn diag(s: &str) {
    eprintln!("[{:.3}] {}", t0().elapsed().as_secs_f64(), s);
}

unsafe impl Send for Engine {}
unsafe impl Sync for Engine {}

impl Engine {
    pub fn new(cfg: Config) -> Result<Arc<Self>, String> {
        let doc = scenario::load(&cfg.scenario_path)?;
        let writer = Artifacts::new(&cfg.sample_dir)?;
        let (sem_tx, sem_rx) = std::sync::mpsc::channel();
        Ok(Arc::new(Self {
            cfg,
            doc,
            surface_fail_logged: std::sync::atomic::AtomicBool::new(false),
            clamp_diag_logged: std::sync::atomic::AtomicBool::new(false),
            writer,
            state: Mutex::new(State {
                phase: Phase::Idle,
                start_wall: 0,
                active_track: 0,
                last_seg_idx: -1,
                s2_next: 0,
                s3_next: 0,
                frames_emitted: 0,
                last_input_wall: 0,
                colorspace_written: false,
                surface_fail_logged: std::sync::atomic::AtomicBool::new(false),
                clamp_diag_logged: std::sync::atomic::AtomicBool::new(false),
                first_presented_written: false,
                confirm_armed: false,
                cgevent_seq: 0,
                cgevent_step: 0,
            }),
            pending: Mutex::new(None),
            sem_rx: Mutex::new(sem_rx),
            sem_tx,
            done: AtomicBool::new(false),
            shared: OnceLock::new(),
        }))
    }

    /// 主线程一次性装配（GPU/解码器/音频）并启动渲染线程
    pub fn start(self: &Arc<Self>) -> Result<(), String> {
        let mut decoders = vec![];
        for t in 1..=3 {
            let url = format!("{}/seg{}.mov", self.cfg.assets_dir, t);
            decoders.push(TrackDecoder::open(&url, self.doc.video.segment_seconds)?);
        }
        let audio = AudioClock::new(&format!("{}/seg1.mov", self.cfg.assets_dir))?;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|e| format!("adapter: {e}"))?;
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("path2"),
            required_features: wgpu::Features::empty(),
            required_limits: wgpu::Limits::default(),
            memory_hints: wgpu::MemoryHints::default(),
            trace: wgpu::Trace::Off,
            experimental_features: Default::default(),
        }))
        .map_err(|e| format!("device: {e}"))?;
        let surface = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                self.cfg.layer,
            ))
        }
        .map_err(|e| format!("surface: {e}"))?;
        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .find(|f| **f == wgpu::TextureFormat::Bgra8Unorm)
            .copied()
            .unwrap_or(caps.formats[0]);
        let (w, h) = (1728u32, 972u32); // MR-1.12（R2 修订）：host 层保证 layer drawable = 1728×972
        surface.configure(
            &device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: w,
                height: h,
                present_mode: wgpu::PresentMode::Fifo, // MR-1.13
                alpha_mode: caps.alpha_modes[0],
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("nv12"),
            source: wgpu::ShaderSource::Wgsl(SHADER.into()),
        });
        let bind_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("nv12-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(16),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("nv12-pipeline"),
            layout: Some(
                &device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                    label: Some("nv12-pl"),
                    bind_group_layouts: &[Some(&bind_layout)],
                    immediate_size: 0,
                }),
            ),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("quadVertex"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("nv12Fragment"),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        // 区域 uniform：S1 三区 + 全窗（动态偏移 256B 对齐）
        let regions: [[f32; 4]; 4] = [
            [-0.5, 0.5, 0.5, 0.5], // t0 左上
            [0.0, 0.5, 0.5, 0.5],  // t1 右上
            [-0.5, -0.5, 0.5, 0.5], // t2 左下
            [0.0, 0.0, 1.0, 1.0],  // 全窗
        ];
        let mut region_bytes = vec![0u8; 256 * 4];
        for (i, r) in regions.iter().enumerate() {
            for (j, v) in r.iter().enumerate() {
                let o = i * 256 + j * 4;
                region_bytes[o..o + 4].copy_from_slice(&v.to_ne_bytes());
            }
        }
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("nv12-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let region_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("regions"),
            size: (256 * 4) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&region_buf, 0, &region_bytes);

        let shared = Arc::new(Shared {
            gpu: Gpu {
                adapter,
                device,
                queue,
                surface,
                pipeline,
                bind_layout,
                region_buf,
                sampler,
                bridge: TextureBridge::new(),
            },
            decoders,
            audio,
        });
        self.shared.set(shared.clone()).map_err(|_| "shared set")?;

        let self2 = self.clone();
        let shared_thread = shared.clone();
        std::thread::Builder::new()
            .name("path2-render".into())
            .spawn(move || {
                loop {
                    if self2.done.load(Ordering::Acquire) {
                        return;
                    }
                    match self2
                        .sem_rx
                        .lock()
                        .unwrap()
                        .recv_timeout(std::time::Duration::from_millis(33))
                    {
                        Ok(()) => {
                            objc2::rc::autoreleasepool(|_| self2.tick_from_signal(&shared_thread));
                        }
                        Err(_) => {
                            if self2.lock_state().phase == Phase::Done {
                                return;
                            }
                        }
                    }
                }
            })
            .map_err(|e| format!("render thread: {e}"))?;

        // 启动解码 + 时钟（S1 三轨全开；S2/S3 活跃轨）
        if self.cfg.scenario_name == "S1" {
            for d in &shared.decoders {
                d.resume();
            }
        } else {
            shared.decoders[0].resume();
        }
        shared.audio.seek_to(0.0);
        self.state.lock().unwrap().phase = Phase::Preroll;
        diag("[path2] engine started");
        Ok(())
    }

    fn lock_state(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    /// 显示链回调：仅发信号（O(1)）
    pub fn signal(&self) {
        let _ = self.sem_tx.send(());
    }

    pub fn is_done(&self) -> bool {
        self.lock_state().phase == Phase::Done
    }

    fn tick_from_signal(&self, shared: &Shared) {
        let ph = self.lock_state().phase;
        match ph {
            Phase::Running => {
                self.tick_scenario(shared);
                if self.is_done() {
                    return;
                }
                self.render_frame(shared);
            }
            Phase::Preroll => {
                let has = shared.decoders[0].peek().is_some();
                let clock = shared.audio.now();
                if has && clock > 0.0 {
                    let mut st = self.lock_state();
                    if st.phase == Phase::Preroll {
                        st.phase = Phase::Running;
                        st.start_wall = now_ns();
                        st.last_input_wall = st.start_wall;
                        diag("[path2] preroll → running");
                    }
                }
            }
            _ => {}
        }
    }

    fn tick_scenario(&self, shared: &Shared) {
        let mut st = self.lock_state();
        if st.start_wall == 0 {
            return;
        }
        let elapsed = (now_ns().saturating_sub(st.start_wall)) as f64 / 1e9;

        match self.cfg.scenario_name.as_str() {
            "S1" => {
                if elapsed >= 60.0 {
                    st.phase = Phase::Done;
                }
            }
            "S2" => {
                if self.cfg.s2_injection == "self" {
                    let jumps = &self.doc.s2.jumps;
                    if st.s2_next < jumps.len() && elapsed >= jumps[st.s2_next].at_s {
                        let j = jumps[st.s2_next].clone();
                        st.s2_next += 1;
                        if j.track as usize != st.active_track {
                            shared.decoders[st.active_track].pause();
                            st.active_track = j.track as usize;
                            shared.decoders[st.active_track].resume();
                        }
                        shared.audio.seek_to(j.target_s);
                        shared.decoders[st.active_track].seek(j.target_s);
                        *self.pending.lock().unwrap() = Some(PendingSeek {
                            kind: PendingKind::Jump(j.seq as i64 + 1),
                            target: j.target_s,
                        });
                        st.confirm_armed = true;
                        self.writer
                            .seek_line((j.seq + 1) as i64, j.track as i64, j.target_s, now_ns());
                    }
                }
                if elapsed >= self.doc.s2.total_s && self.cfg.s2_injection == "self" {
                    st.phase = Phase::Done;
                }
            }
            "S3" => {
                if self.cfg.s3_injection == "self" {
                    let steps = &self.doc.s3.scrub;
                    if st.s3_next < steps.len()
                        && elapsed >= steps[st.s3_next].at_ms as f64 / 1000.0
                    {
                        let s = steps[st.s3_next].clone();
                        st.s3_next += 1;
                        shared.audio.seek_to(s.target_s);
                        shared.decoders[0].seek(s.target_s);
                        *self.pending.lock().unwrap() = Some(PendingSeek {
                            kind: PendingKind::Scrub(s.step as i64, Some(now_ns())),
                            target: s.target_s,
                        });
                        st.confirm_armed = true;
                    }
                    if st.s3_next >= steps.len()
                        && elapsed >= steps.last().unwrap().at_ms as f64 / 1000.0 + 0.5
                    {
                        st.phase = Phase::Done;
                    }
                }
            }
            _ => st.phase = Phase::Done,
        }

        // cgevent 空闲超时
        if (self.cfg.scenario_name == "S2" && self.cfg.s2_injection == "cgevent")
            || (self.cfg.scenario_name == "S3" && self.cfg.s3_injection == "cgevent")
        {
            if st.last_input_wall != 0
                && (now_ns().saturating_sub(st.last_input_wall)) > 30_000_000_000
            {
                diag("[path2] cgevent 空闲超时，收尾");
                st.phase = Phase::Done;
            }
        }
        if st.phase == Phase::Done {
            let frames = st.frames_emitted;
            drop(st);
            diag(&format!("[path2] finish frames={frames}"));
            self.writer.finish();
            self.done.store(true, Ordering::Release);
        }
    }

    fn render_frame(&self, shared: &Shared) {
        let (st_active, pending, armed) = {
            let st = self.lock_state();
            (st.active_track, self.pending.lock().unwrap().clone(), st.confirm_armed)
        };
        let clock = shared.audio.now();
        let is_s1 = self.cfg.scenario_name == "S1";
        let one_vsync = if self.cfg.refresh_hz > 0.0 { 1.0 / self.cfg.refresh_hz } else { ONE_VSYNC };

        let until = clock + one_vsync / 2.0;
        let visible: Vec<usize> = if is_s1 { vec![0, 1, 2] } else { vec![st_active] };
        let mut frames: Vec<Option<std::sync::Arc<crate::decoder::DecodedFrame>>> =
            vec![None; visible.len()];
        for (i, &t) in visible.iter().enumerate() {
            frames[i] = shared.decoders[t].latest_until(until);
        }
        let Some(main_frame) = frames[0].clone() else {
            return; // 主区域无内容：不取 drawable（不计行）
        };
        // T5-F1 修正：S1 合成范围钳制——媒体 pts ≥ loops×segment（60s）的帧属合成外内容，
        // 不得呈现（否则 wrap 后第 7 循环帧计入 counted，钟差波动可致 M1 负值）。
        // 钟领先墙钟的尾部（≤~半帧）保持静默至墙钟 60s 收尾（窗口语义 [首帧,+60s] 不变）。
        if is_s1 && main_frame.pts >= self.doc.video.loops as f64 * self.doc.video.segment_seconds {
            if !self.clamp_diag_logged.swap(true, std::sync::atomic::Ordering::Relaxed) {
                diag(&format!("[path2] S1 钳制命中(一次性诊断): pts={:.4} loops={} seg={}",
                              main_frame.pts, self.doc.video.loops, self.doc.video.segment_seconds));
            }
            return;
        }

        // seek 确认：主区域帧 pts ≥ target − 半帧
        let mut confirm_now = false;
        if armed {
            if let Some(p) = &pending {
                if main_frame.pts >= p.target - one_vsync / 2.0 {
                    confirm_now = true;
                }
            }
        }
        if confirm_now {
            self.lock_state().confirm_armed = false;
        }

        // 行内容（present 时定）：logical_id = 主区域帧媒体时间
        let emit_row = self.cfg.scenario_name != "S3";
        let per_seg = (self.doc.video.fps as f64 * self.doc.video.segment_seconds) as i64;
        let media = main_frame.pts;
        let idx = (media * self.doc.video.fps as f64).floor() as i64;
        let seg_idx = (media / self.doc.video.segment_seconds) as i64;
        let (lid_track, row_boundary) = {
            let mut st = self.lock_state();
            let lid_track = if is_s1 { 0 } else { st.active_track };
            let mut b = 0u32;
            if seg_idx > st.last_seg_idx && seg_idx > 0 {
                b = 1; // 转移基：接缝后首个合成帧
            }
            st.last_seg_idx = st.last_seg_idx.max(seg_idx);
            (lid_track, b)
        };
        let row_logical = format!("t{lid_track}:f{:04}", idx.rem_euclid(per_seg));

        // GPU 呈现（(ii) 呈现回调语义：present 返回时刻 = presented_at_ns）
        let gpu = &shared.gpu;
        let frame = match gpu.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => f,
            other => {
                if !self.surface_fail_logged.swap(true, std::sync::atomic::Ordering::Relaxed) {
                    diag(&format!("[path2] surface get_current_texture 失败(一次性诊断): {other:?}"));
                }
                return; // FIFO 忙/过期：本 vsync 无行
            }
        };
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let rpd = wgpu::RenderPassDescriptor {
                label: None,
                multiview_mask: None,
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
            };
            let mut pass = enc.begin_render_pass(&rpd);
            pass.set_pipeline(&gpu.pipeline);
            for (i, &t) in visible.iter().enumerate() {
                let Some(f) = &frames[i] else { continue };
                let Some(pair) =
                    (unsafe { gpu.bridge.textures(&gpu.device, &gpu.adapter, f.pb) })
                else {
                    continue;
                };
                let region_idx = if is_s1 {
                    match t {
                        0 => 0usize,
                        1 => 1,
                        _ => 2,
                    }
                } else {
                    3
                };
                let vy = pair[0].create_view(&wgpu::TextureViewDescriptor::default());
                let vu = pair[1].create_view(&wgpu::TextureViewDescriptor::default());
                let bg = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: None,
                    layout: &gpu.bind_layout,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: wgpu::BindingResource::Buffer(
                                wgpu::BufferBinding {
                                    buffer: &gpu.region_buf,
                                    offset: 0, // 区域由动态偏移选择（静态 0，避免双重偏移）
                                    size: wgpu::BufferSize::new(16),
                                },
                            ),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: wgpu::BindingResource::TextureView(&vy),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wgpu::BindingResource::TextureView(&vu),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: wgpu::BindingResource::Sampler(&gpu.sampler),
                        },
                    ],
                });
                pass.set_bind_group(0, &bg, &[region_idx as u32 * 256]);
                pass.draw(0..6, 0..1);
            }
        }
        gpu.queue.submit([enc.finish()]);
        gpu.queue.present(frame);   // (ii) 呈现回调语义：present 返回时刻 = presented_at_ns
        let presented = now_ns();

        // 行/ready/latency（present 返回后落值）
        let (phase_now, first_needed) = {
            let mut st = self.lock_state();
            st.frames_emitted += 1;
            let first_needed = !st.first_presented_written;
            if first_needed {
                st.first_presented_written = true;
                st.start_wall = presented; // 窗口锚（首帧 present 返回）
            }
            (st.phase, first_needed)
        };
        if first_needed {
            self.writer.ready(serde_json::json!({
                "first_presented_ns": presented, "pid": std::process::id() }));
        }
        if emit_row && phase_now == Phase::Running {
            self.writer.frame(presented, &row_logical, row_boundary);
        }
        {
            let mut st = self.lock_state();
            if !st.colorspace_written {
                st.colorspace_written = true;
                drop(st);
                self.write_colorspace(main_frame.pb);
            }
        }
        if confirm_now {
            if let Some(p) = &pending {
                match &p.kind {
                    PendingKind::Jump(seq) => {
                        self.writer.ready(serde_json::json!({
                            "last_first_presented_ns": presented, "last_seek_seq": seq }));
                    }
                    PendingKind::Scrub(step, injected) => {
                        self.writer.latency(serde_json::json!({
                            "step": step, "injected_ns": injected, "first_presented_ns": presented }));
                        self.writer.ready(serde_json::json!({
                            "last_seek_seq": step + 1, "last_first_presented_ns": presented }));
                    }
                }
                *self.pending.lock().unwrap() = None;
            }
        }
    }

    fn write_colorspace(&self, pb: crate::ffi::CVBufferRef) {
        let mut dict = serde_json::json!({
            "path": "wgpu",
            "decoder": "ffmpeg/VideoToolbox(MR-1.11)",
            "import": "IOSurface→MTLTexture→wgpu-hal（零拷贝）",
            "surface_format": "Bgra8Unorm",
        });
        // T5-F5 修正：宿主层色彩空间/绘制面证据（MR-1.17 记录不调整；与路径(i)字段对齐）
        for k in ["surface_colorspace", "drawable_w", "drawable_h", "backing_scale"] {
            if let Some(v) = self.cfg.extra.get(k) {
                dict[k] = v.clone();
            }
        }
        unsafe {
            for (k, key) in [
                ("cv_ycbcr_matrix", "matrix"),
                ("cv_color_primaries", "primaries"),
                ("cv_transfer_function", "transfer"),
            ] {
                dict[k] = match crate::artifacts::attachment(pb, key) {
                    Some(v) => serde_json::Value::String(v),
                    None => serde_json::Value::Null,
                };
            }
            let fourcc = ffi::cvpb_fourcc(pb).to_be_bytes();
            dict["cv_pixel_format_fourcc"] = serde_json::Value::String(
                fourcc.iter().map(|&x| x as char).collect(),
            );
        }
        self.writer.colorspace(dict.clone());
        diag(&format!("[path2] colorspace {dict}"));
    }

    // ---------- 事件注入面（MR-1.15 cgevent：键 1/2/3 / 点击 / 拖动手势） ----------
    pub fn key(&self, track: i64) {
        let Some(shared) = self.shared.get() else { return };
        let mut st = self.lock_state();
        if st.phase != Phase::Running || self.cfg.s2_injection != "cgevent" {
            return;
        }
        st.last_input_wall = now_ns();
        let t = (track as usize).min(2);
        if t != st.active_track {
            shared.decoders[st.active_track].pause();
            st.active_track = t;
            shared.decoders[t].resume();
            st.last_seg_idx = -1;
        }
    }

    pub fn pointer_click(&self, x: f64, _y: f64, width: f64) {
        let Some(shared) = self.shared.get() else { return };
        let (phase, active, inj) = {
            let mut st = self.lock_state();
            st.last_input_wall = now_ns();
            (st.phase, st.active_track, self.cfg.s2_injection.clone())
        };
        if phase != Phase::Running {
            return;
        }
        if self.cfg.scenario_name == "S2" && inj == "cgevent" {
            let target =
                (x / width).clamp(0.0, 0.9999) * self.doc.video.segment_seconds;
            let seq = {
                let mut st = self.lock_state();
                st.cgevent_seq += 1;
                st.cgevent_seq
            };
            *self.pending.lock().unwrap() = Some(PendingSeek {
                kind: PendingKind::Jump(seq),
                target,
            });
            self.lock_state().confirm_armed = true;
            shared.audio.seek_to(target);
            shared.decoders[active].seek(target);
            self.writer.seek_line(seq, active as i64, target, now_ns());
        }
    }

    pub fn pointer_drag_end(&self, x: f64, _y: f64, width: f64) {
        let Some(shared) = self.shared.get() else { return };
        let (phase, inj) = {
            let mut st = self.lock_state();
            st.last_input_wall = now_ns();
            (st.phase, self.cfg.s3_injection.clone())
        };
        if phase != Phase::Running {
            return;
        }
        if self.cfg.scenario_name == "S3" && inj == "cgevent" {
            let target =
                (x / width).clamp(0.0, 0.9999) * self.doc.video.segment_seconds;
            let step = {
                let mut st = self.lock_state();
                st.cgevent_step += 1;
                st.cgevent_step
            };
            *self.pending.lock().unwrap() = Some(PendingSeek {
                kind: PendingKind::Scrub(step, None),
                target,
            });
            self.lock_state().confirm_armed = true;
            shared.audio.seek_to(target);
            shared.decoders[0].seek(target);
        }
    }

    /// S4：重配 surface（resize/全屏定性走查；不产生判定行）
    pub fn resize(&self, w: u32, h: u32) {
        let Some(shared) = self.shared.get() else { return };
        if w == 0 || h == 0 {
            return;
        }
        let caps = shared.gpu.surface.get_capabilities(&shared.gpu.adapter);
        shared.gpu.surface.configure(
            &shared.gpu.device,
            &wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format: wgpu::TextureFormat::Bgra8Unorm,
                width: w,
                height: h,
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode: caps.alpha_modes[0],
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
                color_space: wgpu::SurfaceColorSpace::Auto,
            },
        );
    }

    pub fn finish(&self) {
        {
            let mut st = self.lock_state();
            if st.phase != Phase::Done {
                st.phase = Phase::Done;
            }
        }
        self.writer.finish();
        self.done.store(true, Ordering::Release);
    }
}

