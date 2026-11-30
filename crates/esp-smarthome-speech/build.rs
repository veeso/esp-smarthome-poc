//! Checks the speech models before the ESP32-S3 build embeds them.

fn main() {
    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "none") {
        check_models_available();
    }
}

/// Stops the build with instructions when the embedded models are missing.
fn check_models_available() {
    for name in ["oido_v2b.tnm", "oido_v2.tlm"] {
        let path = format!("../../models/oido/{name}");
        println!("cargo:rerun-if-changed={path}");
        assert!(
            std::path::Path::new(&path).is_file(),
            "{path} is missing; run just download_oido_assets first"
        );
    }
}
