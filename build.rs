use std::{env, path::PathBuf, process::Command};
fn main() {
    println!("cargo:rerun-if-changed=android.rs");
    println!("cargo:rerun-if-env-changed=ANDROID_NDK_HOME");
    let ndk = PathBuf::from(
        env::var_os("ANDROID_NDK_HOME")
            .expect("Set ANDROID_NDK_HOME to the Android NDK directory (see README)"),
    );
    for (abi, target, clang) in [
        (
            "arm64-v8a",
            "aarch64-linux-android",
            "aarch64-linux-android",
        ),
        (
            "armeabi-v7a",
            "armv7-linux-androideabi",
            "armv7a-linux-androideabi",
        ),
    ] {
        let linker = ndk.join(format!(
            "toolchains/llvm/prebuilt/linux-x86_64/bin/{clang}21-clang"
        ));
        let out = PathBuf::from(env::var_os("OUT_DIR").unwrap()).join(abi);
        assert!(
            Command::new(env::var_os("RUSTC").unwrap())
                .args([
                    "android.rs",
                    "--edition=2024",
                    "--target",
                    target,
                    "-C",
                    &format!("linker={}", linker.display()),
                    "-Cstrip=symbols",
                    "-O",
                    "-o"
                ])
                .arg(out)
                .status()
                .unwrap()
                .success(),
            "Check NDK and rustup target add {target}"
        );
    }
}
