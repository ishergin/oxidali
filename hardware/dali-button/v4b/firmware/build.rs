use std::env;

const SCRIPTS: [(&str, &str); 3] = [("db4b-device", "device.ld"), ("db4b-boot", "boot.ld"), ("db4b-speed", "flash.ld")];

fn main() {
    let folder = env::var("CARGO_MANIFEST_DIR").expect("cargo names the package folder");
    for (image, script) in SCRIPTS {
        println!("cargo:rustc-link-arg-bin={image}=-T{folder}/{script}");
        println!("cargo:rerun-if-changed={script}");
    }
}
