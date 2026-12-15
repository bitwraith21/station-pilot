use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=../packaging/windows/StationPilot.ico");
    println!("cargo:rerun-if-changed=native.rc");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
        let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
        let res = out.join(if msvc { "native.res" } else { "native.o" });
        let status = if msvc {
            Command::new("rc")
                .arg("/fo")
                .arg(&res)
                .arg("native.rc")
                .status()
        } else {
            Command::new("windres")
                .args(["-i", "native.rc", "-O", "coff", "-o"])
                .arg(&res)
                .status()
        };
        assert!(status
            .expect("Install the Windows resource compiler")
            .success());
        println!("cargo:rustc-link-arg={}", res.display());
    }
}
