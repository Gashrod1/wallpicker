fn main() {
    // libsteam_api.so est installée à côté : ~/.local/lib/wallpicker
    println!("cargo:rustc-link-arg-bins=-Wl,-rpath,$ORIGIN/../lib/wallpicker");
    println!("cargo:rerun-if-changed=build.rs");
}
