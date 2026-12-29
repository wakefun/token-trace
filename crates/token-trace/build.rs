use std::env;
use std::fs;
use std::path::PathBuf;

mod win_res;

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=win_res.rs");
    println!("cargo:rerun-if-changed=../../assets/icon.ico");

    // Gate strictly on target OS (not host cfg) so cross-compilation behaves accurately
    // and macOS/Linux targets act as a clean no-op.
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let manifest_dir = PathBuf::from(
        env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let ico_path = manifest_dir.join("../../assets/icon.ico");
    let ico_bytes = fs::read(&ico_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", ico_path.display()));

    let res_bytes = win_res::pack_ico_to_res(&ico_bytes).unwrap_or_else(|err| {
        panic!(
            "failed to pack {} into Win32 .res: {err}",
            ico_path.display()
        )
    });

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let res_path = out_dir.join("token-trace-icon.res");
    fs::write(&res_path, res_bytes)
        .unwrap_or_else(|err| panic!("failed to write {}: {err}", res_path.display()));

    // Scope link argument strictly to the `token-trace` executable binary so library and
    // integration test harnesses are unaffected.
    println!(
        "cargo:rustc-link-arg-bin=token-trace={}",
        res_path.display()
    );
}
