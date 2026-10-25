// Generates OUT_DIR/spec.rs from the `enabled` rows of INDEX.md.
use std::{env, fs, path::PathBuf};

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

// The C shim (video, audio, /dev/mem) is compiled here with $CC and ar once it exists.
fn native() {}
