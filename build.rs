fn main() {
    // les textes anglais, voir src/lang.rs
    let cfg = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_bundled_translations("lang")
        .with_default_translation_context(slint_build::DefaultTranslationContext::None);
    println!("cargo:rerun-if-changed=lang");
    slint_build::compile_with_config("ui/app.slint", cfg).expect("interface Slint invalide");
    // icône, nom et version visibles dans Windows
    let mut res = winresource::WindowsResource::new();
    res.set_icon("assets/lueur.ico").set("ProductName", "Lueur").set("FileDescription", "Lueur").set("CompanyName", "LegeonesDev");
    res.set("LegalCopyright", "GPL-3.0-or-later").set_language(0x040C);
    res.compile().expect("ressources Windows");
}
