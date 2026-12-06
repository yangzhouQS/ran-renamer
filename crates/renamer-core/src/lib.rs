/* renamer-core — 领域层：纯逻辑，无 IO、无 GUI、无平台依赖 */

pub mod model;
pub mod rules;
pub mod engine;
pub mod meta;
pub mod translit_tables;

pub use camino::Utf8PathBuf;
pub use engine::*;
pub use meta::*;
pub use model::*;

