use std::path::Path;

const FIRMWARE: &str = "../../hardware/dali-button/v4b/firmware";
const SOURCES: [&str; 10] = [
    "wire.c", "store.c", "nv.c", "button_app.c", "button_nfc.c", "boot.c", "boot_store.c", "boot_app.c", "crc.c",
    "image.c",
];

fn main() {
    let firmware = Path::new(FIRMWARE);
    println!("cargo:rerun-if-changed={FIRMWARE}");
    println!("cargo:rerun-if-changed=src/shim.c");
    cc::Build::new()
        .files(SOURCES.iter().map(|source| firmware.join(source)))
        .file("src/shim.c")
        .include(firmware)
        .define("DB4B_DEVICE_PROFILE", "1")
        .flag("-include")
        .flag("src/shim.h")
        .std("c11")
        .warnings_into_errors(true)
        .opt_level(1)
        .compile("db4b_firmware");
}
