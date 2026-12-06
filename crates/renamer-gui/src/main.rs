/* renamer-gui — 桌面程序（egui 0.38，完整功能版）
 *
 * Phase 2+4 交付：引擎管线接线 / 元标签注入 / 17 种规则编辑 / marked / 右键菜单 /
 * 撤销 / 预设读写 / 扫描开关 / 诊断显示
 */

use renamer_core::engine::{EngineContext, PreviewEntry, ScriptExecutor};
use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use renamer_core::model::{ApplyTo, Diagnostic, EntryId, FileEntry, RuleNode, Severity};
use renamer_core::rules::{Rule, SerializePosition};
use renamer_script::ScriptEngine;
use std::collections::HashSet;
use std::path::Path;

/// 应用设置（%APPDATA%\renamer\settings.ron 持久化）
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
struct AppSettings {
    theme_dark: bool,
    scan_recursive: bool,
    scan_include_root: bool,
    filter_include: String,
    filter_exclude: String,
    scan_dir: String,
    window_size: Option<[f32; 2]>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            theme_dark: true,
            scan_recursive: false,
            scan_include_root: false,
            filter_include: "*".into(),
            filter_exclude: String::new(),
            scan_dir: String::new(),
            window_size: None,
        }
    }
}

impl AppSettings {
    fn path() -> Option<std::path::PathBuf> {
        std::env::var("APPDATA")
            .ok()
            .map(|base| std::path::PathBuf::from(base).join("renamer").join("settings.ron"))
    }

    fn load() -> Self {
        let Some(p) = Self::path() else { return Self::default() };
        match std::fs::read_to_string(&p) {
            Ok(s) => ron::from_str(&s).unwrap_or_default(),
            Err(_) => Self::default(),
        }
    }

    fn save(&self) {
        let Some(p) = Self::path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(s) = ron::to_string(self) {
            let _ = std::fs::write(&p, s);
        }
    }
}

