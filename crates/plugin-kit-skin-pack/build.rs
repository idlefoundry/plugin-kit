// A public release's key gate: on when a release sets `<PREFIX>_PUBLIC_RELEASE=1` or the Mac's
// `<PREFIX>_REQUIRE_NOTARIZATION=1`, not by Cargo's profile, so that CI's release and bundle
// builds of every change keep building while the slot is empty (the CA-72's decisions.md
// R-SKIN-KEYS). The prefixes are the kit-wide `IDLEFOUNDRY` and `PLUGIN_KIT`, the CA-72's
// `CA72`, and any others a plug-in's release names in `PLUGIN_KIT_RELEASE_PREFIXES`, separated
// by commas: with `PLUGIN_KIT_RELEASE_PREFIXES=MYPLUGIN`, `MYPLUGIN_PUBLIC_RELEASE=1` is the
// gate too.
const PREFIXES: &[&str] = &["IDLEFOUNDRY", "PLUGIN_KIT", "CA72"];
const MORE_PREFIXES: &str = "PLUGIN_KIT_RELEASE_PREFIXES";

fn main() {
    println!("cargo:rustc-check-cfg=cfg(skin_pack_release)");
    println!("cargo:rerun-if-env-changed={MORE_PREFIXES}");
    let more = std::env::var(MORE_PREFIXES).unwrap_or_default();
    let named =
        |p: &&str| !p.is_empty() && p.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
    let on = |name: &str| std::env::var(name).as_deref() == Ok("1");
    let mut release = false;
    for p in PREFIXES
        .iter()
        .copied()
        .chain(more.split(',').map(str::trim).filter(named))
    {
        for v in ["PUBLIC_RELEASE", "REQUIRE_NOTARIZATION"] {
            let name = format!("{p}_{v}");
            println!("cargo:rerun-if-env-changed={name}");
            release |= on(&name);
        }
    }
    if release {
        println!("cargo:rustc-cfg=skin_pack_release");
    }
}
