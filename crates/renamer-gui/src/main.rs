/* renamer-gui — 桌面程序（egui 0.38 完整功能版）
 *
 * Phase 2 交付项：规则编辑面板 / 预览高亮 / 拖放
 */

use renamer_core::model::{ApplyTo, EntryId, FileEntry, RuleNode};
use renamer_core::rules::Rule;

fn main() -> Result<(), eframe::Error> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1280.0, 800.0])
            .with_min_inner_size([900.0, 560.0]),
        ..Default::default()
    };
    let mut app = RenamerApp::new();
    if let Some(dir) = std::env::args().nth(1) {
        app.scan(&dir);
    }
    // 第二参数：预设 RON 文件（启动加载规则）
    if let Some(preset_arg) = std::env::args().nth(2) {
        match renamer_services::preset::load_preset(std::path::Path::new(&preset_arg)) {
            Ok(pf) => {
                app.rules = pf
                    .rules
                    .into_iter()
                    .map(|e| RuleNode {
                        rule: e.rule,
                        enabled: e.enabled,
                        comment: if e.comment.is_empty() { "预设".into() } else { e.comment },
                        scope: e.scope,
                    })
                    .collect();
            }
            Err(e) => app.status_text = format!("预设加载失败: {e}"),
        }
    }
    app.recompute_preview();
    eframe::run_native(
        "ReNamer — 批量重命名工具",
        options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}

struct RenamerApp {
    entries: Vec<FileEntry>,
    next_id: EntryId,
    rules: Vec<RuleNode>,
    selected_id: Option<EntryId>,
    filter_text: String,
    theme_dark: bool,
    status_text: String,
    scan_dir: String,
    /// 预览结果：entry_id -> 新文件名（含扩展名）
    previews: Vec<(EntryId, String)>,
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
            status_text: "拖拽文件/文件夹到窗口，或使用「添加文件夹」".into(),
            scan_dir: String::new(),
            previews: Vec::new(),
        }
    }

    fn scan(&mut self, dir: &str) {
        let filters = renamer_services::scan::ScanFilters {
            include: vec!["*".into()],
            exclude: vec![],
            recursive: false,
            include_folders: true,
            include_hidden: false,
            include_system: false,
            include_root: false,
        };
        let dir_path = camino::Utf8PathBuf::from(dir);
        let result = renamer_services::scan::scan_directory(&dir_path, &filters, self.next_id);
        self.next_id = result.next_id;
        self.entries = result.entries;
        self.scan_dir = dir.to_string();
        self.status_text = format!("扫描完成：共 {} 项", self.entries.len());
    }

    /// 预览：对每个条目的 stem 依次应用启用的规则（按 scope 过滤）
    fn recompute_preview(&mut self) {
        self.previews.clear();
        let active: Vec<&RuleNode> = self.rules.iter().filter(|n| n.enabled).collect();
        for entry in &self.entries {
            let ext = entry.ext();
            let mut stem = entry.stem().to_string();
            for node in &active {
                if !node.scope.includes(&entry.kind()) {
                    continue;
                }
                stem = renamer_core::engine::apply_one_rule(&stem, &node.rule);
            }
            self.previews.push((entry.id, format!("{stem}{ext}")));
        }
    }

    fn preview_of(&self, id: EntryId) -> Option<&str> {
        self.previews
            .iter()
            .find(|(eid, _)| *eid == id)
            .map(|(_, n)| n.as_str())
    }

    fn filtered_indices(&self) -> Vec<usize> {
        let f = self.filter_text.to_lowercase();
        self.entries
            .iter()
            .enumerate()
            .filter(|(_, e)| {
                f.is_empty() || e.path.to_string().to_lowercase().contains(&f)
            })
            .map(|(i, _)| i)
            .collect()
    }

    fn rename_all(&mut self) {
        self.recompute_preview();
        let mut ok = 0;
        let mut fail = 0;
        for entry in &self.entries {
            let Some(new_name) = self.preview_of(entry.id) else { continue };
            let old_name = entry
                .path
                .file_name()
                .map(|n| n.to_string())
                .unwrap_or_default();
            if new_name == old_name {
                continue;
            }
            let new_path = entry.path.parent().unwrap_or(&entry.path).join(new_name);
            match std::fs::rename(entry.path.as_std_path(), new_path.as_std_path()) {
                Ok(_) => ok += 1,
                Err(e) => {
                    fail += 1;
                    eprintln!("rename fail: {e}");
                }
            }
        }
        if !self.scan_dir.is_empty() {
            let dir = self.scan_dir.clone();
            self.scan(&dir);
        }
        self.recompute_preview();
        self.status_text = format!("重命名完成：成功 {ok}，失败 {fail}");
    }

    fn add_replace_rule(&mut self) {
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

    fn add_remove_rule(&mut self) {
        self.rules.push(renamer_core::model::RuleNode {
            rule: Rule::Remove(renamer_core::rules::RemoveRule {
                text: String::new(),
                occurrence: renamer_core::rules::Occurrence::All,
                case_sensitive: false,
                whole_word: false,
                wildcards: false,
            }),
            enabled: true,
            comment: "删除".into(),
            scope: ApplyTo::Both,
        });
    }

    /// 拖放：把 dropped 文件/目录加入列表
    fn handle_dropped_files(&mut self, ui: &egui::Ui) {
        let dropped: Vec<egui::DroppedFileHandle> =
            ui.ctx().input(|i| i.raw.dropped_files.clone());
        if dropped.is_empty() {
            return;
        }
        let mut count = 0usize;
        for d in &dropped {
            let p = d.path().to_path_buf();
            let p_str = p.to_string_lossy().into_owned();
            if p.is_dir() {
                let before = self.entries.len();
                self.scan(&p_str);
                count += self.entries.len() - before;
            } else if let Some(fe) = make_entry(&p, self.next_id) {
                self.next_id += 1;
                self.entries.push(fe);
                count += 1;
            }
        }
        self.recompute_preview();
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
        ai_risk: 0,
        state: renamer_core::model::EntryState::Pending,
    })
}

