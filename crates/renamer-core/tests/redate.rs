use renamer_core::rules::apply_reformat_date;

#[test]
fn reformat_ymd() {
    let out = apply_reformat_date("report_20250102", &[], "%Y-%m-%d");
    println!("OUT1: {out}");
    assert_eq!(out, "report_2025-01-02");
}