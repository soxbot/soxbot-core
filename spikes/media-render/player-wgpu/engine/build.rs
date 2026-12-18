// #2-T4：engine 构建脚本——编译 C shim 并链接本机 ffmpeg（homebrew 9.x）
fn main() {
    let mut b = cc::Build::new();
    b.file("c/engine_ffi.c")
        .include("/opt/homebrew/include")
        .flag("-Wno-deprecated-declarations")
        .compile("engine_ffi");
    println!("cargo:rustc-link-search=native=/opt/homebrew/lib");
    println!("cargo:rustc-link-lib=dylib=avcodec");
    println!("cargo:rustc-link-lib=dylib=avformat");
    println!("cargo:rustc-link-lib=dylib=avutil");
    println!("cargo:rustc-link-lib=dylib=avcodec");
    println!("cargo:rustc-link-lib=framework=CoreVideo");
    println!("cargo:rustc-link-lib=framework=CoreFoundation");
    println!("cargo:rerun-if-changed=c/engine_ffi.c");
}
