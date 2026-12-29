use jira::commands::shared::printable;
use jira::safe_name::safe_file_name;

#[test]
fn keeps_a_normal_file_name() {
    assert_eq!(
        safe_file_name("10", "crash-log_v2.txt"),
        "10_crash-log_v2.txt"
    );
}

#[test]
fn strips_directory_traversal() {
    assert_eq!(
        safe_file_name("10", "../../.ssh/authorized_keys"),
        "10_authorized_keys"
    );
    assert_eq!(safe_file_name("10", "..\\..\\evil.bat"), "10_evil.bat");
}

#[test]
fn removes_leading_dots_and_unsafe_characters() {
    assert_eq!(safe_file_name("10", ".bashrc"), "10_bashrc");
    assert_eq!(
        safe_file_name("10", "ảnh lỗi $(rm).png"),
        "10__nh_l_i___rm_.png"
    );
}

#[test]
fn replaces_each_utf16_unit_like_node() {
    assert_eq!(safe_file_name("10", "😀.png"), "10___.png");
}

#[test]
fn falls_back_when_nothing_is_left() {
    assert_eq!(safe_file_name("10", "..."), "10_attachment");
    assert_eq!(safe_file_name("10", ""), "10_attachment");
    assert_eq!(safe_file_name("10", "dir/"), "10_attachment");
}

#[test]
fn caps_the_length_and_keeps_the_extension() {
    let name = safe_file_name("10", &format!("{}.mp4", "a".repeat(500)));
    assert_eq!(name.len(), 3 + 120);
    assert!(name.ends_with(".mp4"));
}

#[test]
fn the_length_cap_applies_after_leading_dots_are_removed() {
    let name = safe_file_name("10", &format!("{}{}", "a".repeat(119), "..b"));
    assert_eq!(name, format!("10_{}..b", "a".repeat(117)));
}

#[test]
fn printable_neutralises_terminal_escape_sequences() {
    assert_eq!(printable("a\u{1b}[31mb\n"), "a?[31mb?");
    assert_eq!(printable("a\u{9b}b\u{7f}"), "a?b?");
}
