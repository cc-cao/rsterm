fn main() {
    println!("cargo:rerun-if-changed=assets/rsterm.ico");
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/rsterm.ico");
        res.set("ProductName", "rsterm");
        res.set("FileDescription", "rsterm - Native WinUI 3 SSH Terminal");
        if let Err(err) = res.compile() {
            println!("cargo:warning=Failed to embed icon resource: {err}");
        }
    }
}
