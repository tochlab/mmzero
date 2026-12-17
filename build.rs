fn main() {
    println!("cargo:rerun-if-changed=assets/icons/windows/mmzero.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/icons/windows/mmzero.ico")
        .set("OriginalFilename", "mmzero.exe")
        .compile()
        .expect("failed to embed the Windows icon and version resource");
}
