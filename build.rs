//! Icône et informations de version de netpick.exe. Le nom affiché par la demande
//! d'autorisation de Windows vient de `FileDescription`.

use std::{env, fs, path::Path};

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=assets/windows/netpick.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let var = |name: &str| env::var(name).expect(name);
    let version = var("CARGO_PKG_VERSION");
    let numbers = format!(
        "{},{},{},0",
        var("CARGO_PKG_VERSION_MAJOR"),
        var("CARGO_PKG_VERSION_MINOR"),
        var("CARGO_PKG_VERSION_PATCH")
    );
    // GPUI charge l'icône de la fenêtre par l'identifiant 1.
    let script = format!(
        r#"1 ICON "netpick.ico"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040C04B0"
    BEGIN
      VALUE "FileDescription", "NetPick"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "netpick"
      VALUE "OriginalFilename", "netpick.exe"
      VALUE "ProductName", "NetPick"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x040C, 1200
  END
END
"#
    );
    let path = Path::new(&var("OUT_DIR")).join("netpick.rc");
    fs::write(&path, script).unwrap();
    let icons = Path::new(&var("CARGO_MANIFEST_DIR")).join("assets/windows");
    embed_resource::compile(&path, embed_resource::ParamsIncludeDirs([icons])).manifest_required().unwrap();
}
