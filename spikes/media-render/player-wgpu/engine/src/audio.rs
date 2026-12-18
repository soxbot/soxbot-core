// #2-T4：音频输出 + 主时钟（MR-1.7：core audio 时钟；cpal 回调计数）
use crate::ffi;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

// SAFETY：AudioDemuxer 指针由 refill 线程独占
struct AdPtr(*mut ffi::AudioDemuxer);
unsafe impl Send for AdPtr {}
pub struct AudioClock {
    pub played_samples: Arc<AtomicU64>, // 已输出样本数（当前媒体时间线）
    ring: Arc<Mutex<VecDeque<i16>>>,
    stream: cpal::Stream,
    refill_stop: Arc<AtomicBool>,
    refill_handle: Option<std::thread::JoinHandle<()>>,
    refill_cmd: std::sync::mpsc::Sender<f64>, // seek 目标秒
}

impl AudioClock {
    pub fn new(default_url: &str) -> Result<Self, String> {
        let host = cpal::default_host();
        let dev = host
            .default_output_device()
            .ok_or("no output audio device")?;
        let cfg = dev.default_output_config().map_err(|e| e.to_string())?;
        if cfg.sample_rate() != 48_000 {
            return Err(format!(
                "output sample rate != 48000 (got {}); spike 要求 48k（MR-1.2 素材口径）",
                cfg.sample_rate()
            ));
        }
        let rate = cfg.sample_rate() as usize;
        let channels = cfg.channels() as usize;
        let ring: Arc<Mutex<VecDeque<i16>>> = Arc::new(Mutex::new(VecDeque::new()));
        let played = Arc::new(AtomicU64::new(0));

        // 填充线程（读 demuxer → ring）
        let (cmd_tx, cmd_rx) = std::sync::mpsc::channel::<f64>();
        let stop = Arc::new(AtomicBool::new(false));
        let (demux, _url0) = Self::open_demuxer(default_url)?;
        let refill = {
            let ring = ring.clone();
            let stop = stop.clone();
            let played = played.clone();
            let ad_ptr = AdPtr(demux);
            std::thread::Builder::new()
                .name("audio-refill".into())
                .spawn(move || {
                    Self::refill_loop(ad_ptr, ring, stop, played, cmd_rx);
                })
                .map_err(|e| format!("refill thread: {e}"))?
        };

        // cpal 输出流：回调从 ring 取（声道映射：立体声直取；其他声道数重复取模）
        let stream = {
            let ring = ring.clone();
            let played = played.clone();
            let err_fn = |e| eprintln!("[path2] audio stream error: {e}");
            let stream_config = cpal::StreamConfig {
                channels: channels as u16,
                sample_rate: 48_000,
                buffer_size: cpal::BufferSize::Default,
            };
            dev.build_output_stream(
                stream_config,
                move |data: &mut [i16], _: &cpal::OutputCallbackInfo| {
                    let mut r = ring.lock().unwrap();
                    let mut di = 0usize;
                    for frame in data.chunks_exact_mut(channels) {
                        for ch in frame.iter_mut() {
                            *ch = match r.pop_front() {
                                Some(s) => s,
                                None => {
                                    di = 1;
                                    0
                                }
                            };
                        }
                        if di == 1 {
                            // ring 空：整帧静音（时钟照走）
                        }
                    }
                    let frames = data.len() / channels;
                    played.fetch_add(frames as u64, Ordering::Release);
                },
                err_fn,
                None,
            )
            .map_err(|e| format!("output stream: {e}"))?
        };
        stream.play().map_err(|e| format!("stream play: {e}"))?;

        Ok(Self {
            played_samples: played,
            ring,
            stream,
            refill_stop: stop,
            refill_handle: Some(refill),
            refill_cmd: cmd_tx,
        })
    }

    fn refill_loop(
        ad: AdPtr,
        ring: Arc<Mutex<VecDeque<i16>>>,
        stop: Arc<AtomicBool>,
        played: Arc<AtomicU64>,
        cmd_rx: std::sync::mpsc::Receiver<f64>,
    ) {
        let AdPtr(mut ad) = ad;
        let mut buf = vec![0u8; 1 << 16];
        let mut pending_seek: Option<f64> = None;
        loop {
            if stop.load(Ordering::Acquire) {
                unsafe { ffi::ad_close(ad) };
                return;
            }
            if let Ok(t) = cmd_rx.try_recv() {
                pending_seek = Some(t);
            }
            if let Some(t) = pending_seek.take() {
                ring.lock().unwrap().clear();
                let sample_pos = (t * 48_000.0) as i64;
                unsafe { ffi::ad_seek_samples(ad, sample_pos) };
                played.store(sample_pos as u64, Ordering::Release);
            }
            let need = 1 << 15; // 保持 ≥32768 样本（i16）
            let len = {
                let mut r = ring.lock().unwrap();
                while r.len() < need {
                    let n = unsafe { ffi::ad_read(ad, buf.as_mut_ptr(), buf.len() as i32) };
                    if n <= 0 {
                        // 文件尾：回绕重读（MR-1.1 循环语义；时钟连续由 played 计数保证）
                        unsafe { ffi::ad_seek_samples(ad, 0) };
                        break;
                    }
                    let samples: Vec<i16> = buf[..n as usize]
                        .chunks_exact(2)
                        .map(|c| i16::from_le_bytes([c[0], c[1]]))
                        .collect();
                    for s in samples {
                        r.push_back(s);
                    }
                }
                r.len()
            };
            if len == 0 && pending_seek.is_none() {
                std::thread::sleep(std::time::Duration::from_millis(5));
            } else {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
        }
    }

    fn open_demuxer(url: &str) -> Result<(*mut ffi::AudioDemuxer, String), String> {
        let c = std::ffi::CString::new(url).map_err(|_| "url")?;
        let mut rate = 0i32;
        let mut ch = 0i32;
        let mut err = vec![0u8; 256];
        let ad = unsafe {
            ffi::ad_open(
                c.as_ptr(),
                &mut rate,
                &mut ch,
                err.as_mut_ptr() as *mut std::os::raw::c_char,
                256,
            )
        };
        if ad.is_null() {
            let end = err.iter().position(|&b| b == 0).unwrap_or(err.len());
            return Err(format!("ad_open: {}", String::from_utf8_lossy(&err[..end])));
        }
        Ok((ad, url.to_string()))
    }

    /// 主时钟：当前媒体时间（秒）
    pub fn now(&self) -> f64 {
        self.played_samples.load(Ordering::Acquire) as f64 / 48_000.0
    }

    /// seek：重置时钟到目标媒体位（refill 线程负责 reseek + 灌 ring）
    pub fn seek_to(&self, media_s: f64) {
        let _ = self.refill_cmd.send(media_s);
        self.played_samples
            .store((media_s * 48_000.0) as u64, Ordering::Release);
    }
}

impl Drop for AudioClock {
    fn drop(&mut self) {
        self.refill_stop.store(true, Ordering::Release);
        if let Some(h) = self.refill_handle.take() {
            let _ = h.join();
        }
        // stream drop = 停止
    }
}
