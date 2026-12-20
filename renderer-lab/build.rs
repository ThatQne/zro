fn main() {
    // Windows resources linked by the desktop crate do not propagate to a
    // separate binary crate. TaskDialogIndirect needs Common Controls v6.
    #[cfg(windows)]
    {
        println!("cargo:rerun-if-changed=../src-tauri/icons/icon.ico");
        winres::WindowsResource::new()
            .set_icon("../src-tauri/icons/icon.ico")
            .set_manifest(r#"<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
              <dependency><dependentAssembly>
                <assemblyIdentity type="win32" name="Microsoft.Windows.Common-Controls" version="6.0.0.0"
                 processorArchitecture="*" publicKeyToken="6595b64144ccf1df" language="*" />
              </dependentAssembly></dependency>
            </assembly>"#)
            .compile().expect("zro lab Windows resources");
    }
}
