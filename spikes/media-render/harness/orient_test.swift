// 离屏验证 uv 朝向：输入纹理左上角打白点，用两种 uv 公式渲染，看输出白点位置
import Metal
import Foundation

let src = """
#include <metal_stdlib>
using namespace metal;
struct QuadOut { float4 position [[position]]; float2 uv; };
vertex QuadOut quadVertex(uint vid [[vertex_id]], constant float4 &region [[buffer(0)]], constant int &mode [[buffer(1)]]) {
    float2 pos[6] = { float2(-1,-1), float2(1,-1), float2(-1,1), float2(-1,1), float2(1,-1), float2(1,1) };
    float2 p = pos[vid];
    QuadOut o;
    o.position = float4(p * region.zw + region.xy, 0.0, 1.0);
    if (mode == 0) { o.uv = (p + 1.0) * 0.5; }           // 旧公式（可疑）
    else          { o.uv = float2((p.x + 1.0) * 0.5, 0.5 - p.y * 0.5); }  // 新公式（修复）
    return o;
}
fragment float4 frag(QuadOut in [[stage_in]], texture2d<float> tex [[texture(0)]]) {
    constexpr sampler s(address::clamp_to_edge, filter::nearest);
    return tex.sample(s, in.uv);
}
"""

let dev = MTLCreateSystemDefaultDevice()!
let lib = try! dev.makeLibrary(source: src, options: nil)
let desc = MTLRenderPipelineDescriptor()
desc.vertexFunction = lib.makeFunction(name: "quadVertex")
desc.fragmentFunction = lib.makeFunction(name: "frag")
desc.colorAttachments[0].pixelFormat = .bgra8Unorm
let pipe = try! dev.makeRenderPipelineState(descriptor: desc)

// 源纹理 4x4：左上角 (0,0) 白，其余黑
let td = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 4, height: 4, mipmapped: false)
td.usage = [.shaderRead]
let tex = dev.makeTexture(descriptor: td)!
var px = [UInt8](repeating: 0, count: 4*4*4)
px[0] = 255; px[1] = 255; px[2] = 255; px[3] = 255  // (0,0) 白
tex.replace(region: MTLRegionMake2D(0,0,4,4), mipmapLevel: 0, withBytes: px, bytesPerRow: 4*4)

let od = MTLTextureDescriptor.texture2DDescriptor(pixelFormat: .bgra8Unorm, width: 8, height: 8, mipmapped: false)
od.usage = [.renderTarget, .shaderRead]
let outTex = dev.makeTexture(descriptor: od)!
let q = dev.makeCommandQueue()!

func render(mode: Int32) -> (Int, Int) {  // 返回白点所在 (row, col)
    let rp = MTLRenderPassDescriptor()
    rp.colorAttachments[0].texture = outTex
    rp.colorAttachments[0].loadAction = .clear
    rp.colorAttachments[0].storeAction = .store
    rp.colorAttachments[0].clearColor = MTLClearColor(red: 0, green: 0, blue: 0, alpha: 1)
    let cb = q.makeCommandBuffer()!
    let enc = cb.makeRenderCommandEncoder(descriptor: rp)!
    enc.setRenderPipelineState(pipe)
    var region = SIMD4<Float>(0, 0, 1, 1)   // 全屏
    var m = mode
    enc.setVertexBytes(&region, length: 16, index: 0)
    enc.setVertexBytes(&m, length: 4, index: 1)
    enc.setFragmentTexture(tex, index: 0)
    enc.drawPrimitives(type: .triangle, vertexStart: 0, vertexCount: 6)
    enc.endEncoding()
    cb.commit(); cb.waitUntilCompleted()
    var out = [UInt8](repeating: 0, count: 8*8*4)
    outTex.getBytes(&out, bytesPerRow: 8*4, from: MTLRegionMake2D(0,0,8,8), mipmapLevel: 0)
    for r in 0..<8 { for c in 0..<8 {
        let i = (r*8+c)*4
        if out[i] > 128 { return (r, c) }
    }}
    return (-1, -1)
}

let old = render(mode: 0)
let new = render(mode: 1)
print("源纹理白点: (row 0, col 0) = 图像左上")
print("旧公式 o.uv=(p+1)*0.5  → 输出白点 row=\(old.0) col=\(old.1)  (\(old.0 < 4 ? "图像上部" : "图像下部"))")
print("新公式 uv.y=0.5-p.y*0.5 → 输出白点 row=\(new.0) col=\(new.1)  (\(new.0 < 4 ? "图像上部" : "图像下部"))")
// Metal 帧缓冲 row 0 = 屏幕顶部。正确渲染：源图像左上 → 屏幕左上 → row 0
let oldOK = old.0 == 0 && old.1 == 0
let newOK = new.0 == 0 && new.1 == 0
print("旧公式正确(白点应在 row0,col0):", oldOK)
print("新公式正确(白点应在 row0,col0):", newOK)
print("结论:", newOK ? "新公式朝向正确 ✓（旧公式上下翻转）" : "新公式仍有问题 ✗")
