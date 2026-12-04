// #2-T4 路径(ii) engine：ffmpeg+VT 硬解 → CVPixelBuffer → IOSurface → wgpu 纹理 → CAMetalLayer surface
pub mod artifacts;
pub mod audio;
pub mod decoder;
pub mod engine;
pub mod ffi;
pub mod render;
pub mod scenario;

use engine::{Config, Engine};
use std::os::raw::{c_char, c_int, c_void};
use std::sync::Arc;

/// cfg JSON：{"scenario","name","sample_dir","assets_dir","s2_inj","s3_inj","layer":usize}
#[no_mangle]
pub extern "C" fn engine_new(cfg_json: *const c_char) -> *mut Engine {
    let Ok(s) = (unsafe { std::ffi::CStr::from_ptr(cfg_json) }).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(s) else {
        return std::ptr::null_mut();
    };
    let get = |k: &str| v[k].as_str().unwrap_or("").to_string();
    let cfg = Config {
        scenario_path: get("scenario"),
        scenario_name: get("name"),
        sample_dir: get("sample_dir"),
        assets_dir: get("assets_dir"),
        s2_injection: get("s2_inj"),
        s3_injection: get("s3_inj"),
        layer: v["layer"].as_u64().unwrap_or(0) as *mut c_void,
        refresh_hz: v["refresh_hz"].as_f64().unwrap_or(60.0),
        extra: v["surface"].as_object().cloned().unwrap_or_default(),
    };
    match Engine::new(cfg) {
        Ok(e) => Arc::into_raw(e) as *mut Engine,
        Err(err) => {
            engine::diag(&format!("[path2] engine_new error: {err}"));
            std::ptr::null_mut()
        }
    }
}

/// 返回 0=ok；非 0=失败（stderr 已带日志）
#[no_mangle]
pub extern "C" fn engine_start(e: *mut Engine) -> c_int {
    let arc = unsafe { Arc::from_raw(e) };
    let r = match arc.start() {
        Ok(()) => 0,
        Err(err) => {
            engine::diag(&format!("[path2] engine_start error: {err}"));
            -1
        }
    };
    std::mem::forget(arc);
    r
}

#[no_mangle]
pub extern "C" fn engine_signal(e: *mut Engine) {
    with_engine(e, |e| e.signal());
}

#[no_mangle]
pub extern "C" fn engine_key(e: *mut Engine, track: i64) {
    with_engine(e, |e| e.key(track));
}

#[no_mangle]
pub extern "C" fn engine_click(e: *mut Engine, x: f64, y: f64, w: f64) {
    with_engine(e, |e| e.pointer_click(x, y, w));
}

#[no_mangle]
pub extern "C" fn engine_drag_end(e: *mut Engine, x: f64, y: f64, w: f64) {
    with_engine(e, |e| e.pointer_drag_end(x, y, w));
}

/// 1=场景终态（host 收尾退出）
#[no_mangle]
pub extern "C" fn engine_done(e: *mut Engine) -> c_int {
    with_engine(e, |e| if e.is_done() { 1 } else { 0 })
}

/// S4 resize（定性走查用）：重配 surface 尺寸
#[no_mangle]
pub extern "C" fn engine_resize(e: *mut Engine, w: u32, h: u32) {
    with_engine(e, |e| e.resize(w, h));
}

#[no_mangle]
pub extern "C" fn engine_free(e: *mut Engine) {
    if e.is_null() {
        return;
    }
    unsafe {
        let _ = Arc::from_raw(e);
    }
}

fn with_engine<R>(e: *mut Engine, f: impl FnOnce(&Engine) -> R) -> R {
    let arc = unsafe { Arc::from_raw(e) };
    let r = f(&arc);
    std::mem::forget(arc);
    r
}
