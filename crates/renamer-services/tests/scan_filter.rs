use renamer_services::scan::*;
use camino::Utf8PathBuf;

#[test]
fn include_log_filter() {
    let filters = ScanFilters {
        include: vec!["*.log".into()],
        exclude: vec![],
        recursive: true,
        include_folders: true,
        include_hidden: false,
        include_system: false,
        include_root: false,
    };
    let r = scan_directory(&Utf8PathBuf::from("D:\\tools\\tmp\\TEMP\\kilo\\cli-final"), &filters, 1);
    println!("entries: {:?}", r.entries.iter().map(|e| e.path.to_string()).collect::<Vec<_>>());
    assert!(r.entries.iter().any(|e| e.path.to_string().ends_with(".log")), "log 应在");
    assert!(r.entries.iter().any(|e| e.is_dir), "子文件夹应在");
}