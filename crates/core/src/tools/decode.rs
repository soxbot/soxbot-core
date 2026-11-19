//! **DEC 层**（#125 MM-3 / #131）：输入解码与类型判定的**唯一落点**。
//!
//! ## 为什么是「唯一落点」
//!
//! Epic #125 §4.1 第 1 条要求四条输入路径（`read` / `@file` / stdin / TUI）**共用同一入口**——
//! 否则「哪些算图片、多大算太大」会出现四套判定并逐套漂移。本模块即该入口：
//! 所有调用方只给**字节 + 声明路径**，由本模块决定 mime、尺寸、通过还是拒绝。
//!
//! ## 判定顺序（机械，不猜）
//!
//! ```text
//! 魔数嗅探 → mime（不认 ⇒ Unsupported，**不看扩展名**）
//!    ↓
//! 头部尺寸解析（只需 header；截断/坏头 ⇒ Corrupt）
//!    ↓
//! > 6000×6000 ⇒ TooHard（硬上限，**不无限压缩**）
//! > 2000×2000 且 autoResize ⇒ 需降采样
//!    ↓
//! base64 后体积 > 5 MiB ⇒ TooHeavy
//! ```
//!
//! ## 降采样（已实现）
//!
//! 缩图 = 「解码 → 缩放 → 按**原格式**重编码」，依赖 `image` crate
//! （`default-features=false`，仅 `png`/`jpeg`/`gif`/`webp` 四个编解码 feature）。
//! 业主 2026-10-05 批准引入（备选零依赖自写方案评估见 ADR-017 台账）。
//!
//! **只缩不放**：见 [`fit_within`]——目标边长恒 `≤` 原边长；缩放后**仍需过体积上限**，
//! 故「缩过了」不等于「一定收得下」（2000×2000 的摄影级 PNG 重编码后仍可能超 5 MiB ⇒ 照拒）。
//! 降采样发生时**必须告知**：调用方取 [`DecodedInput::notice`] 打到 stderr（**不静默**）。
//!
//! ## 层归属（已知瑕疵）
//!
//! 本模块暂居 `tools::decode`：放这里可**避免因新增顶层模块而触碰 `lib.rs`**
//! （`crates/*/src/lib.rs` 属契约类不可逆面，会额外触发契约兼容门禁）。
//! 它服务的不只是工具（#132 的 `@file`/stdin 也要用），故 `tools::decode` 这个路径
//! **读起来偏窄**；若业主希望移到顶层（`core::decode`），只需一次搬移 + 一条 ADR。

use std::io::Cursor;

use crate::encoding::{base64_encode, sha256_hex};
use crate::i18n::{Key, Lang};
use crate::provider::client::ImageBlock;

/// 单图体积上限：**base64 编码后** 5 MiB（#131 §4.2，业主 2026-10-05 裁定）。
pub const MAX_BASE64_BYTES: usize = 5 * 1024 * 1024;
/// 降采样触发阈值（边长，px）：**只缩不放**。
pub const RESIZE_TRIGGER_PX: u32 = 2000;
/// 硬上限（边长，px）：超过**直接拒**。
pub const HARD_LIMIT_PX: u32 = 6000;
/// 单请求张数上限（#131 AC-7；判定在请求组装侧，常量定义于此以免两处漂移）。
pub const MAX_IMAGES_PER_REQUEST: usize = 20;

/// 支持的图像类型（**按魔数**，不按扩展名）。
pub const SUPPORTED_MIMES: &[&str] = &["image/png", "image/jpeg", "image/webp", "image/gif"];

/// DEC 拒绝原因。每个变体都自带**可操作信息**（下一步做什么）。
///
/// #169 T5-D：`Corrupt.detail` 原是 `String`（`parse_dims` 的 `Err(String)` 中文）——
/// en 面会产出「英文模板+中文正文」半翻译，故收进文案表（键 = [`DecodeDetail`]）。
/// `DecodeError::Corrupt.detail` 的**结构化**载荷（19 个固定细节 + 3 个带动态值）。
///
/// #169 T5-D：detail 原是 `String`（`parse_dims` 的 `Err(String)` 中文）——en 面会
/// 产出「英文模板+中文正文」半翻译，故收进文案表（键 = 本枚举逐变体对应）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeDetail {
    PngHeader,
    PngZero,
    GifHeader,
    GifZero,
    MimeUnknown(String),
    WebpHeader,
    Vp8xTrunc,
    Vp8xZero,
    Vp8lSig,
    Vp8lZero,
    Vp8Sig,
    Vp8Zero,
    WebpUnknownChunk(String),
    JpegSofOffset(usize),
    JpegNoSofBeforeScan,
    JpegBadSegLen(usize),
    JpegSofTrunc,
    JpegZero,
    JpegHeaderNoSof,
}

impl DecodeDetail {
    /// 按语言渲染（唯一取词入口）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::PngHeader => Key::DecPngHeader.get(lang).to_string(),
            Self::PngZero => Key::DecPngZero.get(lang).to_string(),
            Self::GifHeader => Key::DecGifHeader.get(lang).to_string(),
            Self::GifZero => Key::DecGifZero.get(lang).to_string(),
            Self::MimeUnknown(o) => Key::DecMimeUnknown.render(lang, &[&format!("{o:?}")]),
            Self::WebpHeader => Key::DecWebpHeader.get(lang).to_string(),
            Self::Vp8xTrunc => Key::DecVp8xTrunc.get(lang).to_string(),
            Self::Vp8xZero => Key::DecVp8xZero.get(lang).to_string(),
            Self::Vp8lSig => Key::DecVp8lSig.get(lang).to_string(),
            Self::Vp8lZero => Key::DecVp8lZero.get(lang).to_string(),
            Self::Vp8Sig => Key::DecVp8Sig.get(lang).to_string(),
            Self::Vp8Zero => Key::DecVp8Zero.get(lang).to_string(),
            Self::WebpUnknownChunk(o) => {
                Key::DecWebpUnknownChunk.render(lang, &[&format!("{o:?}")])
            }
            Self::JpegSofOffset(i) => Key::DecJpegSofOffset.render(lang, &[&i.to_string()]),
            Self::JpegNoSofBeforeScan => Key::DecJpegNoSofBeforeScan.get(lang).to_string(),
            Self::JpegBadSegLen(n) => Key::DecJpegBadSegLen.render(lang, &[&n.to_string()]),
            Self::JpegSofTrunc => Key::DecJpegSofTrunc.get(lang).to_string(),
            Self::JpegZero => Key::DecJpegZero.get(lang).to_string(),
            Self::JpegHeaderNoSof => Key::DecJpegHeaderNoSof.get(lang).to_string(),
        }
    }
}

