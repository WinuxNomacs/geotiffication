fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=windows.manifest");
    let icon = "../../assets/icon.ico";
    println!("cargo:rerun-if-changed={icon}");
    let target = |name: &str| std::env::var(format!("CARGO_CFG_TARGET_{name}")).unwrap_or_default();
    if target("OS") == "windows" && target("ENV") == "msvc" {
        let folder = std::env::var("CARGO_MANIFEST_DIR").expect("set by cargo");
        println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
        println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{folder}\\windows.manifest");

        winresource::WindowsResource::new()
            .set_icon(icon)
            // Windows shows this as the name of the program, for instance under "Open with".
            .set("FileDescription", "Geotiffy")
            .set("ProductName", "Geotiffy")
            .set("LegalCopyright", "Licensed under MIT or Apache-2.0")
            .set("OriginalFilename", "geotiffy.exe")
            .compile_for("geotiffy")
            .expect("cannot put the icon into the program");
    }
}