fn main() -> Result<(), eframe::Error> {
    let settings = AppSettings::load();
    let size = settings.window_size.unwrap_or([1280.0, 800.0]);
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size(size)
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    let mut app = RenamerApp::from_settings(settings);
    if let Some(dir) = std::env::args().nth(1) {
        app.scan_dir = dir;
        app.rescan();
    }
    if let Some(preset_arg) = std::env::args().nth(2) {
        app.load_preset(Path::new(&preset_arg));
    }
    app.recompute_preview();
    eframe::run_native(
        "ReNamer — 批量重命名工具",
        options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}

/// 后台扫描任务句柄
struct ScanHandle {
    dir: String,
    done: std::sync::Arc<std::sync::atomic::AtomicBool>,
    count: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    thread: Option<std::thread::JoinHandle<renamer_services::scan::ScanResult>>,
}

struct RenamerApp {
    entries: Vec<FileEntry>,
    next_id: EntryId,
    rules: Vec<RuleNode>,
    selected_id: Option<EntryId>,
    filter_text: String,
    theme_dark: bool,
    status_text: String,
    status_error: bool,
    scan_dir: String,
    previews: Vec<PreviewEntry>,
    diagnostics: Vec<Diagnostic>,
    script_engine: Option<ScriptEngine>,
    scan_recursive: bool,
    scan_include_root: bool,
    filter_include: String,
    filter_exclude: String,
    /// 被折叠的目录路径（隐藏其后代）
    collapsed: HashSet<String>,
    window_size: [f32; 2],
    /// 后台扫描任务（大目录不卡 UI）
    scan_task: Option<ScanHandle>,
}

impl RenamerApp {
    fn from_settings(s: AppSettings) -> Self {
        Self {
            theme_dark: s.theme_dark,
            scan_recursive: s.scan_recursive,
            scan_include_root: s.scan_include_root,
            filter_include: s.filter_include,
            filter_exclude: s.filter_exclude,
            scan_dir: s.scan_dir,
            window_size: s.window_size.unwrap_or([1280.0, 800.0]),
            ..Self::new()
        }
    }

    fn to_settings(&self) -> AppSettings {
        AppSettings {
            theme_dark: self.theme_dark,
            scan_recursive: self.scan_recursive,
            scan_include_root: self.scan_include_root,
            filter_include: self.filter_include.clone(),
            filter_exclude: self.filter_exclude.clone(),
            scan_dir: self.scan_dir.clone(),
            window_size: Some(self.window_size),
        }
    }

    fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            rules: Vec::new(),
            selected_id: None,
            filter_text: String::new(),
            theme_dark: true,
            status_text: "拖拽文件/文件夹到窗口，或使用「添加文件夹」".into(),
            status_error: false,
            scan_dir: String::new(),
            previews: Vec::new(),
            diagnostics: Vec::new(),
            script_engine: Some(ScriptEngine::new(false)),
            scan_recursive: false,
            scan_include_root: false,
            filter_include: "*".into(),
            filter_exclude: String::new(),
            collapsed: HashSet::new(),
            window_size: [1280.0, 800.0],
            scan_task: None,
        }
    }

    /// 轮询后台扫描：完成则取结果并刷新预览
    fn poll_scan(&mut self) {
        let finished = self
            .scan_task
            .as_ref()
            .map(|t| t.done.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(false);
        if !finished {
            return;
        }
        let mut task = self.scan_task.take().expect("finished task");
        let result = match task.thread.take().map(|th| th.join()) {
            Some(Ok(r)) => r,
            _ => {
                self.status_error = true;
                self.status_text = "扫描线程失败".into();
                return;
            }
        };
        self.next_id = result.next_id;
        self.entries = result.entries;
        self.status_error = false;
        self.status_text = format!("扫描完成：共 {} 项", self.entries.len());
        self.recompute_preview();
    }

    // ------------------------------------------------------------- 扫描

    fn rescan(&mut self) {
        if self.scan_dir.is_empty() {
            return;
        }
        // 已有任务在跑：等它完成（下轮 rescan 由用户或流程再触发）
        if self
            .scan_task
            .as_ref()
            .map(|t| !t.done.load(std::sync::atomic::Ordering::Relaxed))
            .unwrap_or(false)
        {
            return;
        }
        // 已完成未取走的先取走（防止堆积）
        self.poll_scan();
        let parse_patterns = |s: &str| -> Vec<String> {
            s.split([';', ','])
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        };
        let filters = renamer_services::scan::ScanFilters {
            include: parse_patterns(&self.filter_include),
            exclude: parse_patterns(&self.filter_exclude),
            recursive: self.scan_recursive,
            include_folders: true,
            include_hidden: false,
            include_system: false,
            include_root: self.scan_include_root,
        };
        let dir_path = camino::Utf8PathBuf::from(&self.scan_dir);
        let next_id = self.next_id;
        let done = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let (done2, count2) = (done.clone(), count.clone());
        let dir_label = self.scan_dir.clone();
        let thread = std::thread::spawn(move || {
            let r = renamer_services::scan::scan_directory_counted(
                &dir_path,
                &filters,
                next_id,
                &count2,
            );
            done2.store(true, std::sync::atomic::Ordering::Relaxed);
            r
        });
        self.status_error = false;
        self.status_text = format!("扫描中… {dir_label}");
        self.scan_task = Some(ScanHandle { dir: dir_label, done, count, thread: Some(thread) });
    }

    // ------------------------------------------------------------- 元标签

    /// 从规则文本收集用到的元标签类别（避免对每条目做全量提取——哈希尤其慢）
    fn meta_needs(&self) -> Vec<MetaCategory> {
        let mut texts: Vec<String> = Vec::new();
        for n in &self.rules {
            if !n.enabled { continue; }
            match &n.rule {
                Rule::Insert(r) => texts.push(r.text.clone()),
                Rule::Replace(r) => { texts.push(r.find.clone()); texts.push(r.replace_with.clone()); }
                Rule::Remove(r) => texts.push(r.text.clone()),
                Rule::Regex(r) => { texts.push(r.pattern.clone()); texts.push(r.replacement.clone()); }
                _ => {}
            }
        }
        let mut cats = vec![MetaCategory::File, MetaCategory::Date]; // 低成本，默认带上
        const MAP: &[(&str, MetaCategory)] = &[
            ("FileName", MetaCategory::File), ("Size", MetaCategory::File),
            ("DateModified", MetaCategory::Date), ("DateCreated", MetaCategory::Date),
            ("Width", MetaCategory::Image), ("Height", MetaCategory::Image),
            ("WidthAndHeight", MetaCategory::Image),
            ("DateTimeOriginal", MetaCategory::Exif), ("Model", MetaCategory::Exif), ("Make", MetaCategory::Exif),
            ("LensModel", MetaCategory::Exif), ("Software", MetaCategory::Exif), ("Artist", MetaCategory::Exif),
            ("ISO", MetaCategory::Exif), ("FNumber", MetaCategory::Exif), ("ExposureTime", MetaCategory::Exif),
            ("FocalLength", MetaCategory::Exif), ("FocalLength35mm", MetaCategory::Exif),
            ("ExposureBias", MetaCategory::Exif), ("MaxAperture", MetaCategory::Exif),
            ("GPSLatitude", MetaCategory::Exif), ("GPSLongitude", MetaCategory::Exif),
            ("GPSAltitude", MetaCategory::Exif),
            ("DurationSecs", MetaCategory::Audio), ("Title", MetaCategory::Audio),
            ("Artist", MetaCategory::Audio), ("Album", MetaCategory::Audio),
            ("Year", MetaCategory::Audio), ("Genre", MetaCategory::Audio), ("TrackNo", MetaCategory::Audio),
            ("SHA256", MetaCategory::Hash), ("MD5", MetaCategory::Hash),
            ("CRC32", MetaCategory::Hash), ("SHA1", MetaCategory::Hash),
            ("FileVersion", MetaCategory::VersionInfo), ("ProductVersion", MetaCategory::VersionInfo),
            ("ProductName", MetaCategory::VersionInfo), ("CompanyName", MetaCategory::VersionInfo),
            ("FileDescription", MetaCategory::VersionInfo), ("LegalCopyright", MetaCategory::VersionInfo),
            // 视频（MP4/MOV 与 AVI）
            ("DurationSecs", MetaCategory::Video), ("Width", MetaCategory::Video),
            ("Height", MetaCategory::Video), ("WidthAndHeight", MetaCategory::Video),
            // AVI
            ("DurationSecs", MetaCategory::Avi), ("Width", MetaCategory::Avi),
            ("Height", MetaCategory::Avi), ("WidthAndHeight", MetaCategory::Avi),
            // Torrent
            ("Name", MetaCategory::Torrent), ("Tracker", MetaCategory::Torrent),
            ("NumFiles", MetaCategory::Torrent), ("TotalSize", MetaCategory::Torrent),
            ("PieceLength", MetaCategory::Torrent), ("CreatedBy", MetaCategory::Torrent),
            ("CreationDate", MetaCategory::Torrent),
            // Html
            ("Title", MetaCategory::Html),
            // Office 文档
            ("Title", MetaCategory::Document), ("Author", MetaCategory::Document),
            ("LastModifiedBy", MetaCategory::Document), ("Created", MetaCategory::Document),
            ("Modified", MetaCategory::Document), ("Keywords", MetaCategory::Document),
            ("Category", MetaCategory::Document),
        ];
        // 同名标签映射多类别是刻意的：<DurationSecs> 同时请求 Video/Avi，
        // extract 按扩展名分流，只有匹配的类别实际产出
        let joined = texts.join(" ");
        for (name, cat) in MAP {
            if joined.contains(&format!("<{name}>")) && !cats.contains(cat) {
                cats.push(*cat);
            }
        }
        cats
    }

    // ------------------------------------------------------------- 预览

    fn recompute_preview(&mut self) {
        let needs = self.meta_needs();
        let mut engine = self.script_engine.take().unwrap_or_else(|| ScriptEngine::new(false));
        let meta_fn = move |e: &FileEntry| extract_entry_meta(e, &needs);
        {
            let mut ctx = EngineContext {
                meta: Some(&meta_fn),
                script: Some(&mut engine as &mut dyn ScriptExecutor),
                clipboard_lines: Vec::new(),
            };
            let (previews, script_diags) =
                renamer_core::engine::preview_entries(&self.entries, &self.rules, &mut ctx);
            self.previews = previews;
            self.diagnostics = script_diags;
        }
        self.script_engine = Some(engine);
        // 名称合法性校验（不含冲突修复——修复会改变用户看到的预览）
        self.diagnostics.extend(renamer_core::engine::validate_previews(&self.previews));
        // 规则静态校验（正则编译失败/输入文件缺失）
        self.diagnostics
            .extend(renamer_core::engine::validate_rules(&self.rules));
        let err_count = self.diagnostics.iter().filter(|d| d.severity == Severity::Error).count();
        if err_count > 0 {
            self.status_error = true;
            self.status_text = format!("校验发现 {err_count} 个错误，执行前需修正");
        } else {
            self.status_error = false;
        }
    }

    fn preview_of(&self, id: EntryId) -> Option<&PreviewEntry> {
        self.previews.iter().find(|p| p.id == id)
    }

    /// 显示顺序：树形（路径字典序，父先于子）+ 折叠过滤 + 文本筛选
    fn filtered_ids(&self) -> Vec<EntryId> {
        let f = self.filter_text.to_lowercase();
        let mut sorted: Vec<&FileEntry> = self.entries.iter().collect();
        sorted.sort_by(|a, b| a.path.cmp(&b.path));
        sorted
            .into_iter()
            .filter(|e| {
                // 祖先目录被折叠则隐藏
                let mut anc = e.path.parent();
                let mut hidden = false;
                while let Some(p) = anc {
                    if self.collapsed.contains(&p.to_string()) {
                        hidden = true;
                        break;
                    }
                    anc = p.parent();
                }
                !hidden
            })
            .filter(|e| {
                f.is_empty() || e.path.to_string().to_lowercase().contains(&f)
            })
            .map(|e| e.id)
            .collect()
    }

    // ------------------------------------------------------------- 执行

    fn rename_marked(&mut self) {
        // 1. 只对 marked 条目走完整管线
        let marked: Vec<FileEntry> =
            self.entries.iter().filter(|e| e.marked).cloned().collect();
        if marked.is_empty() {
            self.status_error = true;
            self.status_text = "没有勾选任何条目".into();
            return;
        }
        let needs = self.meta_needs();
        let mut engine = self.script_engine.take().unwrap_or_else(|| ScriptEngine::new(false));
        let meta_fn = move |e: &FileEntry| extract_entry_meta(e, &needs);
        let (mut previews, _script_diags) = {
            let mut ctx = EngineContext {
                meta: Some(&meta_fn),
                script: Some(&mut engine as &mut dyn ScriptExecutor),
                clipboard_lines: Vec::new(),
            };
            renamer_core::engine::preview_entries(&marked, &self.rules, &mut ctx)
        };
        self.script_engine = Some(engine);

        // 2. 校验：有 Error 级问题不执行
        let mut diags = renamer_core::engine::validate_previews(&previews);
        let errors: Vec<String> = diags
            .iter()
            .filter(|d| d.severity == Severity::Error)
            .map(|d| d.message.clone())
            .collect();
        if !errors.is_empty() {
            self.status_error = true;
            self.status_text =
                format!("存在 {} 个阻断错误（重复/非法字符/移动文件夹），已取消执行：{}", errors.len(), errors[0]);
            self.diagnostics = diags;
            self.recompute_preview();
            return;
        }

        // 3. 修冲突 → 计划 → 执行（含撤销日志）
        renamer_core::engine::fix_conflicts(&mut previews);
        diags.extend(renamer_core::engine::validate_previews(&previews));
        let plan = renamer_core::engine::build_rename_plan(&previews);
        let (ok, fail, log) = renamer_core::engine::execute_plan(&plan);

        // 4. 保存撤销日志
        let log_path = renamer_services::undo::undo_log_path();
        if let Some(parent) = log_path.parent() {
            let _ = std::fs::create_dir_all(parent.as_std_path());
        }
        let save_result = renamer_services::undo::save_undo_log(log_path.as_std_path(), &log);

        self.rescan();
        self.recompute_preview();
        self.status_error = fail > 0;
        match save_result {
            Ok(_) => self.status_text =
                format!("重命名完成：成功 {ok}，失败 {fail}（撤销日志已保存）"),
            Err(e) => self.status_text =
                format!("重命名完成：成功 {ok}，失败 {fail}（撤销日志保存失败: {e}）"),
        }
    }

    /// 列出撤销日志（按修改时间新→旧），返回 (路径, 显示标签)
    fn undo_history(&self) -> Vec<(std::path::PathBuf, String)> {
        let dir = renamer_services::undo::undo_dir();
        let mut list: Vec<(std::path::PathBuf, std::time::SystemTime)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(dir.as_std_path()) {
            for entry in rd.filter_map(|e| e.ok()) {
                let p = entry.path();
                if p.extension().map(|e| e == "ron").unwrap_or(false) {
                    let m = entry
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                    list.push((p, m));
                }
            }
        }
        list.sort_by(|a, b| b.1.cmp(&a.1));
        list.into_iter()
            .map(|(p, m)| {
                let dt = chrono::DateTime::<chrono::Local>::from(m);
                let steps = renamer_services::undo::load_undo_log(&p)
                    .map(|l| l.steps.len())
                    .unwrap_or(0);
                let rolled = renamer_services::undo::load_undo_log(&p)
                    .map(|l| matches!(l.status, renamer_core::model::LogStatus::RolledBack))
                    .unwrap_or(false);
                (
                    p,
                    format!(
                        "{} · {} 步{}",
                        dt.format("%m-%d %H:%M:%S"),
                        steps,
                        if rolled { "（已撤销）" } else { "" }
                    ),
                )
            })
            .collect()
    }

    fn undo_one(&mut self, path: &std::path::Path) {
        match renamer_services::undo::load_undo_log(path) {
            Ok(mut log) => {
                if matches!(log.status, renamer_core::model::LogStatus::RolledBack) {
                    self.status_error = true;
                    self.status_text = "该日志已撤销过".into();
                    return;
                }
                let (restored, failed) = renamer_core::engine::undo_log(&mut log);
                let save = renamer_services::undo::save_undo_log(path, &log);
                self.rescan();
                self.recompute_preview();
                self.status_error = failed > 0 || save.is_err();
                self.status_text = format!(
                    "撤销完成：恢复 {restored}，失败 {failed}{}",
                    if save.is_err() { "（日志写回失败）" } else { "" }
                );
            }
            Err(e) => {
                self.status_error = true;
                self.status_text = format!("读取撤销日志失败: {e}");
            }
        }
    }

    fn undo_latest(&mut self) {
        let history = self.undo_history();
        let Some((path, _)) = history.first() else {
            self.status_error = true;
            self.status_text = "没有找到撤销日志".into();
            return;
        };
        self.undo_one(&path.clone());
    }

    // ------------------------------------------------------------- 预设

    fn load_preset(&mut self, path: &Path) {
        match renamer_services::preset::load_preset(path) {
            Ok(pf) => {
                self.rules = pf
                    .rules
                    .into_iter()
                    .map(|e| RuleNode {
                        rule: e.rule,
                        enabled: e.enabled,
                        comment: if e.comment.is_empty() { "预设".into() } else { e.comment },
                        scope: e.scope,
                    })
                    .collect();
                // 恢复筛选设置（若有）
                if let Some(f) = pf.filters {
                    if !f.include.is_empty() {
                        self.filter_include = f.include.join(";");
                    }
                    if !f.exclude.is_empty() {
                        self.filter_exclude = f.exclude.join(";");
                    }
                    self.scan_recursive = f.recursive;
                    if !self.scan_dir.is_empty() {
                        self.rescan();
                    }
                }
                self.status_error = false;
                self.status_text = format!("预设已加载：{} 条规则", self.rules.len());
            }
            Err(e) => {
                self.status_error = true;
                self.status_text = format!("预设加载失败: {e}");
            }
        }
    }

    fn save_preset_to(&mut self, path: &Path) {
        let parse_patterns = |s: &str| -> Vec<String> {
            s.split([';', ','])
                .map(|p| p.trim().to_string())
                .filter(|p| !p.is_empty())
                .collect()
        };
        let pf = renamer_services::preset::PresetFile {
            name: "GUI 预设".into(),
            rules: self
                .rules
                .iter()
                .map(|n| renamer_services::preset::PresetRuleEntry {
                    enabled: n.enabled,
                    scope: n.scope,
                    rule: n.rule.clone(),
                    comment: n.comment.clone(),
                })
                .collect(),
            filters: Some(renamer_services::preset::PresetFilters {
                include: parse_patterns(&self.filter_include),
                exclude: parse_patterns(&self.filter_exclude),
                recursive: self.scan_recursive,
            }),
        };
        match renamer_services::preset::save_preset(path, &pf) {
            Ok(_) => {
                self.status_error = false;
                self.status_text = "预设已保存".into();
            }
            Err(e) => {
                self.status_error = true;
                self.status_text = format!("预设保存失败: {e}");
            }
        }
    }

    // ------------------------------------------------------------- 拖放

    fn handle_dropped_files(&mut self, ui: &egui::Ui) {
        let dropped: Vec<egui::DroppedFileHandle> =
            ui.ctx().input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut count = 0usize;
        for d in &dropped {
            let p = d.path().to_path_buf();
            if p.is_dir() {
                self.scan_dir = p.to_string_lossy().into_owned();
                let before = self.entries.len();
                self.rescan();
                count += self.entries.len() - before;
            } else if let Some(fe) = make_entry(&p, self.next_id) {
                self.next_id += 1;
                self.entries.push(fe);
                count += 1;
            }
        }
        self.recompute_preview();
        self.status_error = false;
        self.status_text = format!("已添加 {count} 项");
    }
}

