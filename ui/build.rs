fn main() {
    println!("cargo:rerun-if-changed=assets/aetheria.ico");
    println!("cargo:rerun-if-changed=assets/aetheria.png");
    println!("cargo:rerun-if-changed=aetheria.rc");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        println!("cargo:rustc-link-arg-bin=aetheria-ui=/STACK:8388608");

        let Ok(out_dir) = std::env::var("OUT_DIR") else {
            return;
        };
        let res_path = format!("{}/aetheria-ui.res", out_dir);
        let rc_candidates = [
            "rc.exe",
            "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.26100.0\\x64\\rc.exe",
            "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.22621.0\\x64\\rc.exe",
            "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.22000.0\\x64\\rc.exe",
            "C:\\Program Files (x86)\\Windows Kits\\10\\bin\\10.0.19041.0\\x64\\rc.exe",
        ];

        for rc in &rc_candidates {
            if std::process::Command::new(rc)
                .args(["/fo", &res_path, "aetheria.rc"])
                .status()
                .map(|s| s.success())
                .unwrap_or(false)
            {
                println!("cargo:rustc-link-arg-bin=aetheria-ui={}", res_path);
                break;
            }
        }
    }
}
