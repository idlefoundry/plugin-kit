fn main() {
    println!("cargo::rustc-cfg=fitted_ota");
    println!("cargo::rerun-if-changed=build.rs");
}