/// 从文件系统路径构造 FileEntry
fn make_entry(p: &std::path::Path, id: EntryId) -> Option<FileEntry> {
    let meta = std::fs::metadata(p).ok()?;
    Some(FileEntry {
        id,
        path: camino::Utf8PathBuf::from_path_buf(p.to_path_buf()).ok()?,
        is_dir: p.is_dir(),
        depth: 0,
        parent_id: None,
        marked: true,
        props: renamer_core::model::FileProps {
            size: meta.len(),
            created: meta.created().ok(),
            modified: meta.modified().ok(),
        },
        state: renamer_core::model::EntryState::Pending,
    })
}

/// 单条目的元标签提取（含版本信息）
fn extract_entry_meta(e: &FileEntry, needs: &[MetaCategory]) -> MetaValues {
    let mut v = renamer_meta::extract::extract(e.path.as_std_path(), e.is_dir, needs);
    if needs.contains(&MetaCategory::VersionInfo) && !e.is_dir {
        let is_exe = e.path.extension().map(|x| {
            let x = x.to_lowercase();
            x == "exe" || x == "dll" || x == "sys"
        });
        if is_exe.unwrap_or(false) {
            if let Some(info) = renamer_platform::shell::get_version_info(e.path.as_str()) {
                for (name, val) in [
                    ("FileVersion", info.file_version),
                    ("ProductVersion", info.product_version),
                    ("ProductName", info.product_name),
                    ("CompanyName", info.company_name),
                    ("FileDescription", info.description),
                    ("LegalCopyright", info.copyright),
                ] {
                    if !val.is_empty() {
                        v.push((
                            MetaTag { category: MetaCategory::VersionInfo, name: name.into() },
                            MetaValue::Text(val),
                        ));
                    }
                }
            }
        }
    }
    v
}

