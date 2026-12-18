// #2-T4：场景配置解析（fixtures/scenarios.json 唯一真源）
use serde::Deserialize;

#[derive(Deserialize, Clone)]
pub struct Video {
    #[allow(dead_code)]
    pub w: i32,
    #[allow(dead_code)]
    pub h: i32,
    pub fps: i32,
    pub segment_seconds: f64,
    #[allow(dead_code)]
    pub segments: i32,
    #[allow(dead_code)]
    pub loops: i32,
}

#[derive(Deserialize, Clone)]
pub struct Jump {
    pub seq: i32,
    pub track: i32,
    pub target_s: f64,
    #[allow(dead_code)]
    pub backward: bool,
    pub at_s: f64,
}

#[derive(Deserialize, Clone)]
pub struct ScrubStep {
    pub step: i32,
    pub at_ms: i64,
    pub target_s: f64,
}

#[derive(Deserialize, Clone)]
pub struct ScenarioDoc {
    pub video: Video,
    #[allow(dead_code)]
    pub s1: serde_json::Value,
    pub s2: S2,
    pub s3: S3,
}

#[derive(Deserialize, Clone)]
pub struct S2 {
    pub jumps: Vec<Jump>,
    pub total_s: f64,
}

#[derive(Deserialize, Clone)]
pub struct S3 {
    pub scrub: Vec<ScrubStep>,
    #[allow(dead_code)]
    pub injection_interval_ms: i32,
}

pub fn load(path: &str) -> Result<ScenarioDoc, String> {
    let data = std::fs::read(path).map_err(|e| format!("scenario read: {e}"))?;
    serde_json::from_slice(&data).map_err(|e| format!("scenario parse: {e}"))
}
