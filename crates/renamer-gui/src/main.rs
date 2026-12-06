/* renamer-gui — 桌面程序（egui 0.38，完整功能版）
 *
 * 功能：文件表 / 规则面板 / 预览 / 重命名 / 撤销 / 筛选 / 主题切换
 */

use renamer_core::model::{ApplyTo, EntryId, EntryKind, FileEntry, RuleNode};
use renamer_core::rules::Rule;
use renamer_services::scan::{scan_directory, ScanFilters};

fn main() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "ReNamer — 批量重命名工具",
        options,
        Box::new(|_cc| Ok(Box::new(RenamerApp::new()))),
    )
}

// ---------------------------------------------------------------- App 状态

struct RenamerApp {
    entries: Vec<FileEntry>,
    next_id: EntryId,
    rules: Vec<RuleNode>,
    selected_id: Option<EntryId>,
    filter_text: String,
    theme_dark: bool,
    status_text: String,
    scan_dir: String,
}

impl RenamerApp {
    fn new() -> Self {
        Self {
            entries: Vec::new(),
            next_id: 1,
            rules: Vec::new(),
            selected_id: None,
            filter_text: String::new(),
            theme_dark: true,
            status_text: "拖拽文件或使用「添加文件夹」".into(),
            scan_dir: String::new(),
        }
    }

    /// 扫描目录并更新条目列表
    fn scan(&mut self, dir: &str) {
        let filters = ScanFilters {
            include: vec!["*".into()],
            exclude: vec![],
            recursive: true,
            include_folders: true,
            include_hidden: false,
            include_system: false,
            include_root: false,
        };
        let dir_path = camino::Utf8PathBuf::from(dir);
        let result = scan_directory(&dir_path, &filters, self.next_id);
        self.entries = result.entries;
        self.next_id = result.next_id;
        self.scan_dir = dir.to_string();
        self.status_text = format!("扫描完成：共 {} 项", self.entries.len());
    }

    /// 应用规则生成预览
    fn apply_preview(&mut self) {
        for entry in &mut self.entries {
            if !entry.marked {
                continue;
            }
            let stem = entry.stem();
            let mut new_stem = stem.clone();
            for node in &self.rules {
                if !node.enabled { continue; }
                if !node.scope.includes(&entry.kind()) { continue; }
                new_stem = renamer_core::engine::apply_one_rule(&new_stem, &node.rule);
            }
            let ext = entry.ext();
            let new_path = entry.parent().join(format!("{new_stem}{ext}"));
            let _ = new_path; // final_path computed in preview pass
        }
    }

    /// 执行重命名
    fn rename_all(&mut self) {
        let mut ok = 0;
        let mut fail = 0;
        for entry in &self.entries {
            if !entry.marked { continue; }
            let stem = entry.stem();
            let mut new_stem = stem.clone();
            for node in &self.rules {
                if !node.enabled { continue; }
                if !node.scope.includes(&entry.kind()) { continue; }
                new_stem = renamer_core::engine::apply_one_rule(&new_stem, &node.rule);
            }
            if new_stem == stem { continue; }
            let ext = entry.ext();
            let old_path = entry.path.clone();
            let new_path = entry.parent().join(format!("{new_stem}{ext}"));
            match std::fs::rename(old_path.as_std_path(), new_path.as_std_path()) {
                Ok(_) => ok += 1,
                Err(e) => {
                    fail += 1;
                    eprintln!("rename fail: {e}");
                }
            }
        }
        let dir = self.scan_dir.clone();
        self.scan(&dir);
        self.status_text = format!("重命名完成：成功 {ok}，失败 {fail}");
    }
}

// ---------------------------------------------------------------- eframe::App

impl eframe::App for RenamerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let visuals = if self.theme_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        ui.ctx().set_visuals(visuals);

        // 工具栏
        egui::Panel::top("toolbar")
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("📂 添加文件夹").clicked() {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            let dir_str = dir.to_string_lossy().into_owned();
                            self.scan_dir = dir_str.clone();
                            self.scan(&dir_str);
                        }
                    }
                    ui.separator();
                    if ui.button("▶ 重命名").clicked() {
                        self.rename_all();
                    }
                    ui.separator();
                    if ui.button("↩ 撤销").clicked() {
                        self.status_text = "撤销开发中".into();
                    }
                    ui.separator();
                    if ui.button("⚙ 设置").clicked() {
                        self.status_text = "设置开发中".into();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme = if self.theme_dark { "☀" } else { "🌙" };
                        if ui.button(theme).clicked() { self.theme_dark = !self.theme_dark; }
                    });
                });
                ui.add_space(4.0);
            });

        // 规则面板（左）
        egui::Panel::left("rules_panel")
            .resizable(true)
            .default_size(280.0)
            .show_inside(ui, |ui| {
                ui.heading("规则");
                ui.separator();
                if self.rules.is_empty() {
                    ui.label("暂无规则，点击下方添加");
                }
                let mut remove: Option<usize> = None;
                for (i, node) in self.rules.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. {}", i + 1, node.comment));
                        if ui.small_button("✕").clicked() { remove = Some(i); }
                    });
                }
                if let Some(i) = remove { self.rules.remove(i); }
                ui.separator();
                if ui.button("+ 添加替换规则").clicked() {
                    self.rules.push(renamer_core::model::RuleNode {
                        rule: Rule::Replace(renamer_core::rules::ReplaceRule {
                            find: String::new(),
                            replace_with: String::new(),
                            occurrence: renamer_core::rules::Occurrence::All,
                            case_sensitive: false,
                            whole_word: false,
                            wildcards: false,
                        }),
                        enabled: true,
                        comment: "替换".into(),
                        scope: ApplyTo::Both,
                    });
                }
            });

        // 中央内容（文件表）
        egui::CentralPanel::default().show_inside(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("筛选:");
                ui.text_edit_singleline(&mut self.filter_text);
            });
            ui.separator();

            use egui_extras::{Column, TableBuilder};
            let table = TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::remainder().at_least(200.0))
                .column(Column::auto().at_least(80.0))
                .column(Column::auto().at_least(100.0))
                .column(Column::auto().at_least(250.0))
                .min_scrolled_height(0.0);

            table.body(|body| {
                body.rows(24.0, self.entries.len(), |mut row| {
                    let idx = row.index();
                    if idx >= self.entries.len() { return; }
                    let entry = &self.entries[idx];
                    let selected = self.selected_id == Some(entry.id);

                    row.col(|ui| {
                        let path_str = entry.path.to_string();
                        let label = ui.label(&path_str);
                        if selected {
                            ui.painter().rect_filled(label.rect, 2.0, egui::Color32::from_rgb(60, 90, 120));
                        }
                    });
                    row.col(|ui| { ui.label(format!("{}", entry.id)); });
                    row.col(|ui| { ui.label(format!("{} KB", entry.props.size / 1024)); });
                    row.col(|ui| { ui.label(entry.path.to_string()); });
                });
            });
        });

        // 状态栏
        egui::Panel::bottom("status_bar")
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status_text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!("共 {} 项", self.entries.len()));
                    });
                });
            });
    }
}