// =====================================================================
// 规则默认值构造（添加规则用）
// =====================================================================

fn default_rule(kind: &str) -> Rule {
    use renamer_core::rules::*;
    match kind {
        "插入文本" => Rule::Insert(InsertRule {
            text: String::new(), position: InsertPosition::Suffix, right_to_left: false,
        }),
        "删除字符" => Rule::Delete(DeleteRule {
            start: DeleteStart::At(0), end: DeleteEnd::ToEnd,
            keep_delimiter: false, right_to_left: false,
        }),
        "删除文本" => Rule::Remove(RemoveRule {
            text: String::new(), occurrence: Occurrence::All,
            case_sensitive: false, whole_word: false, wildcards: false,
        }),
        "替换" => Rule::Replace(ReplaceRule {
            find: String::new(), replace_with: String::new(), occurrence: Occurrence::All,
            case_sensitive: false, whole_word: false, wildcards: false,
        }),
        "正则替换" => Rule::Regex(RegexRule {
            pattern: String::new(), replacement: String::new(), case_sensitive: false,
        }),
        "剔除字符" => Rule::Strip(StripRule {
            r#where: StripWhere::Anywhere, letters: false, digits: false,
            symbols: false, brackets: false, custom: String::new(),
            invert: false, case_sensitive: false,
        }),
        "大小写" => Rule::Case(CaseRule {
            mode: CaseMode::Lower, force_fragments: Vec::new(),
            ext_lower: false, ext_upper: false,
        }),
        "规范化" => Rule::CleanUp(CleanUpRule {
            fix_spaces: true, replace_chars: Vec::new(), ignore_digit_sequences: false,
            strip_brackets_paren: false, strip_brackets_square: false,
            strip_brackets_curly: false, insert_space_before_upper: false,
            normalize_spaces: true, sharepoint: false,
        }),
        "补零填充" => Rule::Padding(PaddingRule {
            pad_length: 5, pad_char: '0', remove_padding: false, left: true,
        }),
        "序号" => Rule::Serialize(SerializeRule {
            position: SerializePosition::Suffix, start: 1, step: 1, repeat: 1,
            reset_every: None, reset_on_folder_change: false, pad_to: Some(3),
            number_system: NumberSystem::Decimal,
        }),
        "随机字符" => Rule::Randomize(RandomizeRule {
            use_digits: false, use_letters: true, custom_chars: String::new(),
            length: 6, position: SerializePosition::Suffix, unique: false,
        }),
        "重排片段" => Rule::Rearrange(RearrangeRule {
            split_by: '-', template: "$2$1".into(), right_to_left: false,
        }),
        "改扩展名" => Rule::Extension(ExtensionRule {
            new_ext: String::new(), append: false, detect_binary_sign: false,
        }),
        "音译转换" => Rule::Translit(TranslitRule {
            table_name: String::new(), table: Vec::new(), reverse: false, auto_case: false,
        }),
        "日期重排" => Rule::ReformatDate(ReformatDateRule {
            find_formats: Vec::new(), to_format: "%Y-%m-%d".into(), whole_word: false,
        }),
        "用户输入" => Rule::UserInput(UserInputRule {
            source: UserInputSource::FromFile(String::new()),
            position: SerializePosition::Prefix,
        }),
        "Lua 脚本" => Rule::Script(ScriptRule {
            source: "new_name = string.upper(file_name)".into(), trusted: false,
        }),
        _ => Rule::Replace(ReplaceRule {
            find: String::new(), replace_with: String::new(), occurrence: Occurrence::All,
            case_sensitive: false, whole_word: false, wildcards: false,
        }),
    }
}

