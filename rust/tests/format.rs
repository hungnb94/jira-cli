use jira::format::{format_size, js_number};

#[test]
fn format_size_shows_sizes_under_1_kb_in_bytes() {
    assert_eq!(format_size(0.0), "0 B");
    assert_eq!(format_size(1023.0), "1023 B");
    assert_eq!(format_size(-0.0), "0 B");
    assert_eq!(format_size(-5.0), "-5 B");
    assert_eq!(format_size(0.5), "0.5 B");
}

#[test]
fn format_size_shows_sizes_under_1_mb_in_kb_with_one_decimal() {
    assert_eq!(format_size(1024.0), "1.0 KB");
    assert_eq!(format_size(1536.0), "1.5 KB");
    assert_eq!(format_size(1048524.0), "1023.9 KB");
}

#[test]
fn format_size_rounds_exact_halves_up_like_to_fixed() {
    assert_eq!(format_size(1280.0), "1.3 KB");
    assert_eq!(format_size(1024.0 * 2.75), "2.8 KB");
}

#[test]
fn format_size_shows_larger_sizes_in_mb_with_one_decimal() {
    assert_eq!(format_size(1024.0 * 1024.0), "1.0 MB");
    assert_eq!(format_size(5.25 * 1024.0 * 1024.0), "5.3 MB");
    assert_eq!(format_size(3.0 * 1024.0 * 1024.0 * 1024.0), "3072.0 MB");
}

#[test]
fn format_size_switches_to_mb_when_the_kb_value_would_round_up_to_1024() {
    assert_eq!(format_size(1048525.0), "1.0 MB");
    assert_eq!(format_size(1024.0 * 1024.0 - 1.0), "1.0 MB");
}

#[test]
fn format_size_shows_a_question_mark_for_a_size_that_is_not_finite() {
    assert_eq!(format_size(f64::NAN), "?");
    assert_eq!(format_size(f64::INFINITY), "?");
}

#[test]
fn format_size_prints_huge_values_like_number_to_string() {
    assert_eq!(format_size(1e30), "9.5367431640625e+23 MB");
    assert_eq!(format_size(1e25), "9536743164062500864.0 MB");
    assert_eq!(format_size(1e40), "9.5367431640625e+33 MB");
}

#[test]
fn js_number_follows_the_number_function() {
    let cases: &[(&str, f64)] = &[
        ("", 0.0),
        ("   ", 0.0),
        ("5", 5.0),
        (" 1.5\n", 1.5),
        ("\u{a0}2\u{feff}", 2.0),
        ("1e3", 1000.0),
        ("1E-1", 0.1),
        (".5", 0.5),
        ("5.", 5.0),
        ("+7", 7.0),
        ("-2", -2.0),
        ("0x10", 16.0),
        ("0XfF", 255.0),
        ("0o17", 15.0),
        ("0b101", 5.0),
        ("Infinity", f64::INFINITY),
        ("-Infinity", f64::NEG_INFINITY),
        ("007", 7.0),
    ];
    for (text, expected) in cases {
        assert_eq!(js_number(text), *expected, "{text:?}");
    }
}

#[test]
fn js_number_is_nan_for_what_number_rejects() {
    for text in [
        "abc", "1MB", "inf", "infinity", "NaN", "nan", "-0x10", "0x", "1e", ".", "+", "1_000",
        "1 2", "\u{85}1", "e5", "0x1.5", "--1",
    ] {
        assert!(js_number(text).is_nan(), "{text:?}");
    }
}
