// Build script: embed Windows application icon resource into the exe
fn main() {
    if std::env::var("CARGO_CFG_WINDOWS").is_ok() {
        let manifest_dir = std::env::var("CARGO_MANIFEST_DIR").unwrap();
        let ico_path = format!("{}\\assets\\icons\\api-launch.ico", manifest_dir);

        // 生成带绝对路径的 .rc 文件，避免相对路径解析问题
        let rc_content = format!(
            r#"IDI_APPICON ICON "{}"

1 VERSIONINFO
FILEVERSION 0,0,1,0
PRODUCTVERSION 0,0,1,0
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
            VALUE "FileVersion", "0.0.1"
            VALUE "InternalName", "apicraft"
            VALUE "LegalCopyright", "Copyright (c) 2026 zzzdong <kuwater@163.com>"
            VALUE "OriginalFilename", "apicraft.exe"
            VALUE "ProductName", "APICraft"
            VALUE "ProductVersion", "0.0.1"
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

        let rc_path = format!("{}\\resources\\app.rc", manifest_dir);
        std::fs::create_dir_all(format!("{}\\resources", manifest_dir)).unwrap();
        std::fs::write(&rc_path, &rc_content).unwrap();

        let _ = embed_resource::compile(&rc_path, embed_resource::NONE);
        println!("cargo:rerun-if-changed=assets/icons/api-launch.ico");
    }
}
