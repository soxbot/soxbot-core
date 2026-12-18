// #2-T4：视频解码线程（ffmpeg+VT shim 封装）——decode-ahead 队列 + seek/暂停命令
use crate::ffi;
use std::collections::VecDeque;
use std::os::raw::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

pub struct DecodedFrame {
    pub pts: f64,
    pub pb: *mut c_void, // CVBufferRef（+1 retained；释放时 cvpb_release）
}

// SAFETY：CVPixelBufferRef（CV 对象）retain/release 线程容忍；访问经 Mutex 守卫；
// 指针仅随 Arc 所有权转移（retain/release 配对由 DecodedFrame::drop 保证）
unsafe impl Send for DecodedFrame {}
unsafe impl Sync for DecodedFrame {}

impl Drop for DecodedFrame {
    fn drop(&mut self) {
        unsafe { ffi::cvpb_release(self.pb) };
    }
}

enum Cmd {
    Seek(f64),
    Pause,
    Resume,
    Eof,
}

// SAFETY：VideoDecoder 指针由解码线程独占（创建后 move 进线程；Drop 侧 Eof 收尾）
struct VdPtr(*mut ffi::VideoDecoder);
unsafe impl Send for VdPtr {}
pub struct TrackDecoder {
    q: Arc<Mutex<VecDeque<Arc<DecodedFrame>>>>,
    running: Arc<AtomicBool>,
    alive: Arc<AtomicBool>,
    cmd_tx: std::sync::mpsc::Sender<Cmd>,
    /// 解码线程实际推进到的 pts（诊断/对账）
    pub decoded_pts: Arc<AtomicU64>,
}

impl TrackDecoder {
    pub fn open(url: &str, seg_seconds: f64) -> Result<Self, String> {
        let c = std::ffi::CString::new(url).map_err(|_| "url")?;
        let mut w = 0i32;
        let mut h = 0i32;
        let mut vt = 0i32;
        let mut err = vec![0u8; 256];
        let vd = unsafe {
            ffi::vd_open(
                c.as_ptr(),
                &mut w,
                &mut h,
                &mut vt,
                err.as_mut_ptr() as *mut std::os::raw::c_char,
                256,
            )
        };
        if vd.is_null() {
            let end = err.iter().position(|&b| b == 0).unwrap_or(err.len());
            return Err(format!("vd_open: {}", String::from_utf8_lossy(&err[..end])));
        }
        let q = Arc::new(Mutex::new(VecDeque::new()));
        let running = Arc::new(AtomicBool::new(true));
        let alive = Arc::new(AtomicBool::new(true));
        let decoded_pts = Arc::new(AtomicU64::new(0));
        let (tx, rx) = std::sync::mpsc::channel::<Cmd>();
        let (tq, t2, ta, td) = (
            q.clone(),
            running.clone(),
            alive.clone(),
            decoded_pts.clone(),
        );
        let vd_ptr = VdPtr(vd);
        std::thread::Builder::new()
            .name("vd".into())
            .spawn(move || {
                Self::decode_loop(vd_ptr, seg_seconds, tq, t2, ta, td, rx)
            })
            .map_err(|e| format!("vd thread: {e}"))?;
        Ok(Self {
            q,
            running,
            alive,
            cmd_tx: tx,
            decoded_pts,
        })
    }

    fn decode_loop(
        vd: VdPtr,
        seg: f64,
        q: Arc<Mutex<VecDeque<Arc<DecodedFrame>>>>,
        running: Arc<AtomicBool>,
        alive: Arc<AtomicBool>,
        decoded_pts: Arc<AtomicU64>,
        rx: std::sync::mpsc::Receiver<Cmd>,
    ) {
        let VdPtr(vd) = vd;
        let mut paused = false;
        let mut wrap_sec = 0f64; // 循环偏移：pts = 文件内 pts + wrap_sec（跨循环连续）
        loop {
            // 命令优先（非阻塞）
            while let Ok(cmd) = rx.try_recv() {
                match cmd {
                    Cmd::Seek(t) => {
                        q.lock().unwrap().clear();
                        unsafe { ffi::vd_seek(vd, t) };
                        decoded_pts.store((t * 1e9) as u64, Ordering::Release);
                    }
                    Cmd::Pause => paused = true,
                    Cmd::Resume => paused = false,
                    Cmd::Eof => {
                        unsafe { ffi::vd_close(vd) };
                        alive.store(false, Ordering::Release);
                        return;
                    }
                }
            }
            if paused || !running.load(Ordering::Acquire) {
                std::thread::sleep(std::time::Duration::from_millis(5));
                continue;
            }
            // 队列深度限制（解码不超过 6 帧提前量）
            if q.lock().unwrap().len() >= 6 {
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            let mut pts = 0f64;
            let mut pb: *mut c_void = std::ptr::null_mut();
            let r = unsafe { ffi::vd_read(vd, &mut pts, &mut pb) };
            if r != 1 {
                // 文件尾：回绕重读（MR-1.1 循环语义；pts 跨循环连续）
                wrap_sec += seg;
                unsafe { ffi::vd_seek(vd, 0.0) };
                std::thread::sleep(std::time::Duration::from_millis(2));
                continue;
            }
            pts += wrap_sec;
            decoded_pts.store((pts * 1e9) as u64, Ordering::Release);
            q.lock().unwrap().push_back(Arc::new(DecodedFrame { pts, pb }));
        }
    }

    /// 取出 pts ≤ until 的最后一帧（中间帧丢弃=真实丢帧）
    pub fn latest_until(&self, until: f64) -> Option<Arc<DecodedFrame>> {
        let mut q = self.q.lock().unwrap();
        let mut keep: Option<Arc<DecodedFrame>> = None;
        while let Some(f) = q.front() {
            if f.pts <= until {
                let f = q.pop_front().unwrap();
                keep = Some(f);
            } else {
                break;
            }
        }
        keep
    }

    /// 当前队首帧（不消费）——preroll 判定用
    pub fn peek(&self) -> Option<Arc<DecodedFrame>> {
        self.q.lock().unwrap().front().cloned()
    }

    pub fn seek(&self, t: f64) {
        let _ = self.cmd_tx.send(Cmd::Seek(t));
    }
    pub fn pause(&self) {
        let _ = self.cmd_tx.send(Cmd::Pause);
    }
    pub fn resume(&self) {
        let _ = self.cmd_tx.send(Cmd::Resume);
    }
}

impl Drop for TrackDecoder {
    fn drop(&mut self) {
        let _ = self.cmd_tx.send(Cmd::Eof);
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(500);
        while self.alive.load(Ordering::Acquire) && std::time::Instant::now() < deadline {
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }
}
