// Compile the C++ shim over LG's StarfishMediaAPIs and link the TV's media
// libraries (stubs from the webOS SDK sysroot at build time).
//
// SMP_CXX11_ABI=0|1 selects the std::string ABI of the shim; it must match how
// the TV's libplayerAPIs.so was built (its Feed symbol tells: "FeedB5cxx11"
// = new ABI).

fn main() {
    let sysroot = std::env::var("WEBOS_SYSROOT").expect("WEBOS_SYSROOT (set in .cargo/config.toml)");
    let abi = std::env::var("SMP_CXX11_ABI").unwrap_or_else(|_| "1".into());
    cc::Build::new()
        .cpp(true)
        .file("shim/starfish_c.cpp")
        .flag("-std=c++11")
        .flag("-Wno-unused-parameter")
        .define("_GLIBCXX_USE_CXX11_ABI", abi.as_str())
        .include(format!("{}/usr/include/starfish-media-pipeline", sysroot))
        .include(format!("{}/usr/include/appswitching-control-block", sysroot))
        .compile("starfish_c");
    println!("cargo:rustc-link-lib=dylib=playerAPIs");
    println!("cargo:rustc-link-lib=dylib=AcbAPI");
    println!("cargo:rustc-link-lib=dylib=stdc++");
    println!("cargo:rerun-if-changed=shim/starfish_c.cpp");
    println!("cargo:rerun-if-env-changed=SMP_CXX11_ABI");
}
