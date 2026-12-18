// #2-T4：产物写出（契约与 mock_player.py 对齐；写盘经专用线程）
use std::fs::{File, OpenOptions};
use std::io::Write;
use std::os::raw::{c_char, c_int};
use std::path::PathBuf;
use std::sync::mpsc;

pub enum Msg {
    Frame(u64, String, u32), // presented_at_ns, logical_id, boundary
    SeekLine(Vec<String>),   // 单元素：契约 JSON 对象行 {"seq",...,"at_ns"}（T5-F2）
    Latency(serde_json::Value),
    Ready(serde_json::Value),
    Colorspace(serde_json::Value),
    Finish,
}

pub struct Artifacts {
    tx: mpsc::Sender<Msg>,
}

fn atomic_json(path: &PathBuf, v: &serde_json::Value) {
    let tmp = path.with_extension("json.tmp");
    if let Ok(d) = serde_json::to_vec_pretty(v) {
        if std::fs::write(&tmp, &d).is_ok() {
            let _ = std::fs::rename(&tmp, path); // rename(2) 原子覆盖
        }
    }
}

impl Artifacts {
    pub fn new(sample_dir: &str) -> Result<Self, String> {
        std::fs::create_dir_all(sample_dir).map_err(|e| format!("mkdir: {e}"))?;
        let dir = PathBuf::from(sample_dir);
        let (tx, rx) = mpsc::channel::<Msg>();
        let frames_path = dir.join("frames.csv");
        let seeks_path = dir.join("seeks.jsonl");
        let latency_path = dir.join("latency.jsonl");
        let ready_path = dir.join("ready.json");
        std::thread::Builder::new()
            .name("artifacts".into())
            .spawn(move || -> Option<()> {
                let mut frames: File = OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(true)
                    .open(&frames_path)
                    .ok()?;
                let _ = writeln!(frames, "presented_at_ns,logical_id,boundary");
                let mut seeks: Vec<String> = vec![];
                let mut latency: Vec<String> = vec![];
                let mut ready: serde_json::Map<String, serde_json::Value> = serde_json::Map::new();
                loop {
                    match rx.recv() {
                        Ok(Msg::Frame(ns, lid, b)) => {
                            let _ = writeln!(frames, "{ns},{lid},{b}");
                        }
                        Ok(Msg::SeekLine(f)) => seeks.push(f.join(",")),
                        Ok(Msg::Latency(v)) => {
                            if let Ok(s) = serde_json::to_string(&v) {
                                latency.push(s);
                            }
                        }
                        Ok(Msg::Ready(v)) => {
                            if let Some(m) = v.as_object() {
                                for (k, val) in m {
                                    ready.insert(k.clone(), val.clone());
                                }
                            }
                            atomic_json(&ready_path, &serde_json::Value::Object(ready.clone()));
                        }
                        Ok(Msg::Colorspace(v)) => {
                            let _ = std::fs::write(
                                dir.join("colorspace.json"),
                                serde_json::to_vec_pretty(&v).unwrap_or_default(),
                            );
                        }
                        Ok(Msg::Finish) | Err(_) => {
                            let _ = frames.flush();
                            if !seeks.is_empty() {
                                let _ = std::fs::write(
                                    &seeks_path,
                                    seeks.join("\n") + "\n",
                                );
                            }
                            if !latency.is_empty() {
                                let _ = std::fs::write(
                                    &latency_path,
                                    latency.join("\n") + "\n",
                                );
                            }
                            atomic_json(&ready_path, &serde_json::Value::Object(ready));
                            return None;
                        }
                    }
                }
            })
            .map_err(|e| format!("artifact thread: {e}"))?;
        Ok(Self { tx })
    }

    pub fn frame(&self, ns: u64, logical_id: &str, boundary: u32) {
        let _ = self.tx.send(Msg::Frame(ns, logical_id.into(), boundary));
    }
    pub fn seek_line(&self, seq: i64, track: i64, target_s: f64, at_ns: u64) {
        // T5-F2 修正：契约要求 JSON 对象行（与路径(i)/mock 对齐），非裸 CSV
        let _ = self.tx.send(Msg::SeekLine(vec![format!(
            "{{\"seq\":{seq},\"track\":{track},\"target_s\":{target_s:.3},\"at_ns\":{at_ns}}}"
        )]));
    }
    pub fn latency(&self, v: serde_json::Value) {
        let _ = self.tx.send(Msg::Latency(v));
    }
    pub fn ready(&self, v: serde_json::Value) {
        let _ = self.tx.send(Msg::Ready(v));
    }
    pub fn colorspace(&self, v: serde_json::Value) {
        let _ = self.tx.send(Msg::Colorspace(v));
    }
    pub fn finish(&self) {
        let _ = self.tx.send(Msg::Finish);
    }
}

pub fn now_ns() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

pub unsafe fn attachment(pb: crate::ffi::CVBufferRef, key: &str) -> Option<String> {
    let ck = std::ffi::CString::new(key).ok()?;
    let mut buf = [0u8; 256];
    let n = unsafe {
        crate::ffi::cvpb_attachment(
            pb,
            ck.as_ptr(),
            buf.as_mut_ptr() as *mut c_char,
            buf.len() as c_int,
        )
    };
    if n == 1 {
        let end = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
        Some(String::from_utf8_lossy(&buf[..end]).into_owned())
    } else {
        None
    }
}
