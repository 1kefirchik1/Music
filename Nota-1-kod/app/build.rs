// Встраивает значок, манифест и сведения о программе в .exe. Работает при сборке под Windows
// и с Windows, и с Linux (через mingw). Версия берётся из Cargo.toml.
use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=nota.rc.in");
    println!("cargo:rerun-if-changed=nota.ico");
    println!("cargo:rerun-if-changed=nota.manifest");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let out = PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR"));
    let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "0.0.0".into());
    let mut parts: Vec<String> = version.split(|c: char| !c.is_ascii_digit()).filter(|s| !s.is_empty()).map(str::to_owned).collect();
    parts.resize(4, "0".into());
    let slash = |p: PathBuf| p.display().to_string().replace('\\', "/");
    let rc = std::fs::read_to_string(dir.join("nota.rc.in"))
        .expect("nota.rc.in")
        .replace("{ICON}", &slash(dir.join("nota.ico")))
        .replace("{MANIFEST}", &slash(dir.join("nota.manifest")))
        .replace("{COMMA}", &parts[..4].join(","))
        .replace("{VER}", &version);
    let path = out.join("nota.rc");
    std::fs::write(&path, rc).expect("запись nota.rc");
    embed_resource::compile(path, embed_resource::NONE).manifest_required().expect("не удалось встроить ресурсы Windows");
}
