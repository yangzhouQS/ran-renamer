/* renamer-gui — 桌面程序（egui 0.38，使用 Panel API）
 *
 * egui 0.38 API 变化 [对照源码]：
 *   - eframe::App trait: fn ui(&mut self, ui: &mut egui::Ui, frame: &mut Frame)
 *   - Panel::left/top/bottom/right 替代旧的 SidePanel/TopBottomPanel
 *   - Panel::show(ui, ...) 接收 &mut Ui（不是 &Context）
 *   - CentralPanel::default().show(ui, ...) 接收 &mut Ui
 *   - Context::run_ui(input, |ui| ...) 取代 Context::run
 */

use renamer_core::model::{EntryId, FileEntry};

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

// ---------------------------------------------------------------- App

struct RenamerApp {
    entries: Vec<FileEntry>,
    next_id: EntryId,
    rules: Vec<renamer_core::model::RuleNode>,
    selected_id: Option<EntryId>,
    filter_text: String,
    theme_dark: bool,
    status_text: String,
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
            status_text: "拖拽文件或使用菜单添加".into(),
        }
    }
}

impl eframe::App for RenamerApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        // 主题
        let visuals = if self.theme_dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        };
        ui.ctx().set_visuals(visuals);

        // 顶部工具栏
        egui::Panel::top("toolbar")
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if ui.button("📂 添加文件").clicked() {
                        self.status_text = "添加文件功能开发中".into();
                    }
                    if ui.button("📁 添加文件夹").clicked() {
                        self.status_text = "添加文件夹功能开发中".into();
                    }
                    ui.separator();
                    if ui.button("▶ 重命名").clicked() {
                        self.status_text = "重命名功能开发中".into();
                    }
                    if ui.button("↩ 撤销").clicked() {
                        self.status_text = "撤销功能开发中".into();
                    }
                    ui.separator();
                    if ui.button("⚙ 设置").clicked() {
                        self.status_text = "设置功能开发中".into();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        let theme_label = if self.theme_dark { "☀" } else { "🌙" };
                        if ui.button(theme_label).clicked() {
                            self.theme_dark = !self.theme_dark;
                        }
                    });
                });
                ui.add_space(4.0);
            });

        // 左侧规则面板
        egui::Panel::left("rules_left")
            .resizable(true)
            .default_size(300.0)
            .show_inside(ui, |ui| {
                ui.heading("规则");
                ui.separator();
                if self.rules.is_empty() {
                    ui.label("点击下方按钮添加规则");
                }
                let mut remove_idx: Option<usize> = None;
                for (i, node) in self.rules.iter().enumerate() {
                    ui.horizontal(|ui| {
                        ui.label(format!("{}. {}", i + 1, node.comment));
                        if ui.small_button("✕").clicked() {
                            remove_idx = Some(i);
                        }
                    });
                }
                if let Some(i) = remove_idx {
                    self.rules.remove(i);
                }
                if ui.button("+ 添加规则").clicked() {
                    self.status_text = "添加规则功能开发中".into();
                }
            });

        // 底部状态栏
        egui::Panel::bottom("status_bottom")
            .show_separator_line(false)
            .show_inside(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(&self.status_text);
                    ui.with_layout(
                        egui::Layout::right_to_left(egui::Align::Center),
                        |ui| {
                            ui.label(format!("共 {} 项", self.entries.len()));
                        },
                    );
                });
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
                    let index = row.index();
                    if index >= self.entries.len() {
                        return;
                    }
                    let entry = &self.entries[index];
                    let selected = self.selected_id == Some(entry.id);

                    row.col(|ui| {
                        let path_str = entry.path.to_string();
                        let label = ui.label(&path_str);
                        if selected {
                            ui.painter().rect_filled(
                                label.rect,
                                2.0,
                                egui::Color32::from_rgb(60, 90, 120),
                            );
                        }
                    });
                    row.col(|ui| {
                        ui.label(format!("{}", entry.id));
                    });
                    row.col(|ui| {
                        ui.label(format!("{} KB", entry.props.size / 1024));
                    });
                    row.col(|ui| {
                        ui.label(entry.path.to_string());
                    });
                });
            });
        });
    }
}
