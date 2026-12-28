pub const TARGETS: [&str; 5] = [
    "aarch64-apple-darwin",
    "x86_64-apple-darwin",
    "x86_64-unknown-linux-musl",
    "aarch64-unknown-linux-musl",
    "x86_64-pc-windows-msvc",
];

pub fn current() -> Option<&'static str> {
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        Some(TARGETS[0])
    } else if cfg!(all(target_os = "macos", target_arch = "x86_64")) {
        Some(TARGETS[1])
    } else if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        Some(TARGETS[2])
    } else if cfg!(all(target_os = "linux", target_arch = "aarch64")) {
        Some(TARGETS[3])
    } else if cfg!(all(windows, target_arch = "x86_64")) {
        Some(TARGETS[4])
    } else {
        None
    }
}

fn is_windows(target: &str) -> bool {
    target.contains("windows")
}

pub fn asset_name(target: &str) -> String {
    let extension = if is_windows(target) { "zip" } else { "tar.gz" };
    format!("jira-{target}.{extension}")
}

pub fn binary_name(target: &str) -> &'static str {
    if is_windows(target) {
        "jira.exe"
    } else {
        "jira"
    }
}
