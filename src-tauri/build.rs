fn main() {
    // libvips is linked by the vips-pipeline crate's build script.
    // Tauri build will embed Windows resources (icons) if RC.EXE is available.
    tauri_build::build()
}
