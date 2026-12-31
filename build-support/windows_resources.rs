// SPDX-License-Identifier: GPL-3.0-or-later

// Shared by the build scripts of the Windows executables, through `include!`.

/// Gives this package's executables the Confey icon and product details. A no-op elsewhere.
fn embed_windows_resources() {
    let var = |name: &str| std::env::var(name).expect("set by cargo");
    let root = std::path::PathBuf::from(var("CARGO_MANIFEST_DIR")).join("../..");
    // Resource compilers read backslashes in quoted paths as escapes.
    let icon = root
        .join("assets/brand/confey.ico")
        .display()
        .to_string()
        .replace('\\', "/");
    println!("cargo:rerun-if-changed={icon}");

    let name = var("CARGO_PKG_NAME");
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{},0",
        var("CARGO_PKG_VERSION_MAJOR"),
        var("CARGO_PKG_VERSION_MINOR"),
        var("CARGO_PKG_VERSION_PATCH"),
    );
    let script = format!(
        r#"1 ICON "{icon}"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904b0"
    BEGIN
      VALUE "FileDescription", "Confey"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "{name}"
      VALUE "OriginalFilename", "{name}.exe"
      VALUE "ProductName", "Confey"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    );
    let path = std::path::PathBuf::from(var("OUT_DIR")).join("confey.rc");
    std::fs::write(&path, script).expect("failed to write the resource script");
    embed_resource::compile(&path, embed_resource::NONE)
        .manifest_required()
        .expect("failed to compile the Windows resources");
}
