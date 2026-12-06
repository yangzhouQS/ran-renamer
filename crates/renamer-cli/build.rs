fn main() {
    #[cfg(target_os = "windows")]
    {
        let mut res = winres::WindowsResource::new();
        res.set_icon("../../assets/icon.ico");
        res.set("FileDescription", "ReNamer CLI — 批量重命名命令行");
        res.set("ProductName", "ReNamer");
        res.set("LegalCopyright", "MIT License");
        res.set("OriginalFilename", "renamer.exe");
        println!("cargo:rerun-if-changed=../../assets/icon.ico");
        res.compile().expect("windows resource compile failed");
    }
}
