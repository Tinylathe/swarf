//! Adds the icon, the manifest and the version to the exe.
//! Uses the resource compiler of the toolchain: rc.exe (Visual Studio) or windres (MinGW).

use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=assets");
    println!("cargo:rerun-if-env-changed=RC");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let root = env::var("CARGO_MANIFEST_DIR").unwrap().replace('\\', "/");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let version = env::var("CARGO_PKG_VERSION").unwrap();
    let numbers = format!("{},0", version.split('-').next().unwrap().replace('.', ","));
    let script = format!(
        r#"1 ICON "{root}/assets/swarf.ico"
1 24 "{root}/assets/swarf.manifest"
1 VERSIONINFO
FILEVERSION {numbers}
PRODUCTVERSION {numbers}
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "Tinylathe"
      VALUE "FileDescription", "Swarf"
      VALUE "FileVersion", "{version}"
      VALUE "LegalCopyright", "Tinylathe, MIT licence"
      VALUE "OriginalFilename", "Swarf.exe"
      VALUE "ProductName", "Swarf"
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
    let rc = out.join("swarf.rc");
    fs::write(&rc, script).unwrap();

    let msvc = env::var("CARGO_CFG_TARGET_ENV").as_deref() == Ok("msvc");
    let built = out.join(if msvc { "swarf.res" } else { "swarf.o" });
    let mut names: Vec<String> = env::var("RC").into_iter().collect();
    if msvc {
        names.extend(windows_kit());
        names.push("rc.exe".into());
    }
    names.extend(["x86_64-w64-mingw32-windres".into(), "windres".into()]);
    for name in names {
        let mut command = Command::new(&name);
        if name.contains("windres") {
            command.arg("-O").arg(if msvc { "res" } else { "coff" }).arg("-i").arg(&rc).arg("-o").arg(&built);
        } else {
            command.arg("/nologo").arg("/fo").arg(&built).arg(&rc);
        }
        if command.status().is_ok_and(|s| s.success()) {
            println!("cargo:rustc-link-arg-bins={}", built.display());
            return;
        }
    }
    // Without the manifest the window would be blurry, so this must not pass unseen.
    panic!("no resource compiler found: set RC to the path of rc.exe or windres");
}

/// rc.exe comes with the Windows SDK but is not on the PATH. The newest version comes first.
fn windows_kit() -> Vec<String> {
    let Ok(base) = env::var("ProgramFiles(x86)") else { return vec![] };
    let Ok(list) = fs::read_dir(PathBuf::from(base).join("Windows Kits/10/bin")) else { return vec![] };
    let mut found: Vec<_> = list.flatten().map(|e| e.path().join("x64/rc.exe")).filter(|p| p.exists()).collect();
    found.sort();
    found.iter().rev().map(|p| p.display().to_string()).collect()
}
