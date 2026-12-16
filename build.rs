//! Embeds the icon and version information into the Windows executable.

fn main() {
    println!("cargo:rerun-if-changed=assets/app.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("assets/app.ico")
        .set("ProductName", "WhatsRustApp")
        .set("FileDescription", "WhatsRustApp (unofficial client)");
    if let Err(error) = resource.compile() {
        panic!("could not embed Windows resources: {error}");
    }
}
