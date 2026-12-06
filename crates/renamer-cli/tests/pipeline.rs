/* 引擎管线端到端集成测试（开发计划 1.10）
 *
 * 覆盖：两阶段预览（ADR-8）/ 后序执行 / 撤销日志（逆序恢复）/ 冲突修正 /
 * 元标签替换 / 正则规则 / 序号规则 / 作用域过滤
 */

use renamer_core::engine::{
    build_rename_plan, execute_plan, fix_conflicts, preview_entries, preview_and_validate,
    undo_log, EngineContext, ScriptExecutor,
};
use renamer_core::meta::{MetaCategory, MetaTag, MetaValue, MetaValues};
use renamer_core::model::{ApplyTo, FileEntry, FileProps, RuleNode, Severity};
use renamer_core::rules::{DeleteEnd, DeleteRule, DeleteStart, RegexRule, Rule, SerializeRule};
use renamer_core::rules::{ReplaceRule, SerializePosition};
use std::path::Path;

fn make_entry(path: &str, is_dir: bool, id: u64, depth: u32) -> FileEntry {
    FileEntry {
        id,
        path: camino::Utf8PathBuf::from(path),
        is_dir,
        depth,
        parent_id: None,
        marked: true,
        props: FileProps { size: 100, created: None, modified: None },
        ai_risk: 0,
        state: renamer_core::model::EntryState::Pending,
    }
}

fn replace_rule(find: &str, with: &str) -> RuleNode {
    RuleNode {
        rule: Rule::Replace(ReplaceRule {
            find: find.into(),
            replace_with: with.into(),
            occurrence: renamer_core::rules::Occurrence::All,
            case_sensitive: false,
            whole_word: false,
            wildcards: false,
        }),
        enabled: true,
        comment: "替换".into(),
        scope: ApplyTo::Both,
    }
}

fn exec_on_disk(entries: &[FileEntry], rules: &[RuleNode]) -> (usize, usize) {
    let mut ctx = EngineContext::default();
    let (mut previews, diags) = preview_entries(entries, rules, &mut ctx);
    assert!(
        diags.iter().all(|d| d.severity != renamer_core::model::Severity::Error),
        "预览诊断含错误: {diags:?}"
    );
    fix_conflicts(&mut previews);
    let plan = build_rename_plan(&previews);
    let (ok, fail, _log) = execute_plan(&plan);
    (ok, fail)
}

