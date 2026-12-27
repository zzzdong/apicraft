// Build script: embed Windows application icon and version resource into the exe.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");

    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let out_dir = std::env::var("OUT_DIR").unwrap();
        let ico_path = format!("{}/assets/icons/api-launch.ico", manifest_dir).replace('\\', "/");

        let version = std::env::var("CARGO_PKG_VERSION").unwrap_or_default();
        let mut quad = [0u16; 4];
        for (slot, part) in quad.iter_mut().zip(version.split('.')) {
            *slot = part.parse().unwrap_or(0);
        }
        let numeric_version = format!("{},{},{},{}", quad[0], quad[1], quad[2], quad[3]);

        // 生成带绝对路径的 .rc 到 OUT_DIR，避免污染源码目录
        let rc_content = format!(
            r#"IDI_APPICON ICON "{}"

1 VERSIONINFO
FILEVERSION {numeric_version}
PRODUCTVERSION {numeric_version}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "zzzdong"
            VALUE "FileDescription", "APICraft - A modern HTTP client for API testing"
            VALUE "FileVersion", "{version}"
            VALUE "InternalName", "apicraft"
            VALUE "LegalCopyright", "Copyright (c) 2026 zzzdong <kuwater@163.com>"
            VALUE "OriginalFilename", "apicraft.exe"
            VALUE "ProductName", "APICraft"
            VALUE "ProductVersion", "{version}"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x409, 0x4B0
    END
END
"#,
            ico_path
        );

        let rc_path = format!("{}\\apicraft.rc", out_dir);
        std::fs::write(&rc_path, &rc_content).unwrap();

        embed_resource::compile(&rc_path, embed_resource::NONE)
            .manifest_required()
            .expect("embed Windows icon and version resource");
        println!("cargo:rerun-if-changed=assets/icons/api-launch.ico");
    }
}
