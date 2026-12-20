//! `panther-tsf/` を作る（`../build.rs` が呼ぶ）。入力欄のあるアプリのプロセスに読み込まれるので、64 ビットと 32 ビットの両方を作り、
//! C++ のランタイムは DLL に含める（読み込む側の PC に無いことがある）。

use std::path::Path;

use crate::windows::Result;

pub fn build(work: &Path, out: &Path) -> Result<()> {
    for (target, name) in [
        ("x86_64-pc-windows-msvc", "panther-tsf-x64"),
        ("i686-pc-windows-msvc", "panther-tsf-x86"),
    ] {
        let compiler = cc::windows_registry::find_tool(target, "cl.exe")
            .ok_or("the C++ build tools of Visual Studio were not found")?;
        let mut objects = work.join(name).into_os_string();
        objects.push(".obj");
        let mut to = std::ffi::OsString::from("/Fe");
        to.push(out.join(format!("{name}.dll")));
        let mut object = std::ffi::OsString::from("/Fo");
        object.push(&objects);
        let output = compiler
            .to_command()
            .args([
                "/nologo",
                "/LD",
                "/std:c++17",
                "/utf-8",
                "/EHsc",
                "/O2",
                "/MT",
                "/W4",
                "/WX",
                "/guard:cf",
            ])
            .arg("tsf/desktop.cpp")
            .args([object, to])
            .args([
                "/link",
                "/DEF:tsf/desktop.def",
                "/NOIMPLIB",
                "/NOEXP",
                "/guard:cf",
                "/Brepro",
            ])
            .args([
                "user32.lib",
                "gdi32.lib",
                "ole32.lib",
                "oleaut32.lib",
                "advapi32.lib",
                "bcrypt.lib",
                "uuid.lib",
                "runtimeobject.lib",
            ])
            .output()?;
        if !output.status.success() {
            return Err(String::from_utf8_lossy(&output.stdout)
                .trim()
                .to_string()
                .into());
        }
    }
    Ok(())
}
