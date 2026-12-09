fn main() {
    // манифест с comctl32 v6 встраивается линкером: визуальные стили стандартных контролов
    let dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
    println!("cargo:rerun-if-changed=oledoff.manifest");
    println!("cargo:rustc-link-arg-bins=/MANIFEST:EMBED");
    // уровень запуска (asInvoker) задан в манифесте явно: свой фрагмент UAC линкера не нужен
    println!("cargo:rustc-link-arg-bins=/MANIFESTUAC:NO");
    println!("cargo:rustc-link-arg-bins=/MANIFESTINPUT:{dir}/oledoff.manifest");
}