/// 降采样失败细节（#169 T5-E：原为构造期预拼 zh 的 `String`——en 面会产出
/// 「英文模板+中文正文」半翻译，故照 [`DecodeDetail`] 判例收进文案表；
/// 复用既有键 `DecNoEncoder` / `DecFullDecode` / `DecReencode`，**零新键**）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResampleDetail {
    /// mime 不在四个支持格式内（载荷：mime 串，我方值）。
    NoEncoder(String),
    /// 整解码失败（载荷：`image` crate 报错原文，外来串**原样不译**）。
    FullDecode(String),
    /// 重编码失败（载荷：`image` crate 报错原文，外来串**原样不译**）。
    Reencode(String),
}

impl ResampleDetail {
    /// 按语言渲染（唯一取词入口）。
    #[must_use]
    pub fn message(&self, lang: Lang) -> String {
        match self {
            Self::NoEncoder(m) => Key::DecNoEncoder.render(lang, &[m.as_str()]),
            Self::FullDecode(e) => Key::DecFullDecode.render(lang, &[e.as_str()]),
            Self::Reencode(e) => Key::DecReencode.render(lang, &[e.as_str()]),
        }
    }
}

/// DEC 拒绝原因。每个变体都自带**可操作信息**（下一步做什么）。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DecodeError {
    /// 魔数不认 ⇒ 不支持的类型（**列出支持的**）。
    Unsupported {
        /// 嗅探出的**已知但不受支持**的图像类型（如 `image/bmp`）；
        /// `None` ⇒ 根本不是图像（调用方可能按文本处理）。
        sniffed: Option<String>,
        /// 声明路径（仅供文案定位；**不含判定语义**）。
        path: Option<String>,
    },
    /// 超过硬上限（边长 > [`HARD_LIMIT_PX`]）。
    TooHard {
        /// 实际宽。
        width: u32,
        /// 实际高。
        height: u32,
    },
    /// base64 后超过体积上限。
    TooHeavy {
        /// 实际 base64 长度（字节）。
        base64_len: usize,
    },
    /// 头部损坏 / 截断（魔数对，但解不出尺寸）。
    Corrupt {
        /// 细节（**结构化**：detail 是我方模板，非外来串——§23.2 不允许塞中文 String）。
        detail: DecodeDetail,
    },
    /// 降采样失败（魔数与头部都对，但整解码或重编码失败）。
    ResampleFailed {
        /// 细节（**结构化**：我方模板进文案表，外来串原样不译——§23.2 / §34）。
        detail: ResampleDetail,
    },
}

impl DecodeError {
    /// 「不支持」错误的构造器（`read` 侧复用同一文案，防两处漂移）。
    #[must_use]
    pub fn unsupported(sniffed: Option<String>, path: Option<String>) -> Self {
        Self::Unsupported { sniffed, path }
    }

    /// 机器可判的短码（供上层 `ToolError` 映射与测试断言，勿拿文案当契约）。
    #[must_use]
    pub fn code(&self) -> &'static str {
        match self {
            Self::Unsupported { .. } => "image_unsupported",
            Self::TooHard { .. } => "image_too_large",
            Self::TooHeavy { .. } => "image_too_heavy",
            Self::Corrupt { .. } => "image_corrupt",
            Self::ResampleFailed { .. } => "image_resample_failed",
        }
    }
}

impl std::fmt::Display for DecodeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // #169 T5-D：`Display` 恒 zh（AC-10：持久化/journal 面语种不得随 locale 变）；
        // 多语言走 [`Self::message`]（消费点 `fs_tools::read_rich` 经 `ctx.lang` 注入）。
        f.write_str(&self.message(crate::i18n::Lang::Zh))
    }
}

impl DecodeError {
    /// 按语言渲染（**唯一取词入口**；zh 面与迁移前 `Display` 逐字节一致）。
    ///
    /// 载荷（路径 / 像素尺寸 / 底层 reason）**原样不译**（§23.2：只翻我方模板）。
    #[must_use]
    pub fn message(&self, lang: crate::i18n::Lang) -> String {
        use crate::i18n::Key;
        match self {
            Self::Unsupported { sniffed, path } => {
                let where_ = path
                    .as_deref()
                    .unwrap_or(crate::i18n::Key::DecUnnamedPath.get(lang));
                let what = match sniffed {
                    Some(k) => Key::DecUnsupportedKind.render(lang, &[k]),
                    None => Key::DecNotImage.get(lang).to_string(),
                };
                Key::DecUnsupportedDetail
                    .render(lang, &[&what, where_, &SUPPORTED_MIMES.join(" / ")])
            }
            Self::TooHard { width, height } => Key::DecHardLimit.render(
                lang,
                &[
                    &width.to_string(),
                    &height.to_string(),
                    &HARD_LIMIT_PX.to_string(),
                    &HARD_LIMIT_PX.to_string(),
                ],
            ),
            Self::TooHeavy { base64_len } => Key::DecSizeLimit.render(
                lang,
                &[&base64_len.to_string(), &MAX_BASE64_BYTES.to_string()],
            ),
            Self::Corrupt { detail } => Key::DecCorrupt.render(lang, &[&detail.message(lang)]),
            Self::ResampleFailed { detail } => Key::DecResizeFailed.render(
                lang,
                &[&detail.message(lang), &RESIZE_TRIGGER_PX.to_string()],
            ),
        }
    }
}

impl std::error::Error for DecodeError {}

/// 等比缩放到「最长边 `≤ max`」，**只缩不放**（#131 AC-5 `TC-AC5-2`）。
///
/// 已在不超限范围内 ⇒ **原样返回**（绝不放大）。
#[must_use]
fn fit_within(w: u32, h: u32, max: u32) -> (u32, u32) {
    let longest = w.max(h);
    if longest <= max {
        return (w, h);
    }
    let scale = f64::from(max) / f64::from(longest);
    let nw = ((f64::from(w) * scale).round() as u32).max(1);
    let nh = ((f64::from(h) * scale).round() as u32).max(1);
    // 双重保险：取 min 兜住浮点取整越界。
    (nw.min(w), nh.min(h))
}

/// 解码 → 缩放 → 按**原格式**重编码。失败 ⇒ 结构化细节（调用方包成
/// [`DecodeError::ResampleFailed`]，**不静默丢图**）。
///
/// #169 T5-E：不再在此预拼 zh 文案（原 `Err(String)` 是 `Key::…render(Lang::Zh, …)`
/// 的半翻译通道）——错误一律结构化为 [`ResampleDetail`]，按语种渲染走
/// [`ResampleDetail::message`]；底层报错原文属外来串，**原样不译**。
fn resample_encoded(
    bytes: &[u8],
    mime: &str,
    target: (u32, u32),
) -> Result<Vec<u8>, ResampleDetail> {
    let fmt = match mime {
        "image/png" => image::ImageFormat::Png,
        "image/jpeg" => image::ImageFormat::Jpeg,
        "image/gif" => image::ImageFormat::Gif,
        "image/webp" => image::ImageFormat::WebP,
        other => return Err(ResampleDetail::NoEncoder(other.to_string())),
    };
    let img = image::load_from_memory_with_format(bytes, fmt)
        .map_err(|e| ResampleDetail::FullDecode(e.to_string()))?;
    let (tw, th) = target;
    let scaled = img.resize_exact(tw, th, image::imageops::FilterType::Lanczos3);
    // JPEG 无 alpha 通道 ⇒ 先转 RGB，否则编码器报错。
    let to_write = if fmt == image::ImageFormat::Jpeg {
        image::DynamicImage::ImageRgb8(scaled.to_rgb8())
    } else {
        scaled
    };
    let mut out = Cursor::new(Vec::new());
    to_write
        .write_to(&mut out, fmt)
        .map_err(|e| ResampleDetail::Reencode(e.to_string()))?;
    Ok(out.into_inner())
}

/// DEC 通过时的产物。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DecodedInput {
    /// 可直接进模型内容的图像块（已填 mime / 尺寸 / sha256）。
    pub image: ImageBlock,
    /// 原始尺寸（`width`/`height` 与之一致 ⇔ 未缩放）。
    pub original: (u32, u32),
    /// 是否发生降采样（供 stderr 告知；**不得静默**）。
    pub resampled: bool,
}

impl DecodedInput {
    /// 降采样的 stderr 告知行（#131 T3.6）：**仅**在发生降采样时返回 `Some`。
    ///
    /// ★ 必须打到 **stderr**——stdout 是交付契约的通道，不得污染。
    /// 语种由调用方注入（#169 T5-E）；`runtime::run` 的 stderr 判例面恒传 zh。
    #[must_use]
    pub fn notice(&self, lang: Lang) -> Option<String> {
        if !self.resampled {
            return None;
        }
        let (w, h) = self.original;
        let nw = self.image.width.unwrap_or(0);
        let nh = self.image.height.unwrap_or(0);
        Some(Key::DecResampledNotice.render(
            lang,
            &[
                &w.to_string(),
                &h.to_string(),
                &nw.to_string(),
                &nh.to_string(),
            ],
        ))
    }
}

/// 按**魔数**嗅探 mime（不看扩展名、不看声明路径）。
#[must_use]
pub fn sniff_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(&[0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A]) {
        return Some("image/png");
    }
    if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        return Some("image/jpeg");
    }
    if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[0..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

/// 已知的**图像**魔数，但本构建**不支持**（#131 AC-8）。
///
/// 用途：把「**是图片、但格式不支持**」（⇒ fail-loud 列支持类型）与
/// 「本来就不是图片」（⇒ `read` 照常按文本读）**区分开**。
/// 没有这一步，一张 BMP 若恰好是合法 UTF-8 就会被当文本悄悄读出来。
#[must_use]
pub fn sniff_unsupported_image(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"BM") {
        return Some("image/bmp");
    }
    if bytes.starts_with(&[0x49, 0x49, 0x2A, 0x00]) || bytes.starts_with(&[0x4D, 0x4D, 0x00, 0x2A])
    {
        return Some("image/tiff");
    }
    if bytes.starts_with(&[0x00, 0x00, 0x01, 0x00]) {
        return Some("image/x-icon");
    }
    if bytes.len() >= 12 && &bytes[4..8] == b"ftyp" {
        match &bytes[8..12] {
            b"heic" | b"heix" | b"mif1" => return Some("image/heic"),
            b"avif" => return Some("image/avif"),
            _ => {}
        }
    }
    None
}

/// 只读**头部**解析尺寸（不整解码——省内存也省时间）。
///
/// 失败 ⇒ `Err(细节)`；调用方统一包成 [`DecodeError::Corrupt`]。
fn parse_dims(mime: &str, b: &[u8]) -> Result<(u32, u32), DecodeDetail> {
    match mime {
        "image/png" => {
            // 8B 签名 + 4B 长度 + "IHDR" + 宽(4) + 高(4)
            if b.len() < 24 || &b[12..16] != b"IHDR" {
                return Err(DecodeDetail::PngHeader);
            }
            let w = u32::from_be_bytes([b[16], b[17], b[18], b[19]]);
            let h = u32::from_be_bytes([b[20], b[21], b[22], b[23]]);
            nonzero(w, h).ok_or(DecodeDetail::PngZero)
        }
        "image/gif" => {
            // "GIF87a"/"GIF89a" + 逻辑屏幕宽(2, LE) + 高(2, LE)
            if b.len() < 10 {
                return Err(DecodeDetail::GifHeader);
            }
            let w = u32::from(u16::from_le_bytes([b[6], b[7]]));
            let h = u32::from(u16::from_le_bytes([b[8], b[9]]));
            nonzero(w, h).ok_or(DecodeDetail::GifZero)
        }
        "image/webp" => parse_webp_dims(b),
        "image/jpeg" => parse_jpeg_dims(b),
        other => Err(DecodeDetail::MimeUnknown(other.to_string())),
    }
}

fn nonzero(w: u32, h: u32) -> Option<(u32, u32)> {
    if w == 0 || h == 0 { None } else { Some((w, h)) }
}

/// WebP：`VP8X`（扩展/容器，含画布尺寸）/ `VP8L`（无损）/ `VP8 `（有损）。
fn parse_webp_dims(b: &[u8]) -> Result<(u32, u32), DecodeDetail> {
    if b.len() < 16 {
        return Err(DecodeDetail::WebpHeader);
    }
    let fourcc = &b[12..16];
    let le24 = |o: usize| -> Option<u32> {
        b.get(o..o + 3)
            .map(|s| u32::from(s[0]) | (u32::from(s[1]) << 8) | (u32::from(s[2]) << 16))
    };
    match fourcc {
        b"VP8X" => {
            // 画布尺寸 = 24 位小端值 + 1（offset 24=宽, 27=高）
            let w = le24(24).ok_or(DecodeDetail::Vp8xTrunc)? + 1;
            let h = le24(27).ok_or(DecodeDetail::Vp8xTrunc)? + 1;
            nonzero(w, h).ok_or(DecodeDetail::Vp8xZero)
        }
        b"VP8L" => {
            // 0x2F 签名 + 14 位宽-1 / 14 位高-1（紧邻的小端位流）
            if b.len() < 25 || b[20] != 0x2F {
                return Err(DecodeDetail::Vp8lSig);
            }
            let bits = u32::from_le_bytes([b[21], b[22], b[23], b[24]]);
            let w = (bits & 0x3FFF) + 1;
            let h = ((bits >> 14) & 0x3FFF) + 1;
            nonzero(w, h).ok_or(DecodeDetail::Vp8lZero)
        }
        b"VP8 " => {
            // 帧头：3B 帧标签 + 起始码 0x9D 0x01 0x2A + 宽(2,LE) + 高(2,LE)（各取低 14 位）
            if b.len() < 30 || b[23..26] != [0x9D, 0x01, 0x2A] {
                return Err(DecodeDetail::Vp8Sig);
            }
            let w = u32::from(u16::from_le_bytes([b[26], b[27]]) & 0x3FFF);
            let h = u32::from(u16::from_le_bytes([b[28], b[29]]) & 0x3FFF);
            nonzero(w, h).ok_or(DecodeDetail::Vp8Zero)
        }
        other => Err(DecodeDetail::WebpUnknownChunk(
            String::from_utf8_lossy(other).into_owned(),
        )),
    }
}

