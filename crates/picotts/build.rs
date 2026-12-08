//! Compiles the PicoTTS C core from the `third_party/esp-picotts` submodule.

use std::path::Path;

/// Folder of the PicoTTS sources inside the submodule.
const PICO_LIB: &str = "../../third_party/esp-picotts/pico/lib";

/// The `PICOTTS_SRCS` list of the submodule's `CMakeLists.txt`, without
/// `picorsrc.c` and `picopal.c`, which `csrc` replaces.
const PICO_SOURCES: [&str; 27] = [
    "picopr.c",
    "picosa.c",
    "picokpr.c",
    "picodata.c",
    "picokfst.c",
    "picodbg.c",
    "picokdt.c",
    "picoctrl.c",
    "picoktab.c",
    "picoacph.c",
    "picokdbg.c",
    "picoos.c",
    "picospho.c",
    "picotok.c",
    "picosig.c",
    "picocep.c",
    "picofftsg.c",
    "picotrns.c",
    "picosig2.c",
    "picoextapi.c",
    "picokpdf.c",
    "picobase.c",
    "picopam.c",
    "picowa.c",
    "picoklex.c",
    "picoapi.c",
    "picoknow.c",
];

/// Sources that replace the file and platform layers of PicoTTS.
const LOCAL_SOURCES: [&str; 2] = ["csrc/picopal.c", "csrc/picorsrc_mem.c"];

/// Xtensa C compiler of the espup toolchain.
const COMPILER: &str = "xtensa-esp32s3-elf-gcc";

fn main() {
    let lib = Path::new(PICO_LIB);
    assert!(
        lib.join("picoapi.c").is_file(),
        "third_party/esp-picotts is missing; run git submodule update --init"
    );
    // `csrc/include/endian.h` hard-codes little-endian byte order.
    let endian = std::env::var("CARGO_CFG_TARGET_ENDIAN").unwrap_or_default();
    assert!(
        endian == "little",
        "PicoTTS is only built for little-endian targets, not `{endian}`"
    );
    println!("cargo:rerun-if-changed=csrc");
    println!("cargo:rerun-if-changed={PICO_LIB}");

    let mut build = cc::Build::new();
    build
        .include("csrc/include")
        .include(lib)
        .files(PICO_SOURCES.iter().map(|source| lib.join(source)))
        .files(LOCAL_SOURCES)
        .warnings(false)
        .flag("-fno-strict-aliasing")
        // Signed overflow wraps, as in number parsing such as
        // `1000 + picoos_atoi(...) * 10` in `picotok.c`, instead of being
        // undefined behavior.
        .flag("-fwrapv")
        .flag_if_supported("-Wno-error=implicit-function-declaration")
        .flag_if_supported("-Wno-error=int-conversion")
        .flag_if_supported("-Wno-error=incompatible-pointer-types");

    if std::env::var("CARGO_CFG_TARGET_OS").is_ok_and(|os| os == "none") {
        // No C library is linked on the chip. The final link takes `exp` and
        // `sqrt` (and `sin` and `cos`, when they are kept) from the weak
        // symbols of `compiler_builtins`, and `memcpy`, `memmove`, `memset`
        // and the soft-float helpers such as `__muldf3` from the ESP32-S3 ROM.
        check_compiler_available();
        build
            .compiler(COMPILER)
            .archiver("xtensa-esp32s3-elf-ar")
            .flag("-mlongcalls")
            .flag("-ffunction-sections")
            .flag("-fdata-sections");
    }
    build.compile("picotts_c");
}

/// Stops the build with instructions when the Xtensa compiler is not in `PATH`.
fn check_compiler_available() {
    println!("cargo:rerun-if-env-changed=PATH");
    if let Err(error) = std::process::Command::new(COMPILER)
        .arg("--version")
        .output()
    {
        panic!(
            "Xtensa compiler `{COMPILER}` could not be executed: {error}.\n\n\
             Load the espup environment before building:\n\n    . $HOME/export-esp.sh\n\n\
             Run `espup install --toolchain-version 1.100.0.0` first if that file is missing."
        );
    }
}
