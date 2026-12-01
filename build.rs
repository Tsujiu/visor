use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

fn main() {
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }
    let manifest = PathBuf::from(env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR"));
    let ico = manifest.join("assets").join("moldura.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    if !ico.is_file() {
        panic!("ícone ausente: {}", ico.display());
    }

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR"));
    let rc_path = out_dir.join("visor.rc");
    let manifest_path = out_dir.join("visor.manifest");
    let ico_rc = ico.to_string_lossy().replace('\\', "/");
    let manifest_rc = manifest_path.to_string_lossy().replace('\\', "/");

    let pkg_version = env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.5".to_string());
    let mut parts = pkg_version.split('.');
    let major: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let minor: u32 = parts.next().and_then(|s| s.parse().ok()).unwrap_or(0);
    let patch_part = parts.next().unwrap_or("0");
    let patch: u32 = patch_part
        .split('-')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0);

    fs::write(
        &manifest_path,
        format!(
            r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <assemblyIdentity version="{major}.{minor}.{patch}.0" processorArchitecture="amd64" name="Tsujiu.VISOR" type="win32"/>
  <description>VISOR - Visualizador de Imagens para Windows</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application>
      <supportedOS Id="{{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}}"/>
      <supportedOS Id="{{1f676c76-80e1-4239-95bb-83d0f6d0da78}}"/>
      <supportedOS Id="{{4a2f28e3-53b9-4441-ba9c-d69d4a4a6e38}}"/>
      <supportedOS Id="{{35138b9a-5d96-4fbd-8e2d-a2440225f93a}}"/>
    </application>
  </compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3">
    <windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
      <longPathAware xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">true</longPathAware>
      <activeCodePage xmlns="http://schemas.microsoft.com/SMI/2019/WindowsSettings">UTF-8</activeCodePage>
    </windowsSettings>
  </application>
  <dependency>
    <dependentAssembly>
      <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0" processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*"/>
    </dependentAssembly>
  </dependency>
</assembly>
"#
        ),
    )
    .expect("manifesto do aplicativo");

    fs::write(
        &rc_path,
        format!(
            r#"1 ICON "{ico_rc}"
1 24 "{manifest_rc}"
1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEFLAGSMASK 0x3f
FILEFLAGS 0
FILEOS 0x40004
FILETYPE 0x1
FILESUBTYPE 0
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "000004b0"
    BEGIN
      VALUE "FileDescription", "Visualizador de imagens"
      VALUE "ProductName", "Visor"
      VALUE "FileVersion", "{pkg_version}"
      VALUE "ProductVersion", "{pkg_version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x0, 0x04b0
  END
END
"#
        ),
    )
    .expect("script do ícone");

    if let Some(windres) = find_windres() {
        let obj_path = out_dir.join("visor-icon.o");
        let status = Command::new(&windres)
            .arg(&rc_path)
            .args(["-O", "coff", "-o"])
            .arg(&obj_path)
            .status()
            .unwrap_or_else(|err| panic!("windres não encontrado ({windres}): {err}"));
        if !status.success() {
            panic!("windres falhou");
        }
        println!("cargo:rustc-link-arg={}", obj_path.display());
    } else if let Some(rc_exe) = find_windows_sdk_rc() {
        let res_path = out_dir.join("visor.res");
        let status = Command::new(&rc_exe)
            .arg("/nologo")
            .arg("/fo")
            .arg(&res_path)
            .arg(&rc_path)
            .status()
            .unwrap_or_else(|err| panic!("rc.exe falhou ({rc_exe}): {err}"));
        if !status.success() {
            panic!("rc.exe falhou");
        }
        println!("cargo:rustc-link-arg={}", res_path.display());
    } else {
        panic!("Nem windres nem Windows SDK rc.exe foram encontrados para compilar visor.rc");
    }
}

fn find_windres() -> Option<String> {
    if Command::new("windres").arg("--version").output().is_ok() {
        return Some("windres".to_owned());
    }
    let paths = [
        r"C:\msys64\ucrt64\bin\windres.exe",
        r"C:\msys64\mingw64\bin\windres.exe",
        r"C:\msys64\usr\bin\windres.exe",
    ];
    for p in paths {
        if std::path::Path::new(p).is_file() {
            return Some(p.to_owned());
        }
    }
    None
}

fn find_windows_sdk_rc() -> Option<String> {
    if Command::new("rc").arg("/?").output().is_ok() {
        return Some("rc".to_owned());
    }
    let base = std::path::Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = fs::read_dir(base).ok()?;
    let mut candidates: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|entry| entry.path().join(r"x64\rc.exe")))
        .filter(|p| p.is_file())
        .collect();
    candidates.sort();
    candidates.pop().map(|p| p.to_string_lossy().into_owned())
}
