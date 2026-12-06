/* translit_tables.rs — 音译转换内置表（GUI 下拉选择，填入 TranslitRule.table）
 *
 * 表格式与 TranslitRule.table 一致：Vec<(from, to)>，按序替换
 */

/// 内置表：(下拉名, 说明, 表内容)
pub fn builtin_tables() -> Vec<(&'static str, &'static str, Vec<(String, String)>)> {
    vec![
        ("俄语→拉丁 (ISO 9)", "西里尔字母转拉丁", cyrillic_to_latin()),
        ("希腊→拉丁", "希腊字母转拉丁", greek_to_latin()),
        ("全角→半角", "全角 ASCII 与空格转半角", fullwidth_to_ascii()),
        ("URL Slug", "非字母数字转 '-'，便于 URL", slug_map()),
    ]
}

/// 按名称取表
pub fn table_by_name(name: &str) -> Option<Vec<(String, String)>> {
    builtin_tables()
        .into_iter()
        .find(|(n, _, _)| *n == name)
        .map(|(_, _, t)| t)
}

fn cyrillic_to_latin() -> Vec<(String, String)> {
    // ISO 9:1995 / GOST 7.79 常用映射（大写→大写拉丁，小写→小写拉丁）
    const PAIRS: [(&str, &str); 66] = [
        ("А", "A"), ("Б", "B"), ("В", "V"), ("Г", "G"), ("Д", "D"), ("Е", "E"),
        ("Ё", "Yo"), ("Ж", "Zh"), ("З", "Z"), ("И", "I"), ("Й", "J"), ("К", "K"),
        ("Л", "L"), ("М", "M"), ("Н", "N"), ("О", "O"), ("П", "P"), ("Р", "R"),
        ("С", "S"), ("Т", "T"), ("У", "U"), ("Ф", "F"), ("Х", "H"), ("Ц", "Cz"),
        ("Ч", "Ch"), ("Ш", "Sh"), ("Щ", "Shh"), ("Ъ", "\""), ("Ы", "Y"), ("Ь", "'"),
        ("Э", "E"), ("Ю", "Yu"), ("Я", "Ya"),
        ("а", "a"), ("б", "b"), ("в", "v"), ("г", "g"), ("д", "d"), ("е", "e"),
        ("ё", "yo"), ("ж", "zh"), ("з", "z"), ("и", "i"), ("й", "j"), ("к", "k"),
        ("л", "l"), ("м", "m"), ("н", "n"), ("о", "o"), ("п", "p"), ("р", "r"),
        ("с", "s"), ("т", "t"), ("у", "u"), ("ф", "f"), ("х", "h"), ("ц", "cz"),
        ("ч", "ch"), ("ш", "sh"), ("щ", "shh"), ("ъ", "\""), ("ы", "y"), ("ь", "'"),
        ("э", "e"), ("ю", "yu"), ("я", "ya"),
    ];
    PAIRS
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn greek_to_latin() -> Vec<(String, String)> {
    const PAIRS: [(&str, &str); 48] = [
        ("Α", "A"), ("Β", "V"), ("Γ", "G"), ("Δ", "D"), ("Ε", "E"), ("Ζ", "Z"),
        ("Η", "I"), ("Θ", "Th"), ("Ι", "I"), ("Κ", "K"), ("Λ", "L"), ("Μ", "M"),
        ("Ν", "N"), ("Ξ", "X"), ("Ο", "O"), ("Π", "P"), ("Ρ", "R"), ("Σ", "S"),
        ("Τ", "T"), ("Υ", "Y"), ("Φ", "F"), ("Χ", "Ch"), ("Ψ", "Ps"), ("Ω", "O"),
        ("α", "a"), ("β", "v"), ("γ", "g"), ("δ", "d"), ("ε", "e"), ("ζ", "z"),
        ("η", "i"), ("θ", "th"), ("ι", "i"), ("κ", "k"), ("λ", "l"), ("μ", "m"),
        ("ν", "n"), ("ξ", "x"), ("ο", "o"), ("π", "p"), ("ρ", "r"), ("σ", "s"),
        ("ς", "s"), ("τ", "t"), ("υ", "y"), ("φ", "f"), ("χ", "ch"), ("ψ", "ps"),
    ];
    PAIRS
        .iter()
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

fn fullwidth_to_ascii() -> Vec<(String, String)> {
    // FF01..FF5E → 0021..005E，全角空格 3000 → 0020
    let mut t: Vec<(String, String)> = (0xFF01u32..=0xFF5Eu32)
        .filter_map(|cp| {
            let src = char::from_u32(cp)?;
            let dst = char::from_u32(cp - 0xFEE0)?;
            Some((src.to_string(), dst.to_string()))
        })
        .collect();
    t.push(('\u{3000}'.to_string(), ' '.to_string()));
    t
}

fn slug_map() -> Vec<(String, String)> {
    // 常见空白与分隔符 → '-'
    const CHARS: [&str; 8] = [" ", "\t", "　", "，", "。", "、", "：", "；"];
    CHARS
        .iter()
        .map(|c| (c.to_string(), "-".to_string()))
        .collect()
}
