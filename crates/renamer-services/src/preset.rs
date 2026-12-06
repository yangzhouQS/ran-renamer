/* preset.rs — 预设读写（RON 格式） */

use renamer_core::model::ApplyTo;
use renamer_core::rules::Rule;
use std::path::Path;

/// 预设文件结构
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PresetFile {
    pub name: String,
    pub rules: Vec<PresetRuleEntry>,
    #[serde(default)]
    pub filters: Option<PresetFilters>,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PresetRuleEntry {
    pub enabled: bool,
    #[serde(default = "default_scope")]
    pub scope: ApplyTo,
    pub rule: Rule,
    #[serde(default)]
    pub comment: String,
}

fn default_scope() -> ApplyTo {
    ApplyTo::Both
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PresetFilters {
    pub include: Vec<String>,
    pub exclude: Vec<String>,
    #[serde(default = "default_true")]
    pub recursive: bool,
}

fn default_true() -> bool {
    true
}

/// 保存预设到文件
pub fn save_preset(path: &Path, preset: &PresetFile) -> Result<(), String> {
    let content = ron::ser::to_string_pretty(preset, ron::ser::PrettyConfig::default())
        .map_err(|e| format!("RON 序列化失败: {e}"))?;
    std::fs::write(path, content).map_err(|e| format!("写入文件失败: {e}"))
}

/// 从文件加载预设
pub fn load_preset(path: &Path) -> Result<PresetFile, String> {
    let content = std::fs::read_to_string(path).map_err(|e| format!("读取文件失败: {e}"))?;
    ron::de::from_str(&content).map_err(|e| format!("RON 反序列化失败: {e}"))
}
