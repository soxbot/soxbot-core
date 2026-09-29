// #2-T4 路径(ii)：FFI 声明（C shim engine_ffi.c 的 Rust 侧）
use std::os::raw::{c_char, c_int, c_void};

#[repr(C)]
pub struct VideoDecoder {
    _private: [u8; 0],
}
#[repr(C)]
pub struct AudioDemuxer {
    _private: [u8; 0],
}
pub type CVBufferRef = *mut c_void;

extern "C" {
    pub fn vd_open(
        url: *const c_char,
        out_w: *mut c_int,
        out_h: *mut c_int,
        out_is_vt: *mut c_int,
        errbuf: *mut c_char,
        errlen: c_int,
    ) -> *mut VideoDecoder;
    pub fn vd_read(vd: *mut VideoDecoder, out_pts: *mut f64, out_pb: *mut CVBufferRef) -> c_int;
    pub fn vd_seek(vd: *mut VideoDecoder, seconds: f64) -> c_int;
    pub fn vd_close(vd: *mut VideoDecoder);
    pub fn ad_open(
        url: *const c_char,
        out_rate: *mut c_int,
        out_ch: *mut c_int,
        errbuf: *mut c_char,
        errlen: c_int,
    ) -> *mut AudioDemuxer;
    pub fn ad_read(ad: *mut AudioDemuxer, buf: *mut u8, max: c_int) -> c_int;
    pub fn ad_seek_samples(ad: *mut AudioDemuxer, sample_pos: i64) -> c_int;
    pub fn ad_close(ad: *mut AudioDemuxer);

    pub fn cvpb_fourcc(pb: CVBufferRef) -> u32;
    pub fn cvpb_iosurface(pb: CVBufferRef) -> *mut c_void;
    pub fn cvpb_attachment(pb: CVBufferRef, key: *const c_char, out: *mut c_char, outlen: c_int) -> c_int;
    pub fn cvpb_retain(pb: CVBufferRef);
    pub fn cvpb_release(pb: CVBufferRef);
}
