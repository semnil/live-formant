fn main() {
    println!("cargo:rerun-if-env-changed=LF_NATIVE_LIB_DIR");
    if std::env::var_os("CARGO_FEATURE_NATIVE").is_some()
        && std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("macos")
        && let Ok(dir) = std::env::var("LF_NATIVE_LIB_DIR")
    {
        println!("cargo:rerun-if-changed={dir}/liblf_native.a");
        println!("cargo:rustc-link-search=native={dir}");
        println!("cargo:rustc-link-lib=static=lf_native");
        for lib in ["AppKit", "Foundation", "CoreGraphics"] {
            println!("cargo:rustc-link-lib=framework={lib}")
        }
        println!("cargo:rustc-link-lib=c++");
        println!(
            "cargo:rustc-link-arg-cdylib=-Wl,-install_name,@rpath/Live Formant.clap/Contents/MacOS/Live Formant"
        );
    }
}