impl eframe::App for RenamerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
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
                            let dir_str = dir.to_string_lossy().into_owned();
                            self.scan(&dir_str);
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
                        self.rename_all();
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

        // ── 规则面板（左）：编辑内容 ──
        egui::Panel::left("rules_panel")
            .resizable(true)
            .default_size(320.0)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("规则");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("+ 删除").clicked() {
                            self.add_remove_rule();
                            self.recompute_preview();
                        }
                        if ui.small_button("+ 替换").clicked() {
                            self.add_replace_rule();
                            self.recompute_preview();
                        }
                    });
                });
                ui.separator();

                let mut remove: Option<usize> = None;
                let mut changed = false;
                for (i, node) in self.rules.iter_mut().enumerate() {
                    egui::CollapsingHeader::new(format!("rule_{i}###规则 {}：{}", i + 1, node.comment))
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut node.enabled, "启用").changed() {
                                    changed = true;
                                }
                                ui.separator();
                                if ui.small_button("🗑").clicked() {
                                    remove = Some(i);
                                }
                            });
                            // scope 下拉
                            ui.horizontal(|ui| {
                                ui.label("作用范围:");
                                let mut sel = match node.scope {
                                    ApplyTo::Files => 0,
                                    ApplyTo::Folders => 1,
                                    ApplyTo::Both => 2,
                                };
                                let mut scope_changed = false;
                                if ui.radio_value(&mut sel, 0, "仅文件").changed() {
                                    scope_changed = true;
                                }
                                if ui.radio_value(&mut sel, 1, "仅文件夹").changed() {
                                    scope_changed = true;
                                }
                                if ui.radio_value(&mut sel, 2, "全部").changed() {
                                    scope_changed = true;
                                }
                                if scope_changed {
                                    node.scope = match sel {
                                        0 => ApplyTo::Files,
                                        1 => ApplyTo::Folders,
                                        _ => ApplyTo::Both,
                                    };
                                    changed = true;
                                }
                            });
                            // 按规则类型编辑参数
                            match &mut node.rule {
                                Rule::Replace(r) => {
                                    changed |= ui
                                        .horizontal(|ui| {
                                            let a = ui.label("查找:");
                                            ui.add_space(4.0);
                                            let b = ui.text_edit_singleline(&mut r.find);
                                            a.changed() || b.changed()
                                        })
                                        .inner;
                                    changed |= ui
                                        .horizontal(|ui| {
                                            let a = ui.label("替换:");
                                            ui.add_space(4.0);
                                            let b = ui.text_edit_singleline(&mut r.replace_with);
                                            a.changed() || b.changed()
                                        })
                                        .inner;
                                    changed |= ui.checkbox(&mut r.case_sensitive, "区分大小写").changed();
                                    changed |= ui.checkbox(&mut r.wildcards, "通配符").changed();
                                }
                                Rule::Remove(r) => {
                                    changed |= ui
                                        .horizontal(|ui| {
                                            let a = ui.label("文本:");
                                            ui.add_space(4.0);
                                            let b = ui.text_edit_singleline(&mut r.text);
                                            a.changed() || b.changed()
                                        })
                                        .inner;
                                    changed |= ui.checkbox(&mut r.case_sensitive, "区分大小写").changed();
                                    changed |= ui.checkbox(&mut r.wildcards, "通配符").changed();
                                }
                                _ => {
                                    ui.label("(该规则类型暂无可编辑参数)");
                                }
                            }
                        });
                }
                if let Some(i) = remove {
                    self.rules.remove(i);
                    changed = true;
                }
                if changed {
                    self.recompute_preview();
                }
            });

        // ── 中央文件表：预览高亮 ──
        egui::CentralPanel::default().show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label("筛选:");
                if ui.text_edit_singleline(&mut self.filter_text).changed() {
                    self.recompute_preview();
                }
                ui.separator();
                ui.label(format!(
                    "待重命名: {}",
                    self.previews
                        .iter()
                        .filter(|(id, n)| {
                            self.entries
                                .iter()
                                .find(|e| e.id == *id)
                                .map(|e| {
                                    n != &e.path
                                        .file_name()
                                        .map(|x| x.to_string())
                                        .unwrap_or_default()
                                })
                                .unwrap_or(false)
                        })
                        .count()
                ));
            });
            ui.separator();

            let indices = self.filtered_indices();
            use egui_extras::{Column, TableBuilder};
            let table = TableBuilder::new(ui)
                .striped(true)
                .resizable(true)
                .column(Column::remainder().at_least(180.0))
                .column(Column::remainder().at_least(180.0))
                .column(Column::auto().at_least(80.0))
                .column(Column::auto().at_least(70.0))
                .min_scrolled_height(0.0);

            table.body(|body| {
                body.rows(24.0, indices.len(), |mut row| {
                    if let Some(idx) = indices.get(row.index()) {
                        let entry = &self.entries[*idx];
                        let selected = self.selected_id == Some(entry.id);
                        let old_name = entry
                            .path
                            .file_name()
                            .map(|n| n.to_string())
                            .unwrap_or_default();
                        let new_name = self.preview_of(entry.id).unwrap_or("").to_string();
                        let modified = !new_name.is_empty() && new_name != old_name;

                        // 原名
                        row.col(|ui| {
                            let resp = ui.selectable_label(selected, &old_name);
                            if resp.clicked() {
                                self.selected_id = Some(entry.id);
                            }
                        });
                        // 新名（预览高亮：有变化=绿色，无变化=暗淡）
                        row.col(|ui| {
                            if modified {
                                ui.label(
                                    egui::RichText::new(&new_name)
                                        .color(egui::Color32::from_rgb(0x4C, 0xAF, 0x50))
                                        .strong(),
                                );
                            } else {
                                ui.label(
                                    egui::RichText::new(&new_name)
                                        .color(ui.visuals().weak_text_color()),
                                );
                            }
                        });
                        row.col(|ui| {
                            ui.label(format!("{} KB", entry.props.size / 1024));
                        });
                        row.col(|ui| {
                            ui.label(match entry.kind() {
                                renamer_core::model::EntryKind::File => "文件",
                                renamer_core::model::EntryKind::Folder => "文件夹",
                            });
                        });
                    } else {
                        row.col(|_| {});
                        row.col(|_| {});
                        row.col(|_| {});
                        row.col(|_| {});
                    }
                });
            });
        });

        // ── 状态栏 ──
        egui::Panel::bottom("status_bar")
            .show_separator_line(false)
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status_text);
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(format!("共 {} 项", self.entries.len()));
                    });
                });
            });
    }
}
