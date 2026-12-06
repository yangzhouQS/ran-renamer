use renamer_core::rules::*;

/// 中文 stem + 非字符边界 At(pos) 不应 panic（修复前 8 处字节切片会崩溃）
#[test]
fn insert_at_multibyte_no_panic() {
    let stem = "中文文件名测试";
    for pos in 0..=10 {
        let r = InsertRule {
            text: "X".into(),
            position: InsertPosition::At(pos),
            right_to_left: false,
        };
        let _ = apply_insert(stem, &r); // 任何 pos 都不应 panic
    }
}

#[test]
fn delete_at_multibyte_no_panic() {
    let stem = "中文文件名测试";
    let total = stem.chars().count();
    for s in 0..=8 {
        for c in 0..=8 {
            let r = DeleteRule {
                start: DeleteStart::At(s),
                end: DeleteEnd::Count(c),
                keep_delimiter: false,
                right_to_left: false,
            };
            let out = apply_delete(stem, &r);
            // 字符语义：删 [s, s+c) 区间字符（区间为空则原样）
            let del = c.min(total.saturating_sub(s));
            assert_eq!(out.chars().count(), total - del, "s={s} c={c} out={out}");
        }
    }
}

#[test]
fn serialize_at_multibyte_no_panic() {
    let stem = "片名";
    let r = SerializeRule {
        position: SerializePosition::At(1),
        start: 1, step: 1, repeat: 1,
        reset_every: None, reset_on_folder_change: false,
        pad_to: Some(2), number_system: NumberSystem::Decimal,
    };
    let out = apply_serialize(stem, 5, &r);
    // At(1) 在第 1 个字符后插入 "05"
    assert_eq!(out, "片05名");
}

#[test]
fn user_input_at_multibyte_no_panic() {
    let stem = "音乐文件";
    let r = UserInputRule {
        source: UserInputSource::FromFile(String::new()),
        position: SerializePosition::At(2),
    };
    let out = apply_user_input(stem, "AB", &r.position);
    assert_eq!(out.chars().count(), stem.chars().count() + 2);
    assert_eq!(out, "音乐AB文件");
}