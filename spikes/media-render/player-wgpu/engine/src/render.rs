// #2-T4：wgpu 渲染——IOSurface 零拷贝纹理桥 + NV12→RGB 合成管线（与路径(i)同一 709 数学）
use crate::ffi;
use objc2_io_surface::IOSurfaceRef;
use objc2_metal::{MTLDevice as MTLDeviceProto, MTLTextureDescriptor, MTLTextureType, MTLTextureUsage};
use objc2::runtime::ProtocolObject;
use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use wgpu_hal::metal as hal_metal;

pub const SHADER: &str = r#"
struct QuadOut {
    @builtin(position) position: vec4<f32>,
    @location(0) uv: vec2<f32>,
};

@group(0) @binding(0) var<uniform> region: vec4<f32>;

@vertex
fn quadVertex(@builtin(vertex_index) vid: u32) -> QuadOut {
    var pos = array<vec2<f32>, 6>(
        vec2<f32>(-1.0, -1.0), vec2<f32>(1.0, -1.0), vec2<f32>(-1.0, 1.0),
        vec2<f32>(-1.0, 1.0), vec2<f32>(1.0, -1.0), vec2<f32>(1.0, 1.0));
    let p = pos[vid];
    var o: QuadOut;
    o.position = vec4<f32>(p * region.zw + region.xy, 0.0, 1.0);
    o.uv = vec2<f32>((p.x + 1.0) * 0.5, 0.5 - p.y * 0.5);
    return o;
}

@group(0) @binding(1) var yTex: texture_2d<f32>;
@group(0) @binding(2) var uvTex: texture_2d<f32>;
@group(0) @binding(3) var samp: sampler;

@fragment
fn nv12Fragment(in: QuadOut) -> @location(0) vec4<f32> {
    let y = textureSampleLevel(yTex, samp, in.uv, 0.0).r;
    let uv = textureSampleLevel(uvTex, samp, in.uv, 0.0).rg;
    let yl = 1.1644 * (y - 0.0625);
    let cb = uv.x - 0.5;
    let cr = uv.y - 0.5;
    let r = yl + 1.7927 * cr;
    let g = yl - 0.2132 * cb - 0.5329 * cr;
    let b = yl + 2.1124 * cb;
    return vec4<f32>(clamp(r, 0.0, 1.0), clamp(g, 0.0, 1.0), clamp(b, 0.0, 1.0), 1.0);
}
"#;

/// IOSurface→MTLTexture→wgpu 零拷贝桥（缓存键 = pb 指针；pb 生命周期由调用方保证）
pub struct TextureBridge {
    cache: Mutex<HashMap<usize, [Arc<wgpu::Texture>; 2]>>,
}

impl TextureBridge {
    pub fn new() -> Self {
        Self { cache: Mutex::new(HashMap::new()) }
    }

    /// 返回 [yTexture, uvTexture]；pb 的 IOSurface 由调用方保证存活
    pub unsafe fn textures(
        &self,
        device: &wgpu::Device,
        adapter: &wgpu::Adapter,
        pb: crate::ffi::CVBufferRef,
    ) -> Option<[Arc<wgpu::Texture>; 2]> {
        let key = pb as usize;
        if let Some(t) = self.cache.lock().unwrap().get(&key) {
            return Some(t.clone());
        }
        if self.cache.lock().unwrap().len() > 8 {
            self.cache.lock().unwrap().clear(); // 简单 LRU 淘汰（调用方持有 pb 生命周期）
        }
        let hal_adapter_guard = adapter.as_hal::<hal_metal::Api>()?;
        let dev: &ProtocolObject<dyn MTLDeviceProto> = hal_adapter_guard.raw_device();
        let io: &IOSurfaceRef = &*(ffi::cvpb_iosurface(pb) as *const IOSurfaceRef);
        let mut out: Option<[Arc<wgpu::Texture>; 2]> = None;
        for (plane, (fmt, w, h)) in [
            (0usize, ("R8Unorm", 1920usize, 1080usize)),
            (1usize, ("RG8Unorm", 960usize, 540usize)),
        ] {
            let d = MTLTextureDescriptor::new();
            d.setPixelFormat(match fmt {
                "R8Unorm" => objc2_metal::MTLPixelFormat::R8Unorm,
                _ => objc2_metal::MTLPixelFormat::RG8Unorm,
            });
            d.setWidth(w);
            d.setHeight(h);
            d.setDepth(1);
            d.setTextureType(MTLTextureType::Type2D);
            d.setUsage(MTLTextureUsage::ShaderRead);
            d.setStorageMode(objc2_metal::MTLStorageMode::Managed);
            let raw = dev
                .newTextureWithDescriptor_iosurface_plane(&d, io, plane as usize)
                .expect("iosurface texture");
            let hal_tex = hal_metal::Device::texture_from_raw(
                unsafe { ProtocolObject::from_retained(raw) },
                match fmt {
                    "R8Unorm" => wgpu::TextureFormat::R8Unorm,
                    _ => wgpu::TextureFormat::Rg8Unorm,
                },
                MTLTextureType::Type2D,
                1,
                1,
                wgpu_hal::CopyExtent { width: w as u32, height: h as u32, depth: 1 },
                None,
            );
            let desc = wgpu::TextureDescriptor {
                label: Some("vt-import"),
                size: wgpu::Extent3d { width: w as u32, height: h as u32, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: match fmt {
                    "R8Unorm" => wgpu::TextureFormat::R8Unorm,
                    _ => wgpu::TextureFormat::Rg8Unorm,
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            };
            let t = Arc::new(unsafe {
                device.create_texture_from_hal::<hal_metal::Api>(hal_tex, &desc, wgpu::TextureUses::UNINITIALIZED)
            });
            let pair_idx = plane;
            match &mut out {
                None => out = Some([t.clone(), t]),
                Some(pair) => pair[pair_idx] = t,
            }
        }
        let pair = out?;
        self.cache.lock().unwrap().insert(key, pair.clone());
        Some(pair)
    }
}
