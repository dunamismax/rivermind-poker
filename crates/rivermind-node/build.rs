// Node-API's functions are Node's own, found when Node loads the addon. On
// macOS the linker must be told to leave them undefined; Linux's does by default.
fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos") {
        println!("cargo:rustc-cdylib-link-arg=-undefined");
        println!("cargo:rustc-cdylib-link-arg=dynamic_lookup");
    }
}
