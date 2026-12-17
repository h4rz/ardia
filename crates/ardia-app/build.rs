use std::env;
use std::path::{Path, PathBuf};
use std::process::Command;

fn output(program: &str, args: &[&str]) -> Option<String> {
    let out = Command::new(program).args(args).output().ok()?;
    out.status
        .success()
        .then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
        .filter(|text| !text.is_empty())
}

fn swift_sources(dir: &Path) -> Vec<PathBuf> {
    let mut sources: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|entries| {
            entries
                .filter_map(Result::ok)
                .map(|entry| entry.path())
                .filter(|path| path.extension().is_some_and(|ext| ext == "swift"))
                .collect()
        })
        .unwrap_or_default();
    sources.sort();
    sources
}

struct SwiftModule {
    directory: &'static str,
    module: &'static str,
    library: &'static str,
    cfg: &'static str,
    dynamic: bool,
    failure: &'static str,
}

fn modules() -> Vec<SwiftModule> {
    vec![
        SwiftModule {
            directory: "swift/translate",
            module: "ArdiaTranslate",
            library: "ardia_translate",
            cfg: "translate_shim",
            dynamic: true,
            failure: "swiftc couldn't build the translation shim, so page translation is off",
        },
        SwiftModule {
            directory: "swift/popovers",
            module: "ArdiaPopovers",
            library: "ardia_popovers",
            cfg: "popover_shim",
            dynamic: false,
            failure: "swiftc couldn't build the native popovers, so they fall back to the built-in panels",
        },
    ]
}

fn link_flags(module: &SwiftModule) -> Vec<String> {
    if !module.dynamic {
        return vec!["-static".to_owned()];
    }
    let install_name = format!("@rpath/lib{}.dylib", module.library);
    [
        "-install_name",
        &install_name,
        "-weak_framework",
        "Translation",
    ]
    .iter()
    .flat_map(|flag| ["-Xlinker".to_owned(), (*flag).to_owned()])
    .collect()
}

fn beside_binary(out_dir: &str, library: &Path) {
    let Some(profile) = Path::new(out_dir)
        .ancestors()
        .find(|dir| dir.file_name().is_some_and(|name| name == "build"))
        .and_then(Path::parent)
    else {
        return;
    };
    let Some(name) = library.file_name() else {
        return;
    };
    if let Err(problem) = std::fs::copy(library, profile.join(name)) {
        println!(
            "cargo:warning=the translation library didn't reach {}: {problem}",
            profile.display()
        );
    }
}

fn build_module(module: &SwiftModule, manifest: &str, out_dir: &str, arch: &str) -> bool {
    let sources = swift_sources(&Path::new(manifest).join(module.directory));
    if sources.is_empty() {
        return false;
    }
    let extension = if module.dynamic { "dylib" } else { "a" };
    let library = Path::new(out_dir).join(format!("lib{}.{extension}", module.library));
    let target = format!("{arch}-apple-macos12.0");
    let built = Command::new("xcrun")
        .args(["swiftc", "-parse-as-library", "-emit-library"])
        .args(link_flags(module))
        .args([
            "-module-name",
            module.module,
            "-target",
            &target,
            "-O",
            "-swift-version",
            "5",
            "-o",
        ])
        .arg(&library)
        .args(&sources)
        .status()
        .is_ok_and(|status| status.success());
    if !built {
        println!("cargo:warning={}", module.failure);
        return false;
    }
    println!("cargo:rustc-cfg={}", module.cfg);
    if module.dynamic {
        println!(
            "cargo:rustc-env=ARDIA_TRANSLATE_DYLIB={}",
            library.display()
        );
        beside_binary(out_dir, &library);
        return false;
    }
    println!("cargo:rustc-link-search=native={out_dir}");
    println!("cargo:rustc-link-lib=static={}", module.library);
    true
}

fn main() {
    println!("cargo:rustc-check-cfg=cfg(translate_shim)");
    println!("cargo:rustc-check-cfg=cfg(popover_shim)");
    println!("cargo:rerun-if-changed=swift/translate");
    println!("cargo:rerun-if-changed=swift/popovers");
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-env-changed=ARDIA_LINK_CHROMIUM_FRAMEWORK");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rustc-link-arg-bin=ardia=-Wl,-exported_symbol,__mh_execute_header");
    if let Ok(framework) = env::var("ARDIA_LINK_CHROMIUM_FRAMEWORK")
        && !framework.is_empty()
        && Path::new(&framework).is_file()
    {
        println!("cargo:rustc-link-arg-bin=ardia=-Wl,-weak_library,{framework}");
    }
    let arch = match env::var("CARGO_CFG_TARGET_ARCH").as_deref() {
        Ok("aarch64") => "arm64",
        Ok("x86_64") => "x86_64",
        _ => return,
    };
    let (Ok(manifest), Ok(out_dir)) = (env::var("CARGO_MANIFEST_DIR"), env::var("OUT_DIR")) else {
        return;
    };
    let mut linked = false;
    for module in modules() {
        linked |= build_module(&module, &manifest, &out_dir, arch);
    }
    if !linked {
        return;
    }
    if let Some(sdk) = output("xcrun", &["--sdk", "macosx", "--show-sdk-path"]) {
        println!("cargo:rustc-link-search=native={sdk}/usr/lib/swift");
    }
    if let Some(swiftc) = output("xcrun", &["--find", "swiftc"])
        && let Some(toolchain) = Path::new(&swiftc).parent().and_then(Path::parent)
    {
        println!(
            "cargo:rustc-link-search=native={}",
            toolchain.join("lib/swift/macosx").display()
        );
    }
    println!("cargo:rustc-link-arg=-Wl,-rpath,/usr/lib/swift");
}
