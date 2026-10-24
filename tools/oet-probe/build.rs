// The MPP shim only exists for the board: host builds (cargo test) skip it.
fn main() {
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-env-changed=OET_SDK_INCLUDE");
    println!("cargo:rerun-if-env-changed=OET_MPP_LIBS");
    if std::env::var("CARGO_CFG_TARGET_ARCH").as_deref() != Ok("arm") {
        return;
    }
    let include = std::env::var("OET_SDK_INCLUDE").expect("OET_SDK_INCLUDE: the CV500 SDK include directory");
    let libs = std::env::var("OET_MPP_LIBS").expect("OET_MPP_LIBS: a copy of the board's /opt/oet-camera");
    // camera.c #includes the reference sensor_native_id.c from its own directory.
    let reference = "../../br-ext-oet213h/imported/reference/package/oet-hwd";
    println!("cargo:rerun-if-changed={reference}");
    cc::Build::new()
        .files(["csrc/mpp_shim.c", "csrc/camera.c", "csrc/cam.c"])
        .include(include)
        .include("csrc")
        .include(reference)
        .flag("-w")
        .compile("mpp_shim");
    println!("cargo:rustc-link-search=native={libs}");
    for lib in ["mpi", "isp", "_hiae", "_hiawb", "_hidehaze", "_hidrc", "_hildci", "_hiacs", "_hicalcflicker", "_hiir_auto", "securec", "VoiceEngine", "upvqe", "dnvqe"] {
        println!("cargo:rustc-link-lib=dylib={lib}");
    }
    // The board keeps the MPP userland, and the glibc it was built against, in /opt/oet-camera.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/opt/oet-camera");
}