const RULE_KINDS: [&str; 17] = [
    "插入文本", "删除字符", "删除文本", "替换", "正则替换", "剔除字符", "大小写",
    "规范化", "补零填充", "序号", "随机字符", "重排片段", "改扩展名", "音译转换",
    "日期重排", "用户输入", "Lua 脚本",
];

fn rule_kind_name(rule: &Rule) -> &'static str {
    match rule {
        Rule::Insert(_) => "插入文本",
        Rule::Delete(_) => "删除字符",
        Rule::Remove(_) => "删除文本",
        Rule::Replace(_) => "替换",
        Rule::Regex(_) => "正则替换",
        Rule::Strip(_) => "剔除字符",
        Rule::Case(_) => "大小写",
        Rule::CleanUp(_) => "规范化",
        Rule::Padding(_) => "补零填充",
        Rule::Serialize(_) => "序号",
        Rule::Randomize(_) => "随机字符",
        Rule::Rearrange(_) => "重排片段",
        Rule::Extension(_) => "改扩展名",
        Rule::Translit(_) => "音译转换",
        Rule::ReformatDate(_) => "日期重排",
        Rule::UserInput(_) => "用户输入",
        Rule::Script(_) => "Lua 脚本",
    }
}

// =====================================================================
// 规则编辑 UI：返回是否有改动
// =====================================================================

fn edit_rule_ui(ui: &mut egui::Ui, rule: &mut Rule) -> bool {
    use renamer_core::rules::*;
    let mut changed = false;
    match rule {
        Rule::Insert(r) => {
            changed |= field_text(ui, "文本:", &mut r.text);
            changed |= field_insert_pos(ui, &mut r.position);
        }
        Rule::Delete(r) => {
            ui.label("删除范围：从指定位置到结尾");
            let mut start = match &r.start { DeleteStart::At(n) => *n, _ => 0 };
            if ui.add(egui::Slider::new(&mut start, 0..=200).text("起始位置")).changed() {
                r.start = DeleteStart::At(start);
                changed = true;
            }
            if ui.checkbox(&mut r.right_to_left, "从右向左计数").changed() { changed = true; }
        }
        Rule::Remove(r) => {
            changed |= field_text(ui, "文本:", &mut r.text);
            changed |= ui.checkbox(&mut r.case_sensitive, "区分大小写").changed();
            changed |= ui.checkbox(&mut r.wildcards, "通配符").changed();
        }
        Rule::Replace(r) => {
            changed |= field_text(ui, "查找:", &mut r.find);
            changed |= field_text(ui, "替换:", &mut r.replace_with);
            changed |= ui.checkbox(&mut r.case_sensitive, "区分大小写").changed();
            changed |= ui.checkbox(&mut r.wildcards, "通配符").changed();
        }
        Rule::Regex(r) => {
            changed |= field_text(ui, "模式:", &mut r.pattern);
            changed |= field_text(ui, "替换:", &mut r.replacement);
            changed |= ui.checkbox(&mut r.case_sensitive, "区分大小写").changed();
        }
        Rule::Strip(r) => {
            ui.horizontal(|ui| {
                ui.label("剔除:");
                changed |= ui.checkbox(&mut r.letters, "字母").changed();
                changed |= ui.checkbox(&mut r.digits, "数字").changed();
                changed |= ui.checkbox(&mut r.symbols, "符号").changed();
                changed |= ui.checkbox(&mut r.brackets, "括号").changed();
            });
            changed |= field_text(ui, "自定义:", &mut r.custom);
            changed |= ui.checkbox(&mut r.invert, "反转（保留匹配）").changed();
        }
        Rule::Case(r) => {
            ui.horizontal(|ui| {
                ui.label("模式:");
                let modes = [
                    ("lower", CaseMode::Lower), ("UPPER", CaseMode::Upper),
                    ("Title", CaseMode::TitleCase), ("Sentence", CaseMode::SentenceCase),
                    ("First", CaseMode::FirstLetterUpperRest), ("iNVERT", CaseMode::Invert),
                ];
                for (name, m) in modes {
                    if ui.radio(r.mode == m, name).clicked() {
                        r.mode = m;
                        changed = true;
                    }
                }
            });
        }
        Rule::CleanUp(r) => {
            changed |= ui.checkbox(&mut r.fix_spaces, "修正空格").changed();
            changed |= ui.checkbox(&mut r.normalize_spaces, "规范化空格").changed();
            changed |= ui.checkbox(&mut r.strip_brackets_paren, "去()").changed();
            changed |= ui.checkbox(&mut r.strip_brackets_square, "去[]").changed();
            changed |= ui.checkbox(&mut r.strip_brackets_curly, "去{}").changed();
            changed |= ui.checkbox(&mut r.insert_space_before_upper, "大写前加空格").changed();
        }
        Rule::Padding(r) => {
            ui.horizontal(|ui| {
                ui.label("宽度:");
                changed |= ui.add(egui::DragValue::new(&mut r.pad_length).range(1..=50)).changed();
                ui.label("字符:");
                let mut pc = r.pad_char.to_string();
                if ui.text_edit_singleline(&mut pc).changed() {
                    if let Some(c) = pc.chars().next() { r.pad_char = c; changed = true; }
                }
                changed |= ui.checkbox(&mut r.remove_padding, "移除填充").changed();
                changed |= ui.checkbox(&mut r.left, "左侧").changed();
            });
        }
        Rule::Serialize(r) => {
            ui.horizontal(|ui| {
                ui.label("起始:");
                changed |= ui.add(egui::DragValue::new(&mut r.start)).changed();
                ui.label("步长:");
                changed |= ui.add(egui::DragValue::new(&mut r.step)).changed();
                ui.label("重复:");
                changed |= ui.add(egui::DragValue::new(&mut r.repeat).range(1..=100)).changed();
                ui.label("补零:");
                let mut pad = r.pad_to.unwrap_or(0);
                if ui.add(egui::DragValue::new(&mut pad).range(0..=12)).changed() {
                    r.pad_to = if pad == 0 { None } else { Some(pad) };
                    changed = true;
                }
            });
            changed |= field_ser_pos(ui, &mut r.position);
        }
        Rule::Randomize(r) => {
            ui.horizontal(|ui| {
                ui.label("长度:");
                changed |= ui.add(egui::DragValue::new(&mut r.length).range(1..=64)).changed();
                changed |= ui.checkbox(&mut r.use_digits, "数字").changed();
                changed |= ui.checkbox(&mut r.use_letters, "字母").changed();
            });
            changed |= field_text(ui, "自定义字符集:", &mut r.custom_chars);
        }
        Rule::Rearrange(r) => {
            ui.horizontal(|ui| {
                ui.label("分隔符:");
                let mut sc = r.split_by.to_string();
                if ui.text_edit_singleline(&mut sc).changed() {
                    if let Some(c) = sc.chars().next() { r.split_by = c; changed = true; }
                }
                ui.label("模板($1/$2…):");
                changed |= ui.text_edit_singleline(&mut r.template).changed();
            });
        }
        Rule::Extension(r) => {
            changed |= field_text(ui, "新扩展名:", &mut r.new_ext);
            changed |= ui.checkbox(&mut r.append, "追加而非替换").changed();
        }
        Rule::Translit(r) => {
            ui.horizontal(|ui| {
                ui.label("内置表:");
                egui::ComboBox::from_id_salt("translit_table")
                    .selected_text(if r.table_name.is_empty() { "<自定义>" } else { &r.table_name })
                    .show_ui(ui, |ui| {
                        if ui.selectable_label(!r.table_name.is_empty(), "<自定义>").clicked() {
                            // 保持当前 table 不动，仅标记为自定义
                            r.table_name = String::new();
                            changed = true;
                            ui.close();
                        }
                        for (name, _desc, table) in renamer_core::translit_tables::builtin_tables() {
                            if ui.selectable_label(r.table_name == name, name).clicked() {
                                r.table_name = name.into();
                                r.table = table;
                                changed = true;
                                ui.close();
                            }
                        }
                    });
            });
            changed |= ui.checkbox(&mut r.reverse, "反向转换").changed();
            ui.label(format!(
                "映射条数: {}{}",
                r.table.len(),
                if r.table_name.is_empty() { "（自定义）" } else { "（内置表）" }
            ));
        }
        Rule::ReformatDate(r) => {
            changed |= field_text(ui, "输出格式:", &mut r.to_format);
            ui.label("自动识别 20250102 / 2025-01-02 等常见格式");
        }
        Rule::UserInput(r) => {
            if let UserInputSource::FromFile(p) = &mut r.source {
                changed |= field_text(ui, "输入文件:", p);
            }
            changed |= field_ser_pos(ui, &mut r.position);
        }
        Rule::Script(r) => {
            ui.label("Lua 脚本（修改全局变量 new_name）：");
            changed |= ui.code_editor(&mut r.source).changed();
            ui.label("沙箱模式：无 io/os/require。信任模式需在预设中设置 trusted=true 并由用户确认");
        }
    }
    changed
}

