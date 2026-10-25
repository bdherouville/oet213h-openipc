// Generates OUT_DIR/spec.rs from the `enabled` rows of INDEX.md.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    let spec = env::var("OETD_SPEC").unwrap_or_else(|_| "../docs/spec/INDEX.md".into());
    let spec = fs::canonicalize(&spec).unwrap_or_else(|e| panic!("OETD_SPEC {spec}: {e}"));
    println!("cargo:rerun-if-env-changed=OETD_SPEC");
    println!("cargo:rerun-if-changed={}", spec.display());
    println!("cargo:rustc-env=OETD_SPEC_PATH={}", spec.display());

    // columns: Peripheral | Kind | Bus | Linux interface | Driver | Status | oetd id | Source
    let mut out = String::from("pub const SPEC: &[(&str, &str, &str)] = &[\n");
    for line in fs::read_to_string(&spec).unwrap().lines() {
        let c: Vec<&str> = line.split('|').map(str::trim).collect();
        if c.len() < 9 || c[6] != "enabled" {
            continue;
        }
        out += &format!("    ({:?}, {:?}, {:?}),\n", c[7].trim_matches('`'), c[1], c[2]);
    }
    out += "];\n";
    fs::write(PathBuf::from(env::var("OUT_DIR").unwrap()).join("spec.rs"), out).unwrap();

    if env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("arm") {
        native();
    }
}

// The C shim (video, audio, camera, /dev/mem) is compiled with $CC and ar: the Buildroot build is
// offline, so there is no `cc` crate. The sensor and audio code is shared with tools/oet-probe.
fn native() {
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let include = env::var("OET_SDK_INCLUDE").expect("OET_SDK_INCLUDE: the CV500 SDK include directory");
    let libs = env::var("OET_MPP_LIBS").expect("OET_MPP_LIBS: a copy of the board's /opt/oet-camera");
    let cc = env::var("CC_armv7_unknown_linux_gnueabi").or_else(|_| env::var("CC")).expect("CC_armv7_unknown_linux_gnueabi: the SDK gcc");
    let probe = "../tools/oet-probe/csrc";
    for dir in ["csrc", probe] {
        println!("cargo:rerun-if-changed={dir}");
    }
    let mut objs = vec![];
    for src in ["csrc/video.c", "csrc/oetd_shim.c", "../tools/oet-probe/csrc/mpp_shim.c", "../tools/oet-probe/csrc/cam.c"] {
        let obj = out.join(format!("{}.o", src.rsplit('/').next().unwrap()));
        let ok = Command::new(&cc)
            .args(["-c", "-O2", "-w", "-fPIC", "-I", &include, "-I", probe, "-o"])
            .arg(&obj)
            .arg(src)
            .status()
            .expect("run $CC")
            .success();
        assert!(ok, "compiling {src} failed");
        objs.push(obj);
    }
    let lib = out.join("libmpp_shim.a");
    let _ = fs::remove_file(&lib);
    let ar = env::var("AR_armv7_unknown_linux_gnueabi").unwrap_or_else(|_| "ar".into()); // GNU ar writes ARM archives fine
    assert!(Command::new(ar).arg("crs").arg(&lib).args(&objs).status().expect("run ar").success(), "ar failed");
    println!("cargo:rustc-link-search=native={}", out.display());
    println!("cargo:rustc-link-lib=static=mpp_shim");
    println!("cargo:rustc-link-search=native={libs}");
    for l in ["mpi", "tde", "isp", "_hiae", "_hiawb", "_hidehaze", "_hidrc", "_hildci", "_hiacs", "_hicalcflicker", "_hiir_auto", "securec", "VoiceEngine", "upvqe", "dnvqe"] {
        println!("cargo:rustc-link-lib=dylib={l}");
    }
    // The board keeps the MPP userland, and the glibc it was built against, in /opt/oet-camera.
    println!("cargo:rustc-link-arg=-Wl,-rpath,/opt/oet-camera");
}
