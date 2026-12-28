use std::{env, fs, path::Path};

fn main() {
    let manifest_dir = env::var_os("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR");
    let manifest_dir = Path::new(&manifest_dir);
    println!("cargo::rerun-if-changed=locales");
    if let Ok(entries) = fs::read_dir(manifest_dir.join("locales")) {
        for entry in entries.flatten() {
            println!("cargo::rerun-if-changed={}", entry.path().display());
        }
    }
    let translations = nsh_i18n::read_translations(manifest_dir)
        .expect("locales/ could not be read");
    let out_dir = env::var_os("OUT_DIR").expect("OUT_DIR");
    fs::write(
        Path::new(&out_dir).join("translations.json"),
        nsh_i18n::translations_json(&translations),
    )
    .expect("write translations.json");
}