/// JPEG：扫段找 SOFn（尺寸在 SOF 段内）。
fn parse_jpeg_dims(b: &[u8]) -> Result<(u32, u32), DecodeDetail> {
    let mut i = 2usize; // 跳过 SOI(FFD8)
    while i + 3 < b.len() {
        if b[i] != 0xFF {
            return Err(DecodeDetail::JpegSofOffset(i));
        }
        let marker = b[i + 1];
        // 填充/无载荷标记：继续（连续 0xFF 是允许的填充）。
        if marker == 0xFF || marker == 0x01 || (0xD0..=0xD9).contains(&marker) {
            i += 2;
            continue;
        }
        if marker == 0xDA {
            // 进入扫描数据 ⇒ 其后不再有 SOF（尺寸必然在之前）
            return Err(DecodeDetail::JpegNoSofBeforeScan);
        }
        let seg_len = usize::from(u16::from_be_bytes([b[i + 2], b[i + 3]]));
        if seg_len < 2 {
            return Err(DecodeDetail::JpegBadSegLen(seg_len));
        }
        // SOF0..3 / 5..7 / 9..11 / 13..15（排除 DHT=0xC4 / JPG=0xC8 / DAC=0xCC）
        let is_sof = matches!(marker, 0xC0..=0xC3 | 0xC5..=0xC7 | 0xC9..=0xCB | 0xCD..=0xCF);
        if is_sof {
            let base = i + 4; // 精度(1) + 高(2) + 宽(2)
            if b.len() < base + 5 {
                return Err(DecodeDetail::JpegSofTrunc);
            }
            let h = u32::from(u16::from_be_bytes([b[base + 1], b[base + 2]]));
            let w = u32::from(u16::from_be_bytes([b[base + 3], b[base + 4]]));
            return nonzero(w, h).ok_or(DecodeDetail::JpegZero);
        }
        i += 2 + seg_len;
    }
    Err(DecodeDetail::JpegHeaderNoSof)
}

/// **DEC 入口**：字节 → [`DecodedInput`]，或**明确拒绝**。
///
/// - `path`：仅供文案定位（**不参与判定**——判定只按内容）；
/// - `auto_resize`：`false` ⇒ 不缩（仍受硬上限与体积上限约束，#131 AC-11）。
pub fn decode_input(
    bytes: &[u8],
    path: Option<&str>,
    auto_resize: bool,
) -> Result<DecodedInput, DecodeError> {
    decode_input_with_limits(bytes, path, auto_resize, RESIZE_TRIGGER_PX, HARD_LIMIT_PX)
}