#[test]
fn nested_folder_rename_inside_out() {
    // 根/a/b/c.txt：文件夹 c 与 文件 c.txt 同 stem；执行后 b、a 也要改名
    let tmp = std::env::temp_dir().join(format!("rn_pipe_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let a = tmp.join("aaa");
    let b = a.join("bbb");
    std::fs::create_dir_all(&b).unwrap();
    std::fs::write(b.join("notes.txt"), "x").unwrap();

    let entries = vec![
        make_entry(b.join("notes.txt").to_str().unwrap(), false, 1, 2),
        make_entry(b.to_str().unwrap(), true, 2, 1),
        make_entry(a.to_str().unwrap(), true, 3, 0),
    ];
    let rules = vec![replace_rule("aaa", "xxx"), replace_rule("bbb", "yyy")];

    let (ok, fail) = exec_on_disk(&entries, &rules);
    // notes.txt 不含 aaa/bbb，changed=false 不进计划；两个文件夹名成功改写
    assert_eq!((ok, fail), (2, 0), "两个文件夹改名成功");
    let new_file = tmp.join("xxx").join("yyy").join("notes.txt");
    assert!(new_file.exists(), "最终文件存在: {}", new_file.display());
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn undo_restores_nested_tree() {
    let tmp = std::env::temp_dir().join(format!("rn_undo_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    let a = tmp.join("old_dir");
    std::fs::create_dir_all(&a).unwrap();
    std::fs::write(a.join("old_file.txt"), "y").unwrap();

    let entries = vec![
        make_entry(a.join("old_file.txt").to_str().unwrap(), false, 1, 1),
        make_entry(a.to_str().unwrap(), true, 2, 0),
    ];
    let rules = vec![replace_rule("old", "new")];

    let mut ctx = EngineContext::default();
    let (mut previews, _) = preview_entries(&entries, &rules, &mut ctx);
    fix_conflicts(&mut previews);
    let plan = build_rename_plan(&previews);
    let (ok, fail, mut log) = execute_plan(&plan);
    assert_eq!((ok, fail), (2, 0));
    assert!(!a.exists(), "旧目录应已不存在");
    assert!(tmp.join("new_dir/new_file.txt").exists());

    // 撤销（逆序恢复，V1）
    let (restored, failed) = undo_log(&mut log);
    assert_eq!((restored, failed), (2, 0));
    assert!(a.exists(), "撤销后旧目录恢复");
    assert!(a.join("old_file.txt").exists(), "撤销后旧文件恢复");
    assert!(!tmp.join("new_dir").exists(), "新结构应已消失");
    let _ = std::fs::remove_dir_all(&tmp);
}

#[test]
fn conflict_gets_number_suffix() {
    let mut ctx = EngineContext::default();
    let entries = vec![
        make_entry("C:\\t\\a.txt", false, 1, 0),
        make_entry("C:\\t\\a.txt", false, 2, 0), // 同名 → 冲突
    ];
    let rules = vec![replace_rule("a", "renamed")];
    let (mut previews, _) = preview_entries(&entries, &rules, &mut ctx);
    fix_conflicts(&mut previews);
    let names: Vec<String> = previews
        .iter()
        .map(|p| p.final_path.file_name().unwrap().to_string())
        .collect();
    assert_ne!(names[0].to_lowercase(), names[1].to_lowercase(), "修复后两目标不同: {names:?}");
    assert!(names[1].contains("(1)"), "第二个带序号: {names:?}");
}

#[test]
fn meta_tag_substitution_in_insert() {
    // <Size> 与 <FileName> 应被替换为真实值
    let mut ctx = EngineContext::default();
    let meta_fn = |_e: &FileEntry| {
        vec![
            (
                MetaTag { category: MetaCategory::File, name: "Size".into() },
                MetaValue::Number(1024.0),
            ),
            (
                MetaTag { category: MetaCategory::File, name: "FileName".into() },
                MetaValue::Text("report.docx".into()),
            ),
        ] as MetaValues
    };
    ctx.meta = Some(&meta_fn);
    let entries = vec![make_entry("C:\\t\\report.docx", false, 1, 0)];
    let rules = vec![RuleNode {
        rule: Rule::Insert(renamer_core::rules::InsertRule {
            text: "_<Size>_".into(),
            position: renamer_core::rules::InsertPosition::Prefix,
            right_to_left: false,
        }),
        enabled: true,
        comment: "插入".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    assert_eq!(previews[0].new_stem, "_1024_report", "元标签替换: {}", previews[0].new_stem);
}

#[test]
fn regex_rule_replaces() {
    let mut ctx = EngineContext::default();
    let entries = vec![make_entry("C:\\t\\Episode_01_pilot.mkv", false, 1, 0)];
    let rules = vec![RuleNode {
        rule: Rule::Regex(RegexRule {
            pattern: "_pilot".into(),
            replacement: String::new(),
            case_sensitive: false,
        }),
        enabled: true,
        comment: "正则".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    assert_eq!(previews[0].new_stem, "Episode_01", "{}", previews[0].new_stem);
}

#[test]
fn serialize_rule_increments() {
    let mut ctx = EngineContext::default();
    let entries = vec![
        make_entry("C:\\t\\song.mp3", false, 1, 0),
        make_entry("C:\\t\\song2.mp3", false, 2, 0),
        make_entry("C:\\t\\song3.mp3", false, 3, 0),
    ];
    let rules = vec![RuleNode {
        rule: Rule::Serialize(SerializeRule {
            position: SerializePosition::Prefix,
            start: 1,
            step: 1,
            repeat: 1,
            reset_every: None,
            reset_on_folder_change: false,
            pad_to: Some(2),
            number_system: renamer_core::rules::NumberSystem::Decimal,
        }),
        enabled: true,
        comment: "序号".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    assert_eq!(previews[0].new_stem, "01song");
    assert_eq!(previews[1].new_stem, "02song2");
    assert_eq!(previews[2].new_stem, "03song3");
}

#[test]
fn scope_filters_rules() {
    let mut ctx = EngineContext::default();
    let entries = vec![
        make_entry("C:\\t\\file1.txt", false, 1, 0),
        make_entry("C:\\t\\dir1", true, 2, 0),
    ];
    let rules = vec![RuleNode {
        rule: Rule::Replace(ReplaceRule {
            find: "1".into(),
            replace_with: "X".into(),
            occurrence: renamer_core::rules::Occurrence::All,
            case_sensitive: false,
            whole_word: false,
            wildcards: false,
        }),
        enabled: true,
        comment: "替换".into(),
        scope: ApplyTo::Files, // 只对文件生效
    }];
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    let f = previews.iter().find(|p| p.id == 1).unwrap();
    let d = previews.iter().find(|p| p.id == 2).unwrap();
    assert_eq!(f.new_stem, "fileX", "new_stem 为纯 stem");
    assert_eq!(d.new_stem, "dir1", "文件夹不受作用域外规则影响");
}

#[test]
fn script_executor_runs_lua() {
    // 通过 trait 注入的假执行器验证 preview_entries 的脚本路径
    struct FakeScript;
    impl ScriptExecutor for FakeScript {
        fn run(&mut self, stem: &str, _source: &str, _trusted: bool) -> Result<String, String> {
            Ok(format!("{stem}_lua"))
        }
    }
    let mut fake = FakeScript;
    let mut ctx = EngineContext::default();
    ctx.script = Some(&mut fake);
    let entries = vec![make_entry("C:\\t\\abc.txt", false, 1, 0)];
    let rules = vec![RuleNode {
        rule: Rule::Script(renamer_core::rules::ScriptRule {
            source: "new_name = file_name".into(),
            trusted: false,
        }),
        enabled: true,
        comment: "脚本".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, diags) = preview_entries(&entries, &rules, &mut ctx);
    assert_eq!(previews[0].new_stem, "abc_lua");
    assert!(diags.is_empty());
}

#[test]
fn delete_rule_positions() {
    let mut ctx = EngineContext::default();
    let entries = vec![make_entry("C:\\t\\abcdefgh.txt", false, 1, 0)];
    let rules = vec![RuleNode {
        rule: Rule::Delete(DeleteRule {
            start: DeleteStart::At(2),
            end: DeleteEnd::Count(3),
            keep_delimiter: false,
            right_to_left: false,
        }),
        enabled: true,
        comment: "删除".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, _) = preview_entries(&entries, &rules, &mut ctx);
    // At(2) 起删 Count(3) 个字符：abcdefgh → ab + fgh
    assert_eq!(previews[0].new_stem, "abfgh");
}

#[test]
fn preview_and_validate_reports_bad_names() {
    let mut ctx = EngineContext::default();
    let entries = vec![make_entry("C:\\t\\ok.txt", false, 1, 0)];
    let rules = vec![RuleNode {
        rule: Rule::Replace(ReplaceRule {
            find: "ok".into(),
            replace_with: "CON".into(), // 保留名 → 校验错误
            occurrence: renamer_core::rules::Occurrence::All,
            case_sensitive: false,
            whole_word: false,
            wildcards: false,
        }),
        enabled: true,
        comment: "替换".into(),
        scope: ApplyTo::Both,
    }];
    let (previews, diags) = preview_and_validate(&entries, &rules, &mut ctx);
    assert_eq!(previews[0].new_stem, "CON");
    assert!(
        diags.iter().any(|d| d.severity == Severity::Error),
        "保留名应报错: {diags:?}"
    );
}
