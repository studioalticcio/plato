use std::env;

fn main() {
    let target = env::var("TARGET").unwrap();

    // Cross-compiling for Kobo.
    if target == "arm-unknown-linux-gnueabihf" {
        println!("cargo:rustc-env=PKG_CONFIG_ALLOW_CROSS=1");
        println!("cargo:rustc-link-search=target/mupdf_wrapper/Kobo");
        println!("cargo:rustc-link-search=libs");
        println!("cargo:rustc-link-lib=dylib=stdc++");
    // Cross-compiling for Android (Boox).
    } else if target == "aarch64-linux-android" {
        let thirdparty = env::var("PLATO_THIRDPARTY")
            .unwrap_or_else(|_| "thirdparty".to_string());
        println!("cargo:rustc-link-search=target/mupdf_wrapper/Android");
        println!("cargo:rustc-link-search={}/mupdf/build/release", thirdparty);
        println!("cargo:rustc-link-search={}/freetype2/objs/.libs", thirdparty);
        println!("cargo:rustc-link-search={}/harfbuzz/build/src", thirdparty);
        println!("cargo:rustc-link-search={}/gumbo/.libs", thirdparty);
        println!("cargo:rustc-link-search={}/jbig2dec/.libs", thirdparty);
        println!("cargo:rustc-link-search={}/libjpeg/.libs", thirdparty);
        println!("cargo:rustc-link-search={}/openjpeg/build/bin", thirdparty);
        println!("cargo:rustc-link-search={}/zlib", thirdparty);
        println!("cargo:rustc-link-search={}/bzip2", thirdparty);
        println!("cargo:rustc-link-search={}/libpng/.libs", thirdparty);
        println!("cargo:rustc-link-search={}/djvulibre/libdjvu/.libs", thirdparty);
        println!("cargo:rustc-link-lib=dylib=c++");
    // Handle the Linux and macOS platforms.
    } else {
        let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap();
        match target_os.as_ref() {
            "linux" => {
                println!("cargo:rustc-link-search=target/mupdf_wrapper/Linux");
                println!("cargo:rustc-link-lib=dylib=stdc++");
            },
            "macos" => {
                println!("cargo:rustc-link-search=target/mupdf_wrapper/Darwin");
                println!("cargo:rustc-link-lib=dylib=c++");
            },
            _ => panic!("Unsupported platform: {}.", target_os),
        }

        println!("cargo:rustc-link-lib=mupdf-third");
    }

    println!("cargo:rustc-link-lib=z");
    println!("cargo:rustc-link-lib=bz2");
    println!("cargo:rustc-link-lib=jpeg");
    println!("cargo:rustc-link-lib=png16");
    println!("cargo:rustc-link-lib=gumbo");
    println!("cargo:rustc-link-lib=openjp2");
    println!("cargo:rustc-link-lib=jbig2dec");
}
