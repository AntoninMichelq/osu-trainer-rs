//! Sous Windows : met l'icône et les infos de version dans osu-trainer.exe.

fn main() {
    println!("cargo:rerun-if-changed=assets/icon.ico");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let mut res = winresource::WindowsResource::new();
        res.set_icon("assets/icon.ico")
            .set("ProductName", "osu-trainer (Rust)")
            .set("FileDescription", "osu-trainer (Rust)");
        if let Err(e) = res.compile() {
            // Sans l'outil de ressources, l'exe marche quand même, juste sans icône.
            println!("cargo:warning=icône non ajoutée : {e}");
        }
    }
}