fn field_text(ui: &mut egui::Ui, label: &str, s: &mut String) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label(label);
        changed = ui.text_edit_singleline(s).changed();
    });
    changed
}

fn field_insert_pos(ui: &mut egui::Ui, pos: &mut renamer_core::rules::InsertPosition) -> bool {
    use renamer_core::rules::InsertPosition;
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("位置:");
        for (name, tag) in [("前缀", 0u8), ("后缀", 1), ("位置", 2)] {
            let cur = match pos {
                InsertPosition::Prefix => 0,
                InsertPosition::Suffix => 1,
                _ => 2,
            };
            if ui.radio(cur == tag, name).clicked() {
                *pos = match tag {
                    0 => InsertPosition::Prefix,
                    1 => InsertPosition::Suffix,
                    _ => InsertPosition::At(0),
                };
                changed = true;
            }
        }
        if let InsertPosition::At(n) = pos {
            changed |= ui.add(egui::DragValue::new(n).range(0..=500)).changed();
        }
    });
    changed
}

fn field_ser_pos(ui: &mut egui::Ui, pos: &mut SerializePosition) -> bool {
    let mut changed = false;
    ui.horizontal(|ui| {
        ui.label("位置:");
        for (name, tag) in [("前缀", 0u8), ("后缀", 1), ("替换", 2)] {
            let cur = match pos {
                SerializePosition::Prefix => 0,
                SerializePosition::Suffix => 1,
                SerializePosition::ReplaceName => 2,
                _ => 3,
            };
            if ui.radio(cur == tag, name).clicked() {
                *pos = match tag {
                    0 => SerializePosition::Prefix,
                    1 => SerializePosition::Suffix,
                    _ => SerializePosition::ReplaceName,
                };
                changed = true;
            }
        }
    });
    changed
}

// =====================================================================
// App 实现
// =====================================================================

