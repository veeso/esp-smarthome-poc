//! Enables the board drivers only for the same target as the HAL dependencies.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rustc-check-cfg=cfg(esp32s3)");
    if std::env::var("TARGET").is_ok_and(|target| target == "xtensa-esp32s3-none-elf") {
        println!("cargo::rustc-cfg=esp32s3");
    }
}
