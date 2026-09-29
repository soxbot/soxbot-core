// MR-1.11 解码腿验证：VT 硬解 → CVPixelBuffer
use spike_path2::ffi;
use std::ffi::CString;
use std::os::raw::c_char;

fn main() {
    let url = std::env::args().nth(1).unwrap_or_else(|| "assets/seg1.mov".into());
    let c = CString::new(url).unwrap();
    let mut w = 0i32; let mut h = 0i32; let mut vt = 0i32;
    let mut err = vec![0u8 as c_char; 256];
    let vd = unsafe { ffi::vd_open(c.as_ptr(), &mut w, &mut h, &mut vt, err.as_mut_ptr() as *mut c_char, 256) };
    assert!(!vd.is_null(), "vd_open failed: {}", String::from_utf8_lossy(unsafe { std::slice::from_raw_parts(err.as_ptr() as *const u8, 256) }));
    println!("vd_open OK {w}x{h} vt={vt}");
    for i in 0..10 {
        let mut pts = 0f64; let mut pb: ffi::CVPixelBufferRef = std::ptr::null_mut();
        let r = unsafe { ffi::vd_read(vd, &mut pts, &mut pb) };
        if r != 1 { println!("frame {i}: r={r}"); break; }
        let fourcc = unsafe { ffi::cvpb_fourcc(pb) };
        let fcc = fourcc.to_be_bytes().iter().map(|&b| b as char).collect::<String>();
        let iosurface = unsafe { !ffi::cvpb_iosurface(pb).is_null() };
        println!("frame {i}: pts={pts:.4} fourcc={fcc} iosurface={iosurface}");
        unsafe { ffi::cvpb_release(pb) };
    }
    unsafe { ffi::vd_seek(vd, 5.0) };
    for i in 0..3 {
        let mut pts = 0f64; let mut pb: ffi::CVPixelBufferRef = std::ptr::null_mut();
        let r = unsafe { ffi::vd_read(vd, &mut pts, &mut pb) };
        println!("after-seek frame {i}: r={r} pts={pts:.4}");
        if r == 1 { unsafe { ffi::cvpb_release(pb) }; }
    }
    unsafe { ffi::vd_close(vd) };
    println!("decode probe PASS");
}
