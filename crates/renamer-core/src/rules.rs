/* rules.rs — 17 种规则的参数定义与纯函数实现
 *
 * 所有 apply_* 函数都只变换 stem（不含扩展名），返回新 stem。
 * 路径变化由 ADR-8 的两阶段预览统一处理。
 */

use serde::{Deserialize, Serialize};

// =====================================================================
// 规则枚举
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum Rule {
    Insert(InsertRule),
    Delete(DeleteRule),
    Remove(RemoveRule),
    Replace(ReplaceRule),
    Regex(RegexRule),
    Strip(StripRule),
    Case(CaseRule),
    CleanUp(CleanUpRule),
    Padding(PaddingRule),
    Serialize(SerializeRule),
    Randomize(RandomizeRule),
    Rearrange(RearrangeRule),
    Extension(ExtensionRule),
    Translit(TranslitRule),
    ReformatDate(ReformatDateRule),
    UserInput(UserInputRule),
    Script(ScriptRule),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SerializePosition {
    Prefix,
    Suffix,
    At(usize),
    ReplaceName,
}

// =====================================================================
// Insert
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum InsertPosition {
    Prefix,
    Suffix,
    At(usize),
    After(String),
    Before(String),
    ReplaceName,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InsertRule {
    pub text: String,
    pub position: InsertPosition,
    pub right_to_left: bool,
}

/// 字符位置安全切割：pos 为**字符索引**（非字节），越界收敛到边界。
/// 避免多字节字符（中文文件名）上按字节切片导致 panic。
pub(crate) fn split_at_char(stem: &str, pos: usize) -> (&str, &str) {
    let mut idx = 0usize;
    for (b, _) in stem.char_indices() {
        if idx == pos {
            return stem.split_at(b);
        }
        idx += 1;
    }
    (stem, "")
}

/// 字符索引转字节偏移（越界返回 stem.len()）
pub(crate) fn char_to_byte(stem: &str, pos: usize) -> usize {
    let mut idx = 0usize;
    for (b, _) in stem.char_indices() {
        if idx == pos {
            return b;
        }
        idx += 1;
    }
    stem.len()
}

pub fn apply_insert(stem: &str, r: &InsertRule) -> String {
    match &r.position {
        InsertPosition::Prefix => format!("{}{stem}", r.text),
        InsertPosition::Suffix => format!("{stem}{}", r.text),
        InsertPosition::At(pos) => {
            let (a, b) = split_at_char(stem, *pos);
            format!("{a}{}{b}", r.text)
        }
        InsertPosition::After(anchor) => insert_around(stem, anchor, &r.text, true),
        InsertPosition::Before(anchor) => insert_around(stem, anchor, &r.text, false),
        InsertPosition::ReplaceName => r.text.clone(),
    }
}

fn insert_around(stem: &str, anchor: &str, text: &str, after: bool) -> String {
    match stem.find(anchor) {
        Some(i) => {
            let split = i + anchor.len();
            if after {
                format!("{}{}{}", &stem[..split], text, &stem[split..])
            } else {
                format!("{}{}{}", &stem[..i], text, &stem[i..])
            }
        }
        None => stem.to_string(),
    }
}

// =====================================================================
// Delete
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeleteEnd {
    ToEnd,
    At(usize),
    Count(usize),
    AtDelimiter(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeleteStart {
    At(usize),
    AtDelimiter(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeleteRule {
    pub start: DeleteStart,
    pub end: DeleteEnd,
    pub keep_delimiter: bool,
    pub right_to_left: bool,
}

pub fn apply_delete(stem: &str, r: &DeleteRule) -> String {
    use DeleteEnd as DE;
    use DeleteStart as DS;
    let char_total = stem.chars().count();
    // 统一按字符索引计算（多字节安全），再转字节偏移
    let pos_of = |i: usize| char_to_byte(stem, i.min(char_total));
    let (start, end) = match (&r.start, &r.end) {
        (DS::At(s), DE::ToEnd) => (pos_of(*s), stem.len()),
        (DS::At(s), DE::At(n)) => (pos_of(*s), pos_of(s.saturating_add(*n))),
        (DS::At(s), DE::Count(c)) => (pos_of(*s), pos_of(s.saturating_add(*c))),
        (DS::AtDelimiter(d), DE::ToEnd) => match stem.find(d.as_str()) {
            Some(i) => (i, stem.len()),
            None => (0, 0),
        },
        (DS::AtDelimiter(d), DE::At(n)) => match stem.find(d.as_str()) {
            // 分隔符找到的字节位置本身安全；n 按字符数换算
            Some(i) => {
                let bi = char_to_byte(stem, (stem[..i].chars().count()).saturating_add(*n));
                (i, bi)
            }
            None => (0, 0),
        },
        (DS::AtDelimiter(d), DE::Count(c)) => match stem.find(d.as_str()) {
            Some(i) => {
                let bi = char_to_byte(stem, (stem[..i].chars().count()).saturating_add(*c));
                (i, bi)
            }
            None => (0, 0),
        },
        _ => (0, 0), // fallback for any uncovered combination
    };
    if start >= end {
        return stem.to_string();
    }
    format!("{}{}", &stem[..start], &stem[end.min(stem.len())..])
}

// =====================================================================
// Remove / Replace
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Occurrence {
    All,
    First,
    Last,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoveRule {
    pub text: String,
    pub occurrence: Occurrence,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub wildcards: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReplaceRule {
    pub find: String,
    pub replace_with: String,
    pub occurrence: Occurrence,
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub wildcards: bool,
}

fn case_fold(s: &str, cs: bool) -> String {
    if cs { s.to_string() } else { s.to_lowercase() }
}

/// 大小写不敏感的全局替换
pub fn replace_ci(hay: &str, find: &str, replace: &str) -> String {
    if find.is_empty() {
        return hay.to_string();
    }
    let lower_hay = hay.to_lowercase();
    let lower_find = find.to_lowercase();
    let mut result = String::with_capacity(hay.len());
    let mut last_end = 0usize;
    let mut search = 0usize;
    while let Some(rel) = lower_hay[search..].find(&lower_find) {
        let abs = search + rel;
        result.push_str(&hay[last_end..abs]);
        result.push_str(replace);
        last_end = abs + find.len();
        search = last_end;
    }
    result.push_str(&hay[last_end..]);
    result
}

/// 大小写不敏感的删除
pub fn remove_ci(hay: &str, find: &str) -> String {
    replace_ci(hay, find, "")
}

/// 是否全字匹配
fn is_whole_word_at(hay: &str, start: usize, len: usize) -> bool {
    let before_ok = start == 0
        || !hay[..start]
            .chars()
            .next_back()
            .map_or(false, |c| c.is_alphanumeric());
    let after = start + len;
    let after_ok = after >= hay.len()
        || !hay[after..]
            .chars()
            .next()
            .map_or(false, |c| c.is_alphanumeric());
    before_ok && after_ok
}

pub fn apply_remove(stem: &str, r: &RemoveRule) -> String {
    let hay = case_fold(stem, !r.case_sensitive);
    let find = case_fold(&r.text, !r.case_sensitive);
    if find.is_empty() {
        return stem.to_string();
    }
    match r.occurrence {
        Occurrence::All => {
            if r.whole_word {
                remove_all_whole_word(&hay, &find, stem)
            } else {
                remove_ci(&hay, &find)
            }
        }
        Occurrence::First => match hay.find(&find) {
            Some(i) => format!("{}{}", &hay[..i], &hay[i + find.len()..]),
            None => stem.to_string(),
        },
        Occurrence::Last => match hay.rfind(&find) {
            Some(i) => format!("{}{}", &hay[..i], &hay[i + find.len()..]),
            None => stem.to_string(),
        },
    }
}

fn remove_all_whole_word(hay: &str, word: &str, original: &str) -> String {
    let lower = hay.to_lowercase();
    let word_lower = word.to_lowercase();
    let mut result = String::with_capacity(hay.len());
    let mut lower_offset = 0usize;
    let mut orig_offset = 0usize;
    while let Some(rel) = lower[lower_offset..].find(&word_lower) {
        let abs_lower = lower_offset + rel;
        let abs_orig = orig_offset + rel;
        let before_ok = abs_orig == 0
            || !original[..abs_orig]
                .chars()
                .next_back()
                .map_or(false, |c| c.is_alphanumeric());
        let word_char_count = word.chars().count();
        let after_start = original[abs_orig..]
            .chars()
            .take(word.chars().count())
            .map(|c| c.len_utf8())
            .sum::<usize>()
            + abs_orig;
        let after_ok = after_start >= original.len()
            || !original[after_start..]
                .chars()
                .next()
                .map_or(false, |c| c.is_alphanumeric());
        if before_ok && after_ok {
            result.push_str(&original[orig_offset..abs_orig]);
            orig_offset = after_start;
            lower_offset = abs_lower + word_lower.len();
        } else {
            let skip_lower = abs_lower + word_lower.len();
            let skip_orig = abs_orig + word_lower.len();
            result.push_str(&original[orig_offset..skip_orig]);
            lower_offset = skip_lower;
            orig_offset = skip_orig;
        }
    }
    result.push_str(&original[orig_offset..]);
    result
}

pub fn apply_replace(stem: &str, r: &ReplaceRule) -> String {
    let hay = case_fold(stem, !r.case_sensitive);
    let find = case_fold(&r.find, !r.case_sensitive);
    if find.is_empty() {
        return stem.to_string();
    }
    let replace_one = |hay: &str, from_end: bool| -> String {
        match if from_end { hay.rfind(&r.find) } else { hay.find(&r.find) } {
            Some(i) => format!("{}{}{}", &hay[..i], r.replace_with, &hay[i + r.find.len()..]),
            None => hay.to_string(),
        }
    };
    match r.occurrence {
        Occurrence::All => {
            if r.case_sensitive {
                stem.replace(&r.find, &r.replace_with)
            } else {
                replace_ci(stem, &r.find, &r.replace_with)
            }
        }
        Occurrence::First => replace_one(&hay, false),
        Occurrence::Last => replace_one(&hay, true),
    }
}

/// 简化通配符匹配：? 匹配单字符，* 匹配任意
pub fn wildcard_match(hay: &str, pattern: &str, case_sensitive: bool) -> bool {
    let h = case_fold(hay, !case_sensitive);
    let p = case_fold(pattern, !case_sensitive);
    fn m(h: &[char], p: &[char]) -> bool {
        match (p.first(), h.first()) {
            (None, None) => true,
            (Some('*'), _) => {
                for skip in 0..=h.len() {
                    if m(&h[skip..], &p[1..]) {
                        return true;
                    }
                }
                false
            }
            (Some('?'), Some(_)) => m(&h[1..], &p[1..]),
            (Some(pc), Some(hc)) if pc == hc => m(&h[1..], &p[1..]),
            _ => false,
        }
    }
    let hc: Vec<char> = h.chars().collect();
    let pc: Vec<char> = p.chars().collect();
    m(&hc, &pc)
}

pub fn apply_wildcard_remove(stem: &str, pattern: &str, case_sensitive: bool) -> String {
    if wildcard_match(stem, pattern, case_sensitive) {
        String::new()
    } else {
        stem.to_string()
    }
}

pub fn apply_wildcard_replace(stem: &str, pattern: &str, replace: &str, case_sensitive: bool) -> String {
    if wildcard_match(stem, pattern, case_sensitive) {
        replace.to_string()
    } else {
        stem.to_string()
    }
}

// =====================================================================
// Regex
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RegexRule {
    pub pattern: String,
    pub replacement: String,
    pub case_sensitive: bool,
}

// =====================================================================
// Strip
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum StripWhere {
    Anywhere,
    Leading,
    Trailing,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StripRule {
    pub r#where: StripWhere,
    pub letters: bool,
    pub digits: bool,
    pub symbols: bool,
    pub brackets: bool,
    pub custom: String,
    pub invert: bool,
    pub case_sensitive: bool,
}

pub fn apply_strip(stem: &str, r: &StripRule) -> String {
    let should_strip = |c: char| -> bool {
        let mut keep = false;
        if r.letters {
            keep |= c.is_ascii_alphabetic();
        }
        if r.digits {
            keep |= c.is_ascii_digit();
        }
        if r.symbols {
            keep |= !c.is_alphanumeric();
        }
        if r.brackets {
            keep |= "(){}[]".contains(c);
        }
        if !r.custom.is_empty() {
            keep |= r.custom.contains(c);
        }
        if r.invert {
            !keep
        } else {
            keep
        }
    };
    match r.r#where {
        StripWhere::Anywhere => stem.chars().filter(|c| !should_strip(*c)).collect(),
        StripWhere::Leading => stem.trim_start_matches(should_strip).to_string(),
        StripWhere::Trailing => stem.trim_end_matches(should_strip).to_string(),
    }
}

// =====================================================================
// Case
// =====================================================================

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum CaseMode {
    Lower,
    Upper,
    TitleCase,
    SentenceCase,
    FirstLetterUpperRest,
    Invert,
    NoChange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaseRule {
    pub mode: CaseMode,
    pub force_fragments: Vec<String>,
    pub ext_lower: bool,
    pub ext_upper: bool,
}

pub fn apply_case(stem: &str, r: &CaseRule) -> String {
    let mut s = stem.to_string();
    match r.mode {
        CaseMode::Lower => s = s.to_lowercase(),
        CaseMode::Upper => s = s.to_uppercase(),
        CaseMode::TitleCase => s = title_case(&s),
        CaseMode::SentenceCase => s = sentence_case(&s),
        CaseMode::FirstLetterUpperRest => {
            let mut chars = s.chars();
            if let Some(first) = chars.next() {
                s = first.to_uppercase().collect::<String>() + &chars.as_str().to_lowercase();
            }
        }
        CaseMode::Invert => {
            s = s
                .chars()
                .map(|c| {
                    if c.is_uppercase() {
                        c.to_lowercase().next().unwrap_or(c)
                    } else {
                        c.to_uppercase().next().unwrap_or(c)
                    }
                })
                .collect();
        }
        CaseMode::NoChange => {}
    }
    for frag in &r.force_fragments {
        s = s.replace(frag, &frag.to_lowercase());
    }
    s
}

fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut upper_next = true;
    for c in s.chars() {
        if c.is_whitespace() || "-_.".contains(c) {
            upper_next = true;
            out.push(c);
        } else if upper_next {
            out.extend(c.to_uppercase());
            upper_next = false;
        } else {
            out.push(c);
        }
    }
    out
}

fn sentence_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut upper_next = true;
    for c in s.chars() {
        if ".!?".contains(c) {
            upper_next = true;
            out.push(c);
        } else if upper_next && c.is_alphabetic() {
            out.extend(c.to_uppercase());
            upper_next = false;
        } else {
            out.push(c);
        }
    }
    out
}

// =====================================================================
// CleanUp
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CleanUpRule {
    pub fix_spaces: bool,
    pub replace_chars: Vec<char>,
    pub ignore_digit_sequences: bool,
    pub strip_brackets_paren: bool,
    pub strip_brackets_square: bool,
    pub strip_brackets_curly: bool,
    pub insert_space_before_upper: bool,
    pub normalize_spaces: bool,
    pub sharepoint: bool,
}

pub fn apply_clean_up(stem: &str, r: &CleanUpRule) -> String {
    let mut s = stem.to_string();
    if r.fix_spaces {
        while s.contains("  ") {
            s = s.replace("  ", " ");
        }
        s = s.trim().to_string();
    }
    for c in &r.replace_chars {
        if *c == '.' && r.ignore_digit_sequences {
            let chars: Vec<char> = s.chars().collect();
            let mut new_s = String::with_capacity(s.len());
            for (i, sc) in chars.iter().enumerate() {
                if *sc == *c
                    && i > 0
                    && i + 1 < chars.len()
                    && chars[i - 1].is_ascii_digit()
                    && chars[i + 1].is_ascii_digit()
                {
                    new_s.push(*sc);
                } else {
                    new_s.push(' ');
                }
            }
            s = new_s;
        } else {
            let replace_str = c.to_string();
            s = s.replace(&replace_str, " ");
        }
        while s.contains("  ") {
            s = s.replace("  ", " ");
        }
        s = s.trim().to_string();
    }
    if r.strip_brackets_paren {
        s = strip_bracket_content(&s, '(', ')');
    }
    if r.strip_brackets_square {
        s = strip_bracket_content(&s, '[', ']');
    }
    if r.strip_brackets_curly {
        s = strip_bracket_content(&s, '{', '}');
    }
    if r.insert_space_before_upper {
        let chars: Vec<char> = s.chars().collect();
        let mut result = String::with_capacity(s.len() * 2);
        for (i, c) in chars.iter().enumerate() {
            if i > 0 && c.is_uppercase() && chars[i - 1].is_lowercase() {
                result.push(' ');
            }
            result.push(*c);
        }
        s = result;
    }
    if r.normalize_spaces {
        s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    }
    if r.sharepoint {
        for bad in "\"*:<>?/\\|#%".chars() {
            s = s.replace(bad, "");
        }
        s = s.trim().to_string();
    }
    s
}

fn strip_bracket_content(s: &str, open: char, close: char) -> String {
    let mut result = String::with_capacity(s.len());
    let mut depth: i32 = 0;
    for c in s.chars() {
        if c == open {
            depth += 1;
        } else if c == close {
            depth = depth.saturating_sub(1);
        } else if depth == 0 {
            result.push(c);
        }
    }
    result
}

// =====================================================================
// Padding
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaddingRule {
    pub pad_length: usize,
    pub pad_char: char,
    pub remove_padding: bool,
    pub left: bool,
}

pub fn apply_padding(stem: &str, r: &PaddingRule) -> String {
    if r.remove_padding {
        let trimmed = stem.trim_start_matches('0');
        if trimmed.is_empty() {
            return "0".to_string();
        }
        return trimmed.to_string();
    }
    let len = r.pad_length;
    if stem.len() >= len {
        return stem.to_string();
    }
    let pad = len - stem.len();
    let pad_str = r.pad_char.to_string().repeat(pad);
    if r.left {
        format!("{pad_str}{stem}")
    } else {
        format!("{stem}{pad_str}")
    }
}

// =====================================================================
// Serialize
// =====================================================================


#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum NumberSystem {
    Decimal,
    Alphabetic,
    Roman,
    Chinese,
    Custom(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SerializeRule {
    pub position: SerializePosition,
    pub start: i64,
    pub step: i64,
    pub repeat: u32,
    pub reset_every: Option<u32>,
    pub reset_on_folder_change: bool,
    pub pad_to: Option<usize>,
    pub number_system: NumberSystem,
}

pub fn number_to_system(n: i64, system: &NumberSystem) -> String {
    match system {
        NumberSystem::Decimal => n.to_string(),
        NumberSystem::Alphabetic => to_alphabetic(n),
        NumberSystem::Roman => to_roman(n),
        NumberSystem::Chinese => to_chinese_num(n),
        NumberSystem::Custom(chars) => to_custom_base(n, chars),
    }
}

fn to_alphabetic(mut n: i64) -> String {
    let mut result = Vec::new();
    while n > 0 {
        let r = ((n - 1) % 26) as u8;
        result.push((b'A' + r) as char);
        n = (n - 1) / 26;
    }
    if result.is_empty() {
        result.push('A');
    }
    result.into_iter().rev().collect()
}

fn to_roman(mut n: i64) -> String {
    const V: [(i64, &str); 13] = [
        (1000, "M"), (900, "CM"), (500, "D"), (400, "CD"), (100, "C"),
        (90, "XC"), (50, "L"), (40, "XL"), (10, "X"), (9, "IX"),
        (5, "V"), (4, "IV"), (1, "I"),
    ];
    let mut r = String::new();
    for (v, s) in &V {
        while n >= *v {
            r.push_str(s);
            n -= v;
        }
    }
    r
}

fn to_chinese_num(mut n: i64) -> String {
    const D: [&str; 10] = ["零", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    if n == 0 {
        return "零".into();
    }
    let mut r = String::new();
    let mut has_tens = false;
    if n >= 10 {
        let t = n / 10;
        if t > 1 {
            r.push_str(D[t as usize]);
        }
        r.push_str("十");
        has_tens = true;
        n %= 10;
    }
    if n > 0 || !has_tens {
        r.push_str(D[n as usize]);
    }
    r
}

fn to_custom_base(mut n: i64, chars: &str) -> String {
    let base = chars.chars().count() as i64;
    if base == 0 {
        return n.to_string();
    }
    let cs: Vec<char> = chars.chars().collect();
    let mut r = Vec::new();
    while n > 0 {
        r.push(cs[(n % base) as usize]);
        n /= base;
    }
    r.into_iter().rev().collect()
}

pub fn apply_serialize(stem: &str, counter: i64, r: &SerializeRule) -> String {
    let num = number_to_system(counter, &r.number_system);
    // 补零：format 的 {:0width$} 对 String 是空格右对齐（"5 "），必须手动补 '0'
    let num = if let Some(pad) = r.pad_to {
        if num.len() < pad {
            format!("{}{num}", "0".repeat(pad - num.len()))
        } else {
            num
        }
    } else {
        num
    };
    match &r.position {
        SerializePosition::Prefix => format!("{num}{stem}"),
        SerializePosition::Suffix => format!("{stem}{num}"),
        SerializePosition::At(pos) => {
            let (a, b) = split_at_char(stem, *pos);
            format!("{a}{num}{b}")
        }
        SerializePosition::ReplaceName => num,
    }
}

// =====================================================================
// Randomize
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RandomizeRule {
    pub use_digits: bool,
    pub use_letters: bool,
    pub custom_chars: String,
    pub length: usize,
    pub position: SerializePosition,
    pub unique: bool,
}

pub fn apply_randomize(stem: &str, r: &RandomizeRule, rng: &mut dyn FnMut(usize) -> usize) -> String {
    let charset: Vec<char> = {
        let mut cs = Vec::new();
        if r.use_digits {
            cs.extend('0'..='9');
        }
        if r.use_letters {
            cs.extend('a'..='z');
            cs.extend('A'..='Z');
        }
        if !r.custom_chars.is_empty() {
            cs.extend(r.custom_chars.chars());
        }
        cs
    };
    if charset.is_empty() {
        return stem.to_string();
    }
    let seq: String = (0..r.length)
        .map(|_| charset[rng(charset.len())])
        .collect();
    match &r.position {
        SerializePosition::Prefix => format!("{seq}{stem}"),
        SerializePosition::Suffix => format!("{stem}{seq}"),
        SerializePosition::At(pos) => {
            let (a, b) = split_at_char(stem, *pos);
            format!("{a}{seq}{b}")
        }
        SerializePosition::ReplaceName => seq,
    }
}

// =====================================================================
// Rearrange
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RearrangeRule {
    pub split_by: char,
    pub template: String,
    pub right_to_left: bool,
}

pub fn apply_rearrange(stem: &str, r: &RearrangeRule) -> String {
    let parts: Vec<&str> = stem.split(r.split_by).collect();
    let n = parts.len();
    let mut result = r.template.clone();
    for i in (1..=n).rev() {
        let tag = format!("${i}");
        let val = parts.get(i.wrapping_sub(1)).copied().unwrap_or("");
        result = result.replace(&tag, val);
    }
    for i in 1..=n {
        let tag = format!("$-{i}");
        if let Some(idx) = n.checked_sub(i) {
            result = result.replace(&tag, parts[idx]);
        }
    }
    result.replace("$0", stem)
}

// =====================================================================
// Extension
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExtensionRule {
    pub new_ext: String,
    pub append: bool,
    pub detect_binary_sign: bool,
}

pub fn apply_extension(stem: &str, r: &ExtensionRule) -> String {
    if r.detect_binary_sign {
        return stem.to_string();
    }
    if r.new_ext.is_empty() {
        return stem.to_string();
    }
    let clean = r.new_ext.trim_start_matches('.');
    if r.append {
        format!("{stem}.{clean}")
    } else {
        stem.to_string()
    }
}

// =====================================================================
// Translit
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TranslitRule {
    pub table_name: String,
    pub table: Vec<(String, String)>,
    pub reverse: bool,
    pub auto_case: bool,
}

pub fn apply_translit(stem: &str, table: &[(String, String)], reverse: bool) -> String {
    let pairs: Vec<(&str, &str)> = table
        .iter()
        .map(|(f, t)| {
            if reverse {
                (t.as_str(), f.as_str())
            } else {
                (f.as_str(), t.as_str())
            }
        })
        .collect();
    let mut sorted: Vec<&(&str, &str)> = pairs.iter().collect();
    sorted.sort_by_key(|(from, _)| std::cmp::Reverse(from.len()));
    let mut result = stem.to_string();
    for (from, to) in sorted {
        result = result.replace(from, to);
    }
    result
}

// =====================================================================
// ReformatDate
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReformatDateRule {
    pub find_formats: Vec<String>,
    pub to_format: String,
    pub whole_word: bool,
}

pub fn apply_reformat_date(stem: &str, find_formats: &[String], to_format: &str) -> String {
    // 在 stem 中定位日期子串并重排：紧凑数字串手动切片（chrono 的 %Y 贪婪），
    // 带分隔符的交给 chrono
    let formats: Vec<String> = if find_formats.is_empty() {
        ["%Y-%m-%d", "%Y_%m_%d", "%Y.%m.%d", "%Y/%m/%d %H%M%S"]
            .iter()
            .map(|s| s.to_string())
            .collect()
    } else {
        find_formats.to_vec()
    };
    let try_parse = |s: &str| -> Option<chrono::NaiveDateTime> {
        // 紧凑数字串手动切片：chrono 的 %Y 贪婪吞掉全部数字，"%Y%m%d" 解析不了 "20250102"
        if s.len() == 8 && s.chars().all(|c| c.is_ascii_digit()) {
            let y: i32 = s[0..4].parse().ok()?;
            let m: u32 = s[4..6].parse().ok()?;
            let d: u32 = s[6..8].parse().ok()?;
            return chrono::NaiveDate::from_ymd_opt(y, m, d)?.and_hms_opt(0, 0, 0);
        }
        if s.len() == 14 && s.chars().all(|c| c.is_ascii_digit()) {
            let y: i32 = s[0..4].parse().ok()?;
            let mo: u32 = s[4..6].parse().ok()?;
            let da: u32 = s[6..8].parse().ok()?;
            let h: u32 = s[8..10].parse().ok()?;
            let mi: u32 = s[10..12].parse().ok()?;
            let se: u32 = s[12..14].parse().ok()?;
            return chrono::NaiveDate::from_ymd_opt(y, mo, da)?.and_hms_opt(h, mi, se);
        }
        for f in &formats {
            if let Ok(dt) = chrono::NaiveDateTime::parse_from_str(s, f) {
                return Some(dt);
            }
            if let Ok(d) = chrono::NaiveDate::parse_from_str(s, f) {
                return d.and_hms_opt(0, 0, 0);
            }
        }
        None
    };
    // 整串
    if let Some(dt) = try_parse(stem) {
        return dt.format(to_format).to_string();
    }
    // 滑窗找最长全数字段（4..=14 位）
    let chars: Vec<char> = stem.chars().collect();
    let mut best: Option<(usize, usize, chrono::NaiveDateTime)> = None;
    for start in 0..chars.len() {
        for len in (4..=14).rev() {
            if start + len > chars.len() {
                continue;
            }
            let seg: String = chars[start..start + len].iter().collect();
            if !seg.chars().all(|c| c.is_ascii_digit()) {
                continue;
            }
            if let Some(dt) = try_parse(&seg) {
                let better = best
                    .map(|(s2, l2, _)| len > l2 || (len == l2 && start < s2))
                    .unwrap_or(true);
                if better {
                    best = Some((start, len, dt));
                }
            }
        }
    }
    match best {
        Some((start, len, dt)) => {
            let head: String = chars[..start].iter().collect();
            let tail: String = chars[start + len..].iter().collect();
            format!("{head}{}{tail}", dt.format(to_format))
        }
        None => stem.to_string(),
    }
}

// =====================================================================
// UserInput
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum UserInputSource {
    FromFile(String),
    FromClipboard,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInputRule {
    pub source: UserInputSource,
    pub position: SerializePosition,
}

pub fn apply_user_input(stem: &str, new_name: &str, position: &SerializePosition) -> String {
    match &position {
        SerializePosition::Prefix => format!("{new_name}{stem}"),
        SerializePosition::Suffix => format!("{stem}{new_name}"),
        SerializePosition::At(pos) => {
            let (a, b) = split_at_char(stem, *pos);
            format!("{a}{new_name}{b}")
        }
        SerializePosition::ReplaceName => new_name.to_string(),
    }
}

// =====================================================================
// Script
// =====================================================================

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScriptRule {
    pub source: String,
    pub trusted: bool,
}

// =====================================================================
// Extension (apply)
// =====================================================================

pub fn apply_extension_rule(stem: &str, ext: &str, r: &ExtensionRule) -> String {
    if r.detect_binary_sign {
        return stem.to_string();
    }
    if r.new_ext.is_empty() {
        return stem.to_string();
    }
    let clean = r.new_ext.trim_start_matches('.');
    if r.append {
        format!("{stem}.{clean}")
    } else {
        stem.to_string()
    }
}
