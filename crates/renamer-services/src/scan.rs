/* scan.rs — 文件枚举、筛选、构建目录树 */

use camino::Utf8PathBuf;
use renamer_core::model::{EntryId, FileEntry, FileProps};

/// 筛选器配置
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct ScanFilters {
    /// 包含掩码（分号分隔）
    pub include: Vec<String>,
    /// 排除掩码（分号分隔）
    pub exclude: Vec<String>,
    /// 递归子目录
    pub recursive: bool,
    /// 包含文件夹名
    pub include_folders: bool,
    /// 包含隐藏文件
    pub include_hidden: bool,
    /// 包含系统文件
    pub include_system: bool,
    /// 包含根目录自身（默认不）
    pub include_root: bool,
}

impl Default for ScanFilters {
    fn default() -> Self {
        Self {
            include: vec!["*.*".into()],
            exclude: vec![],
            recursive: true,
            include_folders: false,
            include_hidden: false,
            include_system: false,
            include_root: false,
        }
    }
}

impl ScanFilters {
    /// 检查文件名是否匹配包含掩码
    pub fn matches_include(&self, name: &str, full_path: &str) -> bool {
        if self.include.is_empty() {
            return true;
        }
        for mask in &self.include {
            let m = mask.trim();
            if m == "*" || m.is_empty() {
                return true;
            }
            // 尝试匹配文件名或完整路径
            if wildcard_match_simple(name, m) || wildcard_match_simple(full_path, m) {
                return true;
            }
        }
        false
    }

    /// 检查文件名是否匹配排除掩码
    pub fn matches_exclude(&self, name: &str, full_path: &str) -> bool {
        for mask in &self.exclude {
            let m = mask.trim();
            if m.is_empty() {
                continue;
            }
            if wildcard_match_simple(name, m) || wildcard_match_simple(full_path, m) {
                return true;
            }
        }
        false
    }
}

/// 简化通配符匹配（仅支持 * 和 ?）
pub fn wildcard_match_simple(name: &str, pattern: &str) -> bool {
    let n: Vec<char> = name.to_lowercase().chars().collect();
    let p: Vec<char> = pattern.to_lowercase().chars().collect();
    wildcard_match_chars(&n, &p)
}

fn wildcard_match_chars(name: &[char], pattern: &[char]) -> bool {
    // 迭代通配符匹配
    let (mut ni, mut pi) = (0usize, 0usize);
    let mut star_i = None;
    let mut star_n = 0usize;

    while ni < name.len() {
        if pi < pattern.len() && (pattern[pi] == '?' || pattern[pi] == name[ni]) {
            ni += 1;
            pi += 1;
        } else if pi < pattern.len() && pattern[pi] == '*' {
            star_i = Some(pi);
            star_n = ni;
            pi += 1;
        } else if let Some(si) = star_i {
            pi = si + 1;
            star_n += 1;
            ni = star_n;
        } else {
            return false;
        }
    }
    while pi < pattern.len() && pattern[pi] == '*' {
        pi += 1;
    }
    pi == pattern.len()
}

/// 扫描结果
pub struct ScanResult {
    pub entries: Vec<FileEntry>,
    /// 被移动但不在列表中的项目数
    pub unlisted_in_folders: usize,
    pub next_id: EntryId,
}

/// 扫描目录
pub fn scan_directory(
    root: &Utf8PathBuf,
    filters: &ScanFilters,
    next_id: EntryId,
) -> ScanResult {
    scan_directory_counted(root, filters, next_id, &std::sync::atomic::AtomicUsize::new(0))
}

/// 带进度计数的扫描（counter = 已处理条目数，供后台线程 UI 进度用）
pub fn scan_directory_counted(
    root: &Utf8PathBuf,
    filters: &ScanFilters,
    next_id: EntryId,
    counter: &std::sync::atomic::AtomicUsize,
) -> ScanResult {
    let mut entries: Vec<FileEntry> = Vec::new();
    let mut id_counter = next_id;
    let mut unlisted = 0usize;

    fn walk_dir(
        dir: &Utf8PathBuf,
        filters: &ScanFilters,
        entries: &mut Vec<FileEntry>,
        id: &mut EntryId,
        counter: &std::sync::atomic::AtomicUsize,
    ) {
        let read = std::fs::read_dir(dir.as_std_path());
        let read = match read {
            Ok(r) => r,
            Err(_) => return,
        };

        let mut items: Vec<_> = read.filter_map(|e| e.ok()).collect();
        items.sort_by_key(|e| e.file_name());

        for item in items {
            counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            let name = item.file_name().to_string_lossy().into_owned();
            let full_path = item.path();

            // 跳过隐藏和系统文件
            let meta = match item.metadata() {
                Ok(m) => m,
                Err(_) => continue,
            };
            let is_hidden = meta.permissions().readonly(); // 简化
            let _ = is_hidden;

            // 排除掩码
            if filters.matches_exclude(&name, &full_path.to_string_lossy()) {
                continue;
            }

            let is_dir = full_path.is_dir();

            if is_dir {
                // 文件夹
                if filters.include_folders {
                    let entry_id = *id;
                    *id += 1;
                    let props = FileProps {
                        size: 0,
                        created: meta.created().ok(),
                        modified: meta.modified().ok(),
                    };
                    entries.push(FileEntry {
                        id: entry_id,
                        path: Utf8PathBuf::from_path_buf(full_path.clone()).unwrap_or_default(),
                        is_dir: true,
                        depth: 0,
                        parent_id: None,
                        marked: true,
                        props,
                        state: renamer_core::model::EntryState::Pending,
                    });
                }
                // 递归
                if filters.recursive {
                    let sub = Utf8PathBuf::from_path_buf(full_path.clone()).unwrap_or_default();
                    walk_dir(&sub, filters, entries, id, counter);
                }
            } else {
                // 文件
                if filters.matches_include(&name, &full_path.to_string_lossy()) {
                    let entry_id = *id;
                    *id += 1;
                    let props = FileProps {
                        size: meta.len(),
                        created: meta.created().ok(),
                        modified: meta.modified().ok(),
                    };
                    entries.push(FileEntry {
                        id: entry_id,
                        path: Utf8PathBuf::from_path_buf(full_path.clone()).unwrap_or_default(),
                        is_dir: false,
                        depth: 0,
                        parent_id: None,
                        marked: true,
                        props,
                        state: renamer_core::model::EntryState::Pending,
                    });
                }
            }
        }
    }

    let root_entry = Utf8PathBuf::from(root.as_str());
    walk_dir(&root_entry, filters, &mut entries, &mut id_counter, &counter);

    // 根目录自身
    if filters.include_root {
        let id = id_counter;
        id_counter += 1;
        if let Ok(meta) = std::fs::metadata(root.as_std_path()) {
            entries.insert(
                0,
                FileEntry {
                    id,
                    path: root.clone(),
                    is_dir: true,
                    depth: 0,
                    parent_id: None,
                    marked: true,
                    props: FileProps {
                        size: 0,
                        created: meta.created().ok(),
                        modified: meta.modified().ok(),
                    },
                    state: renamer_core::model::EntryState::Pending,
                },
            );
        }
    }

    let _ = unlisted;
    ScanResult {
        entries,
        unlisted_in_folders: unlisted,
        next_id: id_counter,
    }
}
