//! 交叉编译时把资源（manifest + 图标）塞进 exe。
use std::process::Command;

fn main() {
    println!("cargo:rerun-if-changed=res/app.rc");
    println!("cargo:rerun-if-changed=res/app.manifest");
    println!("cargo:rerun-if-changed=res/airplay.ico");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let out = std::env::var("OUT_DIR").expect("OUT_DIR");
    let res_obj = format!("{out}/airplay-res.o");
    let rc = "x86_64-w64-mingw32-windres";
    let status = Command::new(rc)
        .args(["-I", "res", "res/app.rc", "-O", "coff", "-o", &res_obj])
        .status();
    match status {
        Ok(s) if s.success() => println!("cargo:rustc-link-arg={res_obj}"),
        _ => println!("cargo:warning=windres 不可用，跳过 manifest/图标"),
    }
}
