// Встраивает значок и сведения о программе в .exe. Работает при сборке под Windows
// и с Windows, и с Linux (через mingw).
fn main() {
    println!("cargo:rerun-if-changed=nota.rc");
    println!("cargo:rerun-if-changed=nota.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_resource::compile("nota.rc", embed_resource::NONE)
            .manifest_optional()
            .expect("не удалось встроить ресурсы Windows");
    }
}