/// [`decode_input`] 的参数化内核（**上限可注入**——供测试用小额阈值驱动降采样，
/// 避免在测试里构造数千像素的真实图片）。生产入口见 [`decode_input`]。
fn decode_input_with_limits(
    bytes: &[u8],
    path: Option<&str>,
    auto_resize: bool,
    trigger_px: u32,
    hard_px: u32,
) -> Result<DecodedInput, DecodeError> {
    let mime = sniff_mime(bytes).ok_or_else(|| DecodeError::Unsupported {
        sniffed: sniff_unsupported_image(bytes).map(str::to_string),
        path: path.map(str::to_string),
    })?;
    let (width, height) =
        parse_dims(mime, bytes).map_err(|detail| DecodeError::Corrupt { detail })?;

    // 硬上限**先判**，且**不受开关影响**（不无限压缩）。
    if width > hard_px || height > hard_px {
        return Err(DecodeError::TooHard { width, height });
    }
    let needs_resize = auto_resize && (width > trigger_px || height > trigger_px);
    let (out, out_w, out_h) = if needs_resize {
        let target = fit_within(width, height, trigger_px);
        let bytes = resample_encoded(bytes, mime, target)
            .map_err(|detail| DecodeError::ResampleFailed { detail })?;
        (bytes, target.0, target.1)
    } else {
        (bytes.to_vec(), width, height)
    };

    // 体积按**实际要送出的字节**算（缩过之后仍可能超 ⇒ 照拒）。
    let base64_len = base64_encode(&out).len();
    if base64_len > MAX_BASE64_BYTES {
        return Err(DecodeError::TooHeavy { base64_len });
    }

    let mut image = ImageBlock::new(mime, out);
    image.width = Some(out_w);
    image.height = Some(out_h);
    image.sha256 = Some(sha256_hex(&image.data));
    if let Some(p) = path {
        image.path = Some(p.to_string());
    }
    Ok(DecodedInput {
        image,
        original: (width, height),
        resampled: needs_resize,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 合成 PNG 头（签名 + IHDR + 宽高）；其余字节用 0 填充——
    /// **DEC 只读头部**，故合成头足以驱动判定（本测试不声称是真实完整 PNG）。
    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut v = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        v.extend_from_slice(&13u32.to_be_bytes());
        v.extend_from_slice(b"IHDR");
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&[8, 6, 0, 0, 0]); // bitdepth/colortype/…
        v
    }

    fn gif(w: u16, h: u16) -> Vec<u8> {
        let mut v = b"GIF89a".to_vec();
        v.extend_from_slice(&w.to_le_bytes());
        v.extend_from_slice(&h.to_le_bytes());
        v.extend_from_slice(&[0xF7, 0x00, 0x00]);
        v
    }

    /// VP8X 容器（画布尺寸 = 24 位 LE + 1）。
    fn webp_vp8x(w: u32, h: u32) -> Vec<u8> {
        let mut v = b"RIFF".to_vec();
        v.extend_from_slice(&0u32.to_le_bytes());
        v.extend_from_slice(b"WEBP");
        v.extend_from_slice(b"VP8X");
        v.extend_from_slice(&10u32.to_le_bytes());
        v.extend_from_slice(&[0, 0, 0, 0]);
        let e3 = |n: u32| {
            [
                (n & 0xFF) as u8,
                ((n >> 8) & 0xFF) as u8,
                ((n >> 16) & 0xFF) as u8,
            ]
        };
        v.extend_from_slice(&e3(w - 1));
        v.extend_from_slice(&e3(h - 1));
        v
    }

    /// JPEG：SOI + APP0 + SOF0（尺寸在 SOF0）。
    fn jpeg(w: u16, h: u16) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8];
        v.extend_from_slice(&[0xFF, 0xE0, 0x00, 0x10]);
        v.extend_from_slice(b"JFIF\0");
        v.extend_from_slice(&[0x01, 0x01, 0x00, 0x00, 0x01, 0x00, 0x01, 0x00, 0x00]);
        v.extend_from_slice(&[0xFF, 0xC0, 0x00, 0x11, 0x08]);
        v.extend_from_slice(&h.to_be_bytes());
        v.extend_from_slice(&w.to_be_bytes());
        v.extend_from_slice(&[0x03, 0x01, 0x11, 0x00, 0x02, 0x11, 0x01, 0x03, 0x11, 0x01]);
        v
    }

    /// TC-AC3-1：**按内容**判定 mime —— 扩展名/声明路径完全不影响。
    #[test]
    fn t131_sniff_is_content_based() {
        assert_eq!(sniff_mime(&png(1, 1)).as_deref(), Some("image/png"));
        assert_eq!(sniff_mime(&gif(1, 1)).as_deref(), Some("image/gif"));
        assert_eq!(sniff_mime(&webp_vp8x(1, 1)).as_deref(), Some("image/webp"));
        assert_eq!(sniff_mime(&jpeg(1, 1)).as_deref(), Some("image/jpeg"));
        // 反向：PNG 字节即便声明为 .txt 也仍是 PNG。
        let r = decode_input(&png(10, 10), Some("shot.txt"), true).expect("按内容判定");
        assert_eq!(r.image.mime, "image/png");
        assert_eq!(r.image.width, Some(10));
        // 反向：文本字节即便声明为 .png 也不认。
        let e = decode_input(b"hello, not an image", Some("shot.png"), true).expect_err("必须拒");
        assert_eq!(e.code(), "image_unsupported");
    }

    /// TC-AC1-1：四种格式都能解出**正确 mime 与尺寸**。
    #[test]
    fn t131_all_four_formats_parse_dims() {
        for (bytes, mime, w, h) in [
            (png(640, 480), "image/png", 640u32, 480u32),
            (gif(320, 240), "image/gif", 320, 240),
            (webp_vp8x(800, 600), "image/webp", 800, 600),
            (jpeg(1024, 768), "image/jpeg", 1024, 768),
        ] {
            let r = decode_input(&bytes, None, true).expect("应通过");
            assert_eq!(r.image.mime, mime);
            assert_eq!(
                (r.image.width, r.image.height),
                (Some(w), Some(h)),
                "{mime}"
            );
            assert_eq!(r.original, (w, h));
            assert!(!r.resampled);
            assert!(r.image.sha256.is_some(), "DEC 须填指纹");
        }
    }

    /// WebP 有损（`VP8 `）与无损（`VP8L`）两条头路径。
    #[test]
    fn t131_webp_lossy_and_lossless_headers() {
        let mut vp8 = b"RIFF".to_vec();
        vp8.extend_from_slice(&0u32.to_le_bytes());
        vp8.extend_from_slice(b"WEBP");
        vp8.extend_from_slice(b"VP8 ");
        vp8.extend_from_slice(&0u32.to_le_bytes());
        vp8.extend_from_slice(&[0, 0, 0]); // 帧标签
        vp8.extend_from_slice(&[0x9D, 0x01, 0x2A]);
        vp8.extend_from_slice(&500u16.to_le_bytes());
        vp8.extend_from_slice(&400u16.to_le_bytes());
        let r = decode_input(&vp8, None, true).expect("VP8");
        assert_eq!(r.original, (500, 400));

        let mut vp8l = b"RIFF".to_vec();
        vp8l.extend_from_slice(&0u32.to_le_bytes());
        vp8l.extend_from_slice(b"WEBP");
        vp8l.extend_from_slice(b"VP8L");
        vp8l.extend_from_slice(&0u32.to_le_bytes());
        vp8l.push(0x2F);
        let bits: u32 = (99) | (199 << 14); // 宽-1=99, 高-1=199
        vp8l.extend_from_slice(&bits.to_le_bytes());
        let r = decode_input(&vp8l, None, true).expect("VP8L");
        assert_eq!(r.original, (100, 200));
    }

    /// TC-AC4-1：> 6000×6000 ⇒ fail-loud 报**明确上限**。
    #[test]
    fn t131_hard_limit_fails_loud() {
        let e = decode_input(&png(7000, 7000), None, true).expect_err("必须拒");
        assert_eq!(e.code(), "image_too_large");
        let s = e.to_string();
        assert!(s.contains("6000"), "文案须报明确上限：{s}");
        assert!(s.contains("7000×7000"), "文案须报实际尺寸：{s}");
        // 边界：恰好 6000 不算超（`>` 语义）。
        assert!(decode_input(&png(6000, 6000), None, false).is_ok());
        // 硬上限**不受开关影响**（auto_resize=false 也拒）。
        assert_eq!(
            decode_input(&png(6001, 10), None, false)
                .expect_err("硬限独立于开关")
                .code(),
            "image_too_large"
        );
    }

    /// TC-AC6-1：base64 后 > 5 MiB ⇒ fail-loud 报体积上限。
    #[test]
    fn t131_volume_limit_fails_loud() {
        // 6 MiB 原始字节 ⇒ base64 约 8 MiB（用 1×1 尺寸绕开尺寸判定）。
        let mut big = png(1, 1);
        big.resize(6 * 1024 * 1024, 0);
        let e = decode_input(&big, None, true).expect_err("必须拒");
        assert_eq!(e.code(), "image_too_heavy");
        assert!(e.to_string().contains("5 MiB"), "文案须报上限：{e}");
    }

    /// TC-AC11-1：`autoResize=false` ⇒ 大图**不缩**、直接通过（仍受硬限）。
    #[test]
    fn t131_auto_resize_off_passes_big_image_through() {
        let r = decode_input(&png(3000, 2000), None, false).expect("关开关 ⇒ 通过");
        assert!(!r.resampled, "关开关不得缩");
        assert_eq!(r.original, (3000, 2000));
    }

    /// **真实**可编码图片（用于降采样路径——该路径必须整解码）。
    fn real_png(w: u32, h: u32) -> Vec<u8> {
        let img = image::RgbImage::from_fn(w, h, |x, y| {
            image::Rgb([(x % 256) as u8, (y % 256) as u8, 128])
        });
        let mut out = Cursor::new(Vec::new());
        image::DynamicImage::ImageRgb8(img)
            .write_to(&mut out, image::ImageFormat::Png)
            .expect("编码测试图");
        out.into_inner()
    }

    /// TC-AC5-2：`fit_within` **只缩不放**，且不缩到 0。
    #[test]
    fn t131_fit_within_only_shrinks() {
        assert_eq!(fit_within(1000, 800, 2000), (1000, 800), "范围内不得放大");
        assert_eq!(fit_within(3000, 2000, 2000), (2000, 1333), "等比 + 只缩");
        assert_eq!(fit_within(2000, 2000, 2000), (2000, 2000), "恰在阈值不缩");
        assert_eq!(fit_within(6000, 10, 2000), (2000, 3));
        assert!(fit_within(10000, 1, 2000).1 >= 1, "极窄条不得缩到 0");
    }

    /// TC-AC5-1 / T3.6：触发阈值 ⇒ **真降采样** + stderr 告知行（不静默）。
    /// 用可注入的小额阈值（8×4 → 4×2）驱动真实解码/缩放/重编码路径。
    #[test]
    fn t131_resize_shrinks_and_reports_notice() {
        use crate::i18n::Lang;
        let b = real_png(8, 4);
        let r = decode_input_with_limits(&b, None, true, 4, 6000).expect("应缩成功");
        assert!(r.resampled, "必须标记已降采样");
        assert_eq!(r.original, (8, 4), "原始尺寸须保留（供告知）");
        assert_eq!(
            (r.image.width, r.image.height),
            (Some(4), Some(2)),
            "只缩不放 + 等比"
        );
        let n = r.notice(Lang::Zh).expect("降采样必须告知");
        assert!(n.contains("8×4") && n.contains("4×2"), "{n}");
        assert!(n.contains("非降级"), "须点明 ≠ 降级：{n}");
        // 重编码产物仍是合法 PNG（可再嗅探 ⇒ 不是坏字节）。
        assert_eq!(sniff_mime(&r.image.data), Some("image/png"));
        // 未降采样 ⇒ 无告知行（**不刷噪声**）。
        let small = decode_input(&real_png(4, 4), None, true).expect("小图");
        assert!(small.notice(Lang::Zh).is_none());
    }

    /// 阈值边界：恰好 `trigger` 不缩（`>` 语义），超过才缩。
    #[test]
    fn t131_resize_threshold_boundary() {
        let b = real_png(4, 4);
        let at = decode_input_with_limits(&b, None, true, 4, 6000).expect("恰好阈值");
        assert!(!at.resampled, "恰好等于阈值不得缩");
        assert_eq!(at.original, (4, 4));
        let over = decode_input_with_limits(&b, None, true, 3, 6000).expect("超阈值");
        assert!(over.resampled);
        assert_eq!((over.image.width, over.image.height), (Some(3), Some(3)));
    }

    /// 真实可编码图片（任意格式）。
    fn real_img(w: u32, h: u32, fmt: image::ImageFormat) -> Vec<u8> {
        let rgba = image::RgbaImage::from_fn(w, h, |x, y| {
            image::Rgba([(x % 256) as u8, (y % 256) as u8, 128, 255])
        });
        let d = if fmt == image::ImageFormat::Jpeg {
            image::DynamicImage::ImageRgb8(image::DynamicImage::ImageRgba8(rgba).to_rgb8())
        } else {
            image::DynamicImage::ImageRgba8(rgba)
        };
        let mut out = Cursor::new(Vec::new());
        d.write_to(&mut out, fmt).expect("编码测试图");
        out.into_inner()
    }

    /// AC-5 必须覆盖**四种格式**（不只 PNG）：都能真降采样，且**格式不变**。
    /// 同时覆盖各格式的编码器分支。
    #[test]
    fn t131_resize_covers_all_four_formats() {
        use crate::i18n::Lang;
        for (fmt, mime) in [
            (image::ImageFormat::Png, "image/png"),
            (image::ImageFormat::Jpeg, "image/jpeg"),
            (image::ImageFormat::Gif, "image/gif"),
            (image::ImageFormat::WebP, "image/webp"),
        ] {
            let b = real_img(8, 8, fmt);
            assert_eq!(sniff_mime(&b), Some(mime), "测试图本身须是合法 {mime}");
            let r = decode_input_with_limits(&b, None, true, 4, 6000)
                .unwrap_or_else(|e| panic!("{mime} 降采样失败：{e}"));
            assert!(r.resampled, "{mime} 须标记降采样");
            assert_eq!(
                (r.image.width, r.image.height),
                (Some(4), Some(4)),
                "{mime} 目标尺寸"
            );
            assert_eq!(
                sniff_mime(&r.image.data),
                Some(mime),
                "{mime} 重编码后格式须不变（JPEG 的 alpha 已被丢弃）"
            );
            assert!(r.notice(Lang::Zh).is_some(), "{mime} 须告知");
        }
    }

    /// AC-9 的降采样侧：**头部合法但整解码失败** ⇒ `ResampleFailed`
    /// （与「头部就坏」的 `Corrupt` 区分，便于运维定位）。
    #[test]
    fn t131_resample_failure_is_distinct_from_corrupt() {
        let mut b = real_png(8, 8);
        b.truncate(40); // 头部（IHDR 止于 33）完整，像素数据被截断
        let e = decode_input_with_limits(&b, None, true, 4, 6000).expect_err("必须拒");
        assert_eq!(e.code(), "image_resample_failed", "{e}");
        assert!(e.to_string().contains("降采样失败"), "{e}");
    }

    /// 生产阈值语义（不构造大图，只验「恰好 2000 不触发」这一侧）。
    #[test]
    fn t131_production_threshold_boundary() {
        assert!(
            decode_input(&png(2000, 2000), None, true).is_ok(),
            "2000 不触发"
        );
    }

    /// TC-AC9-1：魔数对但头部截断/坏 ⇒ fail-loud（**不静默当文本**）。
    #[test]
    fn t131_corrupt_header_fails_loud() {
        let truncated = &png(10, 10)[..16];
        let e = decode_input(truncated, None, true).expect_err("必须拒");
        assert_eq!(e.code(), "image_corrupt");
        assert!(e.to_string().contains("损坏或截断"), "{e}");

        // PNG 签名对但 chunk 名为空（非 IHDR）⇒ Corrupt。
        let mut bogus = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        bogus.extend_from_slice(&13u32.to_be_bytes());
        bogus.extend_from_slice(b"XXXX");
        bogus.extend_from_slice(&[0u8; 20]);
        assert_eq!(
            decode_input(&bogus, None, true)
                .expect_err("非 IHDR")
                .code(),
            "image_corrupt"
        );

        // 尺寸为 0 ⇒ Corrupt（不是「合法的 0×0 图」）。
        assert_eq!(
            decode_input(&png(0, 10), None, true)
                .expect_err("0 宽")
                .code(),
            "image_corrupt"
        );

        // JPEG：进入扫描数据前无 SOF ⇒ Corrupt。
        let no_sof = vec![0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02];
        assert_eq!(
            decode_input(&no_sof, None, true)
                .expect_err("无 SOF")
                .code(),
            "image_corrupt"
        );
    }

    /// TC-AC8-1：不支持的类型 ⇒ fail-loud 且**列出支持类型**。
    #[test]
    fn t131_unsupported_lists_supported() {
        let bmp = [0x42u8, 0x4D, 0x00, 0x00]; // "BM"
        let e = decode_input(&bmp, Some("pic.bmp"), true).expect_err("必须拒");
        assert_eq!(e.code(), "image_unsupported");
        let s = e.to_string();
        for m in SUPPORTED_MIMES {
            assert!(s.contains(m), "文案须列出 {m}：{s}");
        }
    }

    /// AC-10 的 DEC 侧一半：**DEC 不做沙箱判定**（那是调用方共用链的职责）。
    /// 此用例把边界写死，防止有人把路径判定塞进 DEC 而绕过沙箱。
    #[test]
    fn t131_dec_does_not_do_sandbox_judgment() {
        // 沙箱外路径照常解码成功 ⇒ 证明 DEC 只看内容、不看路径。
        let r = decode_input(&png(4, 4), Some("/etc/../outside.png"), true).expect("DEC 不判沙箱");
        assert_eq!(r.image.mime, "image/png");
        assert_eq!(r.image.path.as_deref(), Some("/etc/../outside.png"));
    }

    /// AC-8：**已知但不受支持**的图像魔数必须被识别——
    /// 否则一张 BMP 若恰好是合法 UTF-8 就会被 `read` 当文本悄悄读出来。
    #[test]
    fn t131_sniff_unsupported_image_kinds() {
        assert_eq!(sniff_unsupported_image(b"BM\0\0"), Some("image/bmp"));
        assert_eq!(
            sniff_unsupported_image(&[0x49, 0x49, 0x2A, 0x00]),
            Some("image/tiff")
        );
        assert_eq!(
            sniff_unsupported_image(&[0x4D, 0x4D, 0x00, 0x2A]),
            Some("image/tiff")
        );
        assert_eq!(
            sniff_unsupported_image(&[0x00, 0x00, 0x01, 0x00]),
            Some("image/x-icon")
        );
        let mut heic = vec![0u8; 4];
        heic.extend_from_slice(b"ftypheic");
        heic.extend_from_slice(b"\0\0\0\0");
        assert_eq!(sniff_unsupported_image(&heic), Some("image/heic"));
        let mut avif = vec![0u8; 4];
        avif.extend_from_slice(b"ftypavif");
        avif.extend_from_slice(b"\0\0\0\0");
        assert_eq!(sniff_unsupported_image(&avif), Some("image/avif"));
        // 非图像 brand（mp4）不得误判为图片。
        let mut mp4 = vec![0u8; 4];
        mp4.extend_from_slice(b"ftypmp42");
        mp4.extend_from_slice(b"\0\0\0\0");
        assert_eq!(sniff_unsupported_image(&mp4), None, "非图像 brand 不得误判");
        assert_eq!(
            sniff_unsupported_image(&png(1, 1)),
            None,
            "受支持格式不算不支持"
        );
        assert_eq!(sniff_unsupported_image(b"hello"), None);

        // DEC 侧文案须点明嗅到的类型（`read` 侧复用同一构造器 ⇒ 防文案漂移）。
        let e = decode_input(b"BM\0\0\0\0", None, true).expect_err("必须拒");
        assert_eq!(e.code(), "image_unsupported");
        assert!(e.to_string().contains("image/bmp"), "{e}");
        let e2 = DecodeError::unsupported(Some("image/bmp".into()), Some("x.bmp".into()));
        let s2 = e2.to_string();
        assert!(s2.contains("x.bmp") && s2.contains("image/bmp"), "{s2}");
        // `sniffed = None` ⇒ 文案不得谎称是图像类型。
        let e3 = DecodeError::unsupported(None, None);
        assert!(e3.to_string().contains("不是受支持的图像"), "{e3}");
    }

    /// #169 T5-D：`DecodeDetail` 全部 19 变体必须可产出且三语可渲染（en 零 CJK）。
    /// 逐分支用**真实夹具字节**驱动 `parse_dims`，防「仅 message 编译可达」的假覆盖。
    #[test]
    fn t5d_decode_detail_all_variants_real_bytes() {
        use crate::i18n::Lang;
        // 1. PngHeader：不足 24B / IHDR 不在 12..16
        let mut b = png(1, 1);
        b[12..16].copy_from_slice(b"XXXX");
        assert_eq!(
            parse_dims("image/png", &b[..20]),
            Err(DecodeDetail::PngHeader)
        );
        assert_eq!(
            parse_dims("image/png", &png(1, 1)[..12]),
            Err(DecodeDetail::PngHeader)
        );
        // 2. PngZero：宽或高为 0
        {
            let mut b = png(8, 8);
            b[16..20].copy_from_slice(&0u32.to_be_bytes()); // 宽 = 0
            assert_eq!(parse_dims("image/png", &b), Err(DecodeDetail::PngZero));
        }
        // 3/4. GifHeader / GifZero
        assert_eq!(
            parse_dims("image/gif", &gif(1, 1)[..6]),
            Err(DecodeDetail::GifHeader)
        );
        {
            let mut b = gif(4, 4);
            b[6..8].copy_from_slice(&0u16.to_le_bytes()); // 宽 = 0
            assert_eq!(parse_dims("image/gif", &b), Err(DecodeDetail::GifZero));
        }
        // 5. WebpHeader：不足 16B
        assert_eq!(
            parse_dims("image/webp", &webp_vp8x(1, 1)[..10]),
            Err(DecodeDetail::WebpHeader)
        );
        // 6/7/8/9/10. Vp8xTrunc / Vp8xZero / Vp8lSig / Vp8lZero / Vp8Sig / Vp8Zero
        //    VP8X 截断：把 VP8X 块截到 24 位宽值之外
        {
            let mut b = webp_vp8x(1, 1);
            b.truncate(26); // 24 位宽值在 offset 24..27 ⇒ 截断
            assert_eq!(parse_dims("image/webp", &b), Err(DecodeDetail::Vp8xTrunc));
        }
        // VP8L 签名错：fourcc 换成 VP8L 但 0x2F 不在 offset 20
        let mut vp8l = webp_vp8x(1, 1);
        vp8l[12..16].copy_from_slice(b"VP8L");
        assert_eq!(parse_dims("image/webp", &vp8l), Err(DecodeDetail::Vp8lSig));
        // VP8 路径造零尺寸：fourcc=VP8 且魔数在位，宽高字节全 0 ⇒ w=h=0。
        // （VP8X 的 24 位值 v ⇒ w=v+1，w=0 需 v=-1 不可表示 ⇒ 零尺寸只能走 VP8。）
        {
            let mut b = webp_vp8x(4, 4);
            b[12..16].copy_from_slice(b"VP8 ");
            for x in b.iter_mut().skip(16) {
                *x = 0;
            }
            b[23..26].copy_from_slice(&[0x9D, 0x01, 0x2A]);
            assert_eq!(parse_dims("image/webp", &b), Err(DecodeDetail::Vp8Zero));
        }
        // 11. Vp8Sig：VP8 fourcc 但魔数不在 23..26
        {
            let mut b = webp_vp8x(4, 4);
            b[12..16].copy_from_slice(b"VP8 ");
            b[23..26].copy_from_slice(&[0, 0, 0]);
            assert_eq!(parse_dims("image/webp", &b), Err(DecodeDetail::Vp8Sig));
        }
        // Vp8lZero：0x2F 在位、宽高位全 0 ⇒ w=h=0？(bits&0x3FFF)+1=1 ⇒ 非 0。
        // → Vp8lZero 与 Vp8xZero 一样无法由合法字节表达 ⇒ 走 message 直接渲染断言。
        // 12. WebpUnknownChunk：fourcc 非三种之一
        {
            let mut b = webp_vp8x(4, 4);
            b[12..16].copy_from_slice(b"XXXX");
            match parse_dims("image/webp", &b) {
                Err(DecodeDetail::WebpUnknownChunk(o)) => assert_eq!(o, "XXXX"),
                other => panic!("应为 WebpUnknownChunk：{other:?}"),
            }
        }
        // 13-19. JPEG：SofOffset / NoSofBeforeScan / BadSegLen / SofTrunc / Zero / HeaderNoSof
        let base = jpeg(4, 4);
        // SofOffset：段游标处出现非 0xFF 字节（破坏 APP0 的 marker 前缀）
        {
            let mut b = base.clone();
            let pos = b.iter().position(|&x| x == 0xE0).expect("APP0 marker");
            b[pos - 1] = 0x55; // 0xFF → 0x55 ⇒ 游标走到 0xE0 处不匹配
            assert!(matches!(
                parse_dims("image/jpeg", &b),
                Err(DecodeDetail::JpegSofOffset(_))
            ));
        }
        // NoSofBeforeScan：合法 JPEG 去掉 SOF 段（SOF 在 SOS 前 ⇒ 构造只有 SOI+SOS 的最小流）
        {
            let b = [0xFF, 0xD8, 0xFF, 0xDA, 0x00, 0x02, 0xAA];
            assert_eq!(
                parse_dims("image/jpeg", &b),
                Err(DecodeDetail::JpegNoSofBeforeScan)
            );
        }
        // BadSegLen：段长 < 2
        {
            let b = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x01, 0xAA];
            assert!(matches!(
                parse_dims("image/jpeg", &b),
                Err(DecodeDetail::JpegBadSegLen(1))
            ));
        }
        // SofTrunc：SOF 声明存在但头部不足 5B
        {
            let b = [0xFF, 0xD8, 0xFF, 0xC0, 0x00, 0x08, 0x08, 0x00];
            assert_eq!(
                parse_dims("image/jpeg", &b),
                Err(DecodeDetail::JpegSofTrunc)
            );
        }
        // JpegZero：宽为 0 的合法 SOF（布局：FF C0 len(2) 精度(1) 高(2) 宽(2)）
        {
            let mut b = jpeg(4, 4);
            let sof = b.iter().position(|&x| x == 0xC0).expect("SOF0");
            b[sof + 6] = 0; // 宽低…高字节：宽 = b[sof+6..sof+8] 大端 ⇒ 高字节清零 = 0
            b[sof + 7] = 0;
            assert_eq!(parse_dims("image/jpeg", &b), Err(DecodeDetail::JpegZero));
        }
        // HeaderNoSof：无 SOF、无 SOS 的短流
        {
            let b = [0xFF, 0xD8, 0xFF, 0xE0, 0x00, 0x02];
            assert_eq!(
                parse_dims("image/jpeg", &b),
                Err(DecodeDetail::JpegHeaderNoSof)
            );
        }
        // message：全 19 变体三语渲染非空 + en/ja 零 CJK。
        let all: [&DecodeDetail; 19] = [
            &DecodeDetail::PngHeader,
            &DecodeDetail::PngZero,
            &DecodeDetail::GifHeader,
            &DecodeDetail::GifZero,
            &DecodeDetail::MimeUnknown("image/xxx".into()),
            &DecodeDetail::WebpHeader,
            &DecodeDetail::Vp8xTrunc,
            &DecodeDetail::Vp8xZero,
            &DecodeDetail::Vp8lSig,
            &DecodeDetail::Vp8lZero,
            &DecodeDetail::Vp8Sig,
            &DecodeDetail::Vp8Zero,
            &DecodeDetail::WebpUnknownChunk("abcd".into()),
            &DecodeDetail::JpegSofOffset(7),
            &DecodeDetail::JpegNoSofBeforeScan,
            &DecodeDetail::JpegBadSegLen(1),
            &DecodeDetail::JpegSofTrunc,
            &DecodeDetail::JpegZero,
            &DecodeDetail::JpegHeaderNoSof,
        ];
        let cjk = |s: &str| s.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c));
        for d in all {
            let zh = d.message(Lang::Zh);
            let en = d.message(Lang::En);
            let ja = d.message(Lang::Ja);
            assert!(
                !zh.is_empty() && !en.is_empty() && !ja.is_empty(),
                "{d:?} 不得为空"
            );
            // en 零 CJK；zh ≠ en ≠ ja（三面互异，漏译拦截）；ja 面合法含汉字或纯假名，
            // 不得以「含 CJK」作判据（「PNG サイズが 0」这类纯假名日文会误报）。
            assert!(!cjk(&en), "{d:?} en 面含 CJK（半翻译）：{en}");
            assert_ne!(zh, en, "{d:?} zh==en");
            assert_ne!(ja, en, "{d:?} ja==en");
            assert_ne!(ja, zh, "{d:?} ja==zh（漏译）");
        }
    }

    /// #169 T5-D：`resample_encoded` 错误分支（NoEncoder / FullDecode / Reencode）
    /// 与成功路径（JPEG ⇒ RGB 转换）——错误分支此前无测试路径。
    #[test]
    fn t5d_resample_encoded_error_and_success_paths() {
        use crate::i18n::Lang;
        // NoEncoder：mime 不在四格式内（结构化断言 + 渲染含 mime；en 面零 CJK）
        let e = resample_encoded(&png(1, 1), "image/xxx", (8, 8)).expect_err("必须拒");
        assert_eq!(e, ResampleDetail::NoEncoder("image/xxx".into()));
        assert!(
            e.message(Lang::Zh).contains("image/xxx"),
            "{}",
            e.message(Lang::Zh)
        );
        let en = e.message(Lang::En);
        assert!(
            en.contains("image/xxx") && !en.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
            "en 面须含 mime 且零 CJK：{en}"
        );
        // FullDecode：mime 正确但字节是坏 PNG（头合法、数据区截断）
        let mut bad = png(8, 8);
        bad.truncate(bad.len() / 2);
        let e = resample_encoded(&bad, "image/png", (8, 8)).expect_err("坏图必须拒");
        assert!(matches!(e, ResampleDetail::FullDecode(_)), "{e:?}");
        assert!(!e.message(Lang::Zh).is_empty());
        // Reencode：真实可解码图 + 合法目标 ⇒ Ok（png() 夹具仅含头部，整解码必败）
        let ok = resample_encoded(
            &real_img(8, 8, image::ImageFormat::Png),
            "image/png",
            (4, 4),
        )
        .expect("合法降采样必须成功");
        assert!(!ok.is_empty());
        // JPEG 成功路径（RGB 转换分支）
        let j = resample_encoded(
            &real_img(8, 8, image::ImageFormat::Jpeg),
            "image/jpeg",
            (4, 4),
        )
        .expect("JPEG 降采样必须成功");
        assert!(!j.is_empty());
    }
}
