fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        winresource::WindowsResource::new()
            .set_icon("assets/icon.ico")
            .set("ProductName", "逆水寒丨工具箱")
            .set("FileDescription", "逆水寒丨工具箱")
            .compile()
            .expect("無法嵌入 Windows 圖示");
    }
}
