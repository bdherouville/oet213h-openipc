// The MPP shim only exists for the board: host builds (cargo test) skip it.
fn main() {
    println!("cargo:rerun-if-changed=csrc/mpp_shim.c");
    println!("cargo:rerun-if-env-changed=OET_SDK_INCLUDE");
    println!("cargo:rerun-if-env-changed=OET_MPP_LIBS");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("arm") {
        return;
    }
    let include = std::env::var("OET_SDK_INCLUDE").expect("OET_SDK_INCLUDE: the CV500 SDK include directory");
    let libs = std::env::var("OET_MPP_LIBS").expect("OET_MPP_LIBS: a copy of the board's /opt/oet-camera");
    cc::Build::new().file("csrc/mpp_shim.c").include(include).flag("-w").compile("mpp_shim");
    println!("cargo:rustc-link-search=native={libs}");
    for lib in ["mpi", "securec", "VoiceEngine", "upvqe", "dnvqe"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    // The board keeps the MPP userland, and the glibc it was built against, in /opt/oet-camera.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/opt/oet-camera");
}