impl eframe::App for RenamerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 后台扫描轮询（扫描中定期重绘驱动完成检测）
        if let Some(task) = &self.scan_task {
            if !task.done.load(std::sync::atomic::Ordering::Relaxed) {
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
        self.poll_scan();

        // 记录窗口尺寸（供设置持久化）
        let rect = ui.input(|i| i.viewport_rect());
        self.window_size = [rect.width(), rect.height()];

        ui.ctx().set_visuals(if self.theme_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });

        self.handle_dropped_files(ui);

        // ── 工具栏 ──
        egui::Panel::top("toolbar")
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("📂 添加文件夹").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            self.scan_dir = dir.to_string_lossy().into_owned();
                            self.rescan();
                            self.recompute_preview();
                        }
                    }
                    if ui.button("📄 添加文件").clicked() {
                        if let Some(files) = rfd::FileDialog::new().pick_files() {
                            for f in files {
                                if let Some(fe) = make_entry(&f, self.next_id) {
                                    self.next_id += 1;
                                    self.entries.push(fe);
                                }
                            }
                            self.recompute_preview();
                        }
                    }
                    ui.separator();
                    if ui.button("▶ 重命名").clicked() {
                        self.rename_marked();
                    }
                    // 撤销：下拉显示历史日志（多级撤销）
                    let history = self.undo_history();
                    let label = egui::RichText::new("↩ 撤销").color(if history.is_empty() {
                        ui.visuals().weak_text_color()
                    } else {
                        egui::Color32::from_rgb(0x4C, 0xAF, 0x50)
                    });
                    ui.menu_button(label, |ui| {
                        if history.is_empty() {
                            ui.label("（暂无撤销日志）");
                            return;
                        }
                        for (path, text) in history.iter().take(12) {
                            if ui.button(text).clicked() {
                                self.undo_one(path);
                                ui.close();
                            }
                        }
                    });
                    ui.separator();
                    if ui.button("💾 存预设").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("预设文件", &["ron"])
                            .set_file_name("preset.ron")
                            .save_file()
                        {
                            self.save_preset_to(&path);
                        }
                    }
                    if ui.button("📥 载预设").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("预设文件", &["ron"])
                            .pick_file()
                        {
                            self.load_preset(&path);
                            self.recompute_preview();
                        }
                    }
                    ui.separator();
                    if ui.button("📤 CSV 导出").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("CSV 文件", &["csv"])
                            .set_file_name("renamer-list.csv")
                            .save_file()
                        {
                            let rows: Vec<renamer_services::csv::CsvRow> = self
                                .entries
                                .iter()
                                .map(|e| renamer_services::csv::CsvRow {
                                    name: e.path.to_string(),
                                    new_name: self
                                        .preview_of(e.id)
                                        .map(|p| p.final_path.to_string())
                                        .unwrap_or_default(),
                                    size_bytes: e.props.size,
                                    is_dir: e.is_dir,
                                })
                                .collect();
                            match renamer_services::csv::export_csv(&path, &rows) {
                                Ok(_) => {
                                    self.status_error = false;
                                    self.status_text =
                                        format!("已导出 {} 项到 CSV", rows.len());
                                }
                                Err(e) => {
                                    self.status_error = true;
                                    self.status_text = format!("CSV 导出失败: {e}");
                                }
                            }
                        }
                    }
                    if ui.button("📋 CSV 导入").clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("CSV 文件", &["csv"])
                            .pick_file()
                        {
                            match renamer_services::csv::import_paths(&path) {
                                Ok(paths) => {
                                    let mut added = 0;
                                    for p in paths {
                                        if let Some(fe) = make_entry(Path::new(&p), self.next_id) {
                                            self.next_id += 1;
                                            self.entries.push(fe);
                                            added += 1;
                                        }
                                    }
                                    self.recompute_preview();
                                    self.status_error = false;
                                    self.status_text =
                                        format!("CSV 导入：已添加 {added} 项");
                                }
                                Err(e) => {
                                    self.status_error = true;
                                    self.status_text = format!("CSV 导入失败: {e}");
                                }
                            }
                        }
                    }
                    ui.separator();
                    ui.label(format!("规则: {}", self.rules.len()));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme = if self.theme_dark { "☀" } else { "🌙" };
                        if ui.button(theme).clicked() {
                            self.theme_dark = !self.theme_dark;
                        }
                    });
                });
                ui.add_space(4.0);
            });

        // ── 规则面板（左）──
        egui::Panel::left("rules_panel")
            .resizable(true)
            .default_size(360.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("规则");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        // 添加规则下拉
                        egui::ComboBox::from_id_salt("add_rule_kind")
                            .selected_text("+ 添加规则")
                            .show_ui(ui, |ui| {
                                for kind in RULE_KINDS {
                                    if ui.selectable_label(false, kind).clicked() {
                                        self.rules.push(RuleNode {
                                            rule: default_rule(kind),
                                            enabled: true,
                                            comment: kind.into(),
                                            scope: ApplyTo::Both,
                                        });
                                        ui.close();
                                    }
                                }
                            });
                    });
                });
                ui.separator();

                if self.rules.is_empty() {
                    ui.label("暂无规则，点击「+ 添加规则」");
                }
                let mut remove: Option<usize> = None;
                let mut move_up: Option<usize> = None;
                let mut move_down: Option<usize> = None;
                let mut changed = false;
                let rules_total = self.rules.len();
                for (i, node) in self.rules.iter_mut().enumerate() {
                    let kind = rule_kind_name(&node.rule);
                    egui::CollapsingHeader::new(format!(
                        "rule_{i}###{} {}. {}{}",
                        i, i + 1, kind,
                        if node.enabled { "" } else { "（已禁用）" }
                    ))
                    .default_open(true)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut node.enabled, "启用").changed() {
                                changed = true;
                            }
                            ui.separator();
                            ui.label("范围:");
                            for (name, tag) in [("文件", 0u8), ("文件夹", 1), ("全部", 2)] {
                                let cur = match node.scope {
                                    ApplyTo::Files => 0,
                                    ApplyTo::Folders => 1,
                                    ApplyTo::Both => 2,
                                };
                                if ui.radio(cur == tag, name).clicked() {
                                    node.scope = match tag {
                                        0 => ApplyTo::Files,
                                        1 => ApplyTo::Folders,
                                        _ => ApplyTo::Both,
                                    };
                                    changed = true;
                                }
                            }
                            if i > 0 && ui.small_button("↑").clicked() {
                                move_up = Some(i);
                            }
                            if i + 1 < rules_total && ui.small_button("↓").clicked() {
                                move_down = Some(i);
                            }
                            if ui.small_button("🗑").clicked() {
                                remove = Some(i);
                            }
                        });
                        changed |= edit_rule_ui(ui, &mut node.rule);
                    });
                }
                if let Some(i) = remove {
                    self.rules.remove(i);
                    changed = true;
                }
                if let Some(i) = move_up {
                    self.rules.swap(i, i - 1);
                    changed = true;
                }
                if let Some(i) = move_down {
                    self.rules.swap(i, i + 1);
                    changed = true;
                }
                if changed {
                    self.recompute_preview();
                }
            });

        // ── 中央：筛选 + 扫描开关 + 文件表 ──
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("查找:");
                if ui.text_edit_singleline(&mut self.filter_text).changed() {
                    // 纯 UI 过滤，不需要重算预览
                }
                ui.separator();
                ui.label("包含:");
                if ui.text_edit_singleline(&mut self.filter_include).changed() {
                    self.rescan();
                    self.recompute_preview();
                }
                ui.label("排除:");
                if ui.text_edit_singleline(&mut self.filter_exclude).changed() {
                    self.rescan();
                    self.recompute_preview();
                }
                if ui.checkbox(&mut self.scan_recursive, "递归").changed() {
                    self.rescan();
                    self.recompute_preview();
                }
                if ui.checkbox(&mut self.scan_include_root, "含根目录").changed() {
                    self.rescan();
                    self.recompute_preview();
                }
                ui.separator();
                let changed_count =
                    self.previews.iter().filter(|p| p.changed).count();
                let total_marked = self.entries.iter().filter(|e| e.marked).count();
                ui.label(format!("待重命名: {changed_count} / 勾选: {total_marked}"));
                if ui.small_button("全选").clicked() {
                    for e in &mut self.entries { e.marked = true; }
                }
                if ui.small_button("反选").clicked() {
                    for e in &mut self.entries { e.marked = !e.marked; }
                }
                if ui.small_button("全不选").clicked() {
                    for e in &mut self.entries { e.marked = false; }
                }
            });
            ui.separator();

            if !self.diagnostics.is_empty() {
                let err_count = self
                    .diagnostics
                    .iter()
                    .filter(|d| d.severity == Severity::Error)
                    .count();
                ui.horizontal(|ui| {
                    let color = if err_count > 0 {
                        egui::Color32::from_rgb(0xE5, 0x39, 0x35)
                    } else {
                        egui::Color32::from_rgb(0xFB, 0x8C, 0x00)
                    };
                    ui.label(
                        egui::RichText::new(format!(
                            "⚠ 诊断 {} 条（错误 {err_count}）",
                            self.diagnostics.len()
                        ))
                        .color(color),
                    );
                });
                egui::ScrollArea::vertical().max_height(80.0).show(ui, |ui| {
                    for d in &self.diagnostics {
                        let color = if d.severity == Severity::Error {
                            egui::Color32::from_rgb(0xE5, 0x39, 0x35)
                        } else {
                            egui::Color32::from_rgb(0xFB, 0x8C, 0x00)
                        };
                        ui.label(
                            egui::RichText::new(format!("• {}", d.message)).color(color).small(),
                        );
                    }
                });
                ui.separator();
            }

            let ids = self.filtered_ids();
            use egui_extras::{Column, TableBuilder};
            let table = TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::exact(30.0)) // 勾选
                .column(Column::remainder().at_least(160.0)) // 原名
                .column(Column::remainder().at_least(160.0)) // 新名
                .column(Column::auto().at_least(70.0)) // 大小
                .column(Column::auto().at_least(55.0)) // 类型
                .min_scrolled_height(0.0);

            table.body(|body| {
                body.rows(24.0, ids.len(), |mut row| {
                    let Some(entry_id) = ids.get(row.index()).copied() else { return };
                    let Some(idx) =
                        self.entries.iter().position(|e| e.id == entry_id)
                    else { return };
                    // 先取只读快照，避免与可变借用冲突
                    let (path_str, parent_str, old_name, is_dir, size_kb, depth) = {
                        let e = &self.entries[idx];
                        (
                            e.path.to_string(),
                            e.parent().to_string(),
                            e.file_name(),
                            e.is_dir,
                            e.props.size / 1024,
                            e.depth,
                        )
                    };
                    let selected = self.selected_id == Some(entry_id);
                    let preview = self.preview_of(entry_id);
                    let new_name = preview
                        .map(|p| p.final_path.file_name().map(|n| n.to_string()).unwrap_or_default())
                        .unwrap_or_default();
                    let modified = preview.map(|p| p.changed).unwrap_or(false);
                    let entry_errors: Vec<String> = self
                        .diagnostics
                        .iter()
                        .filter(|d| d.id == Some(entry_id) && d.severity == Severity::Error)
                        .map(|d| d.message.clone())
                        .collect();

                    // 勾选列
                    row.col(|ui| {
                        let mut m = self.entries[idx].marked;
                        if ui.checkbox(&mut m, "").changed() {
                            self.entries[idx].marked = m;
                        }
                    });
                    // 原名（树形缩进 + 折叠按钮 + 右键菜单）
                    row.col(|ui| {
                        ui.horizontal(|ui| {
                            ui.add_space(depth as f32 * 16.0);
                            if is_dir {
                                let is_collapsed = self.collapsed.contains(&path_str);
                                let label = if is_collapsed { "▸" } else { "▾" };
                                if ui.small_button(label).clicked() {
                                    if is_collapsed {
                                        self.collapsed.remove(&path_str);
                                    } else {
                                        self.collapsed.insert(path_str.clone());
                                    }
                                }
                            }
                            let resp = ui.selectable_label(selected, &old_name);
                            if resp.clicked() {
                                self.selected_id = Some(entry_id);
                            }
                            resp.context_menu(|ui| {
                            if ui.button("📁 在资源管理器中显示").clicked() {
                                let _ =
                                    renamer_platform::shell::open_folder_and_select(&path_str);
                                ui.close();
                            }
                            if ui.button("⌨ 在终端打开").clicked() {
                                let _ = renamer_platform::shell::open_terminal(&parent_str);
                                ui.close();
                            }
                            if ui.button("🗑 删除到回收站").clicked() {
                                match renamer_platform::shell::delete_to_recycle_bin(&[
                                    path_str.clone(),
                                ]) {
                                    Ok(_) => {
                                        self.rescan();
                                        self.recompute_preview();
                                        self.status_error = false;
                                        self.status_text = "已删除到回收站".into();
                                    }
                                    Err(e) => {
                                        self.status_error = true;
                                        self.status_text = format!("删除失败: {e}");
                                    }
                                }
                                ui.close();
                            }
                            });
                        });
                    });
                    // 新名（预览高亮）
                    row.col(|ui| {
                        let mut label = egui::RichText::new(&new_name);
                        if !entry_errors.is_empty() {
                            label = label.color(egui::Color32::from_rgb(0xE5, 0x39, 0x35));
                        } else if modified {
                            label = label
                                .color(egui::Color32::from_rgb(0x4C, 0xAF, 0x50))
                                .strong();
                        } else {
                            label = label.color(ui.visuals().weak_text_color());
                        }
                        let resp = ui.label(label);
                        if !entry_errors.is_empty() {
                            resp.on_hover_text(entry_errors.join("\n"));
                        }
                    });
                    row.col(|ui| {
                        ui.label(format!("{size_kb} KB"));
                    });
                    row.col(|ui| {
                        ui.label(if is_dir { "文件夹" } else { "文件" });
                    });
                });
            });
        });

        // ── 状态栏 ──
        egui::Panel::bottom("status_bar")
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    let scanning = self
                        .scan_task
                        .as_ref()
                        .map(|t| !t.done.load(std::sync::atomic::Ordering::Relaxed))
                        .unwrap_or(false);
                    if scanning {
                        ui.spinner();
                        if let Some(t) = &self.scan_task {
                            let n =
                                t.count.load(std::sync::atomic::Ordering::Relaxed);
                            let text = egui::RichText::new(format!(
                                "扫描中… {}（已发现 {n} 项）",
                                t.dir
                            ));
                            ui.label(text);
                        }
                    } else {
                        let text = if self.status_error {
                            egui::RichText::new(&self.status_text)
                                .color(egui::Color32::from_rgb(0xE5, 0x39, 0x35))
                        } else {
                            egui::RichText::new(&self.status_text)
                        };
                        ui.label(text);
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!(
                            "v{} · 共 {} 项",
                            env!("CARGO_PKG_VERSION"),
                            self.entries.len()
                        ));
                    });
                });
            });
    }
    fn on_exit(&mut self) {
        self.to_settings().save();
    }
}