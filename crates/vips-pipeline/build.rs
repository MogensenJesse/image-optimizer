//! Links libvips for this crate and every crate that depends on it.
//!
//! The libvips-rs bindings crate ships no build script of its own, so this one
//! tells cargo where the libraries are. It emits `rustc-link-lib` and
//! `rustc-link-search`, which reach the final binary of a dependent crate
//! (`rustc-link-arg` would only apply to this crate's own tests).
//!
//! Development setup (Windows x64):
//!   1. Download vips-dev-x64-web-8.18.7.zip from
//!      https://github.com/libvips/build-win64-mxe/releases/tag/v8.18.7
//!   2. Extract to <image-optimizer>/vendor/libvips-native/
//!   3. Nothing else: debug builds copy the DLLs next to the executables
//!      (see `copy_dlls_for_dev`). Release builds bundle them: a dependent's
//!      build script finds the folder as `DEP_VIPS_ROOT` (from `links = "vips"`).
//!
//! The VIPS_DIR environment variable overrides the default location.

fn main() {
    // Re-run whenever the override env-var changes.
    println!("cargo:rerun-if-env-changed=VIPS_DIR");

    let vips_dir = std::env::var("VIPS_DIR").unwrap_or_else(|_| {
        // Default: <image-optimizer>/vendor/libvips-native, two levels above this crate
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .ancestors()
            .nth(2)
            .expect("crates/vips-pipeline must be inside the image-optimizer folder");
        root.join("vendor").join("libvips-native").to_string_lossy().to_string()
    });
    println!("cargo:root={vips_dir}");

    let lib_dir = std::path::Path::new(&vips_dir).join("lib");

    if cfg!(target_os = "windows") {
        // Re-run when the libvips folders appear, disappear or change (a
        // version upgrade), so a stale "not found" or old DLL copy never sticks.
        println!("cargo:rerun-if-changed={}", lib_dir.display());
        println!(
            "cargo:rerun-if-changed={}",
            std::path::Path::new(&vips_dir).join("bin").display()
        );

        assert!(
            lib_dir.exists(),
            "libvips vendor directory not found at '{vips_dir}'.\n\
             Download vips-dev-x64-web-8.18.7.zip from \
             https://github.com/libvips/build-win64-mxe/releases/tag/v8.18.7 \
             and extract it to vendor/libvips-native/ (or set VIPS_DIR)."
        );

        println!("cargo:rustc-link-search=native={}", lib_dir.display());
        println!("cargo:rustc-link-lib=dylib=libvips");
        // GLib symbols (g_free, g_object_unref, …) called directly by
        // libvips_rs's image.rs must also be explicitly linked.
        println!("cargo:rustc-link-lib=dylib=libglib-2.0");
        println!("cargo:rustc-link-lib=dylib=libgobject-2.0");

        copy_dlls_for_dev(&vips_dir);

        // Compile a thin C shim that provides symbols removed or renamed
        // between the libvips version that libvips-rs 8.15.1 was generated
        // against and the 8.18.7 Windows binaries we ship.
        build_compat_shim(&vips_dir);
    } else {
        // macOS / Linux: use pkg-config to discover vips and all its
        // transitive dependencies (glib, gobject, etc.).  libvips-rs
        // calls GLib symbols directly, and on macOS the linker does NOT
        // resolve them transitively through libvips.dylib.
        if let Some(flags) = pkg_config_libs("vips") {
            emit_link_flags(&flags);
        } else {
            // Fallback when pkg-config is unavailable or cannot resolve vips.pc.
            // VIPS_DIR is the Homebrew prefix of vips; libgobject lives in the
            // glib formula dir, so -L<vips>/lib alone does not find it. Homebrew
            // links every formula's libraries into <brew prefix>/lib, which the
            // linker searches by itself on Intel Macs (/usr/local) but not on
            // Apple Silicon (/opt/homebrew).
            if lib_dir.exists() {
                println!("cargo:rustc-link-search=native={}", lib_dir.display());
            }
            if let Some(brew_lib) = command_output("brew", &["--prefix"])
                .map(|prefix| std::path::Path::new(&prefix).join("lib"))
                .filter(|dir| dir.is_dir())
            {
                println!("cargo:rustc-link-search=native={}", brew_lib.display());
            }
            println!("cargo:rustc-link-lib=vips");
            println!("cargo:rustc-link-lib=gobject-2.0");
            println!("cargo:rustc-link-lib=glib-2.0");
        }
    }
}

/// Turns `pkg-config --libs` output into cargo link instructions: `-L` into a
/// search path, `-l` into a library, `-framework X` into a framework.
fn emit_link_flags(flags: &str) {
    let mut words = flags.split_whitespace();
    while let Some(word) = words.next() {
        if let Some(dir) = word.strip_prefix("-L") {
            println!("cargo:rustc-link-search=native={dir}");
        } else if let Some(lib) = word.strip_prefix("-l") {
            println!("cargo:rustc-link-lib={lib}");
        } else if word == "-framework" {
            if let Some(framework) = words.next() {
                println!("cargo:rustc-link-lib=framework={framework}");
            }
        } else {
            println!("cargo:warning=Ignored pkg-config flag for vips: {word}");
        }
    }
}

/// Debug builds only: copies the libvips DLLs next to the executables Cargo
/// produces (`target/debug` for the app, `target/debug/deps` for tests), so
/// `tauri dev` and `cargo test` start without editing PATH. A DLL is replaced
/// when its size differs, which covers a libvips upgrade.
fn copy_dlls_for_dev(vips_dir: &str) {
    if std::env::var("PROFILE").as_deref() != Ok("debug") {
        return;
    }

    // OUT_DIR is <target>/debug/build/<package>-<hash>/out
    let out_dir = std::path::PathBuf::from(std::env::var("OUT_DIR").expect("OUT_DIR must be set by Cargo"));
    let Some(profile_dir) = out_dir.ancestors().nth(3) else {
        return;
    };
    let Ok(entries) = std::fs::read_dir(std::path::Path::new(vips_dir).join("bin")) else {
        return;
    };

    for entry in entries.flatten() {
        let src = entry.path();
        if src.extension().is_none_or(|ext| !ext.eq_ignore_ascii_case("dll")) {
            continue;
        }
        let src_len = entry.metadata().map(|m| m.len()).ok();

        for dest_dir in [profile_dir.to_path_buf(), profile_dir.join("deps")] {
            let dest = dest_dir.join(entry.file_name());
            let up_to_date = std::fs::metadata(&dest).map(|m| m.len()).ok() == src_len;
            if !up_to_date && let Err(e) = std::fs::copy(&src, &dest) {
                // Most likely the dev app is running and has the DLL locked.
                println!("cargo:warning=Could not copy {}: {e}", src.display());
            }
        }
    }
}

/// Runs `pkg-config --libs <package>` and returns the flags on success. A
/// failure is shown as a build warning, with pkg-config's reason.
///
/// Builds are native (Homebrew on Apple Silicon and on Intel each have their
/// own pkg-config search path), so the environment is used as it is.
fn pkg_config_libs(package: &str) -> Option<String> {
    command_output("pkg-config", &["--libs", package])
}

/// The trimmed output of a command, or `None` (with a build warning) when it
/// cannot run, fails or prints nothing.
fn command_output(program: &str, args: &[&str]) -> Option<String> {
    let line = format!("{program} {}", args.join(" "));
    match std::process::Command::new(program).args(args).output() {
        Ok(o) if o.status.success() => {
            Some(String::from_utf8_lossy(&o.stdout).trim().to_string()).filter(|s| !s.is_empty())
        }
        Ok(o) => {
            let why = String::from_utf8_lossy(&o.stderr).split_whitespace().collect::<Vec<_>>().join(" ");
            println!("cargo:warning=`{line}` failed ({}): {why}", o.status);
            None
        }
        Err(e) => {
            println!("cargo:warning=`{line}` could not run: {e}");
            None
        }
    }
}

/// Compiles `libvips_compat.c` into a static archive. `cc` emits the
/// `rustc-link-lib=static` and search path that carry it to the binary.
fn build_compat_shim(vips_dir: &str) {
    let include_dir = std::path::Path::new(vips_dir).join("include");

    let mut build = cc::Build::new();
    build.file("libvips_compat.c");

    if include_dir.exists() {
        build.include(&include_dir);
    }

    build.compile("libvips_compat");

    println!("cargo:rerun-if-changed=libvips_compat.c");
}
