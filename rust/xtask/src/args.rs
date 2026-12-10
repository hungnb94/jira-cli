use std::collections::HashMap;

pub fn parse_flags(argv: &[String]) -> Result<HashMap<String, String>, String> {
    let mut flags = HashMap::new();
    let mut iter = argv.iter();
    while let Some(flag) = iter.next() {
        let name = flag
            .strip_prefix("--")
            .ok_or_else(|| format!("unexpected argument '{flag}'"))?;
        let value = iter
            .next()
            .ok_or_else(|| format!("flag '{flag}' needs a value"))?;
        flags.insert(name.to_string(), value.clone());
    }
    Ok(flags)
}

pub fn parse_strict_flags(argv: &[String]) -> Result<HashMap<String, String>, String> {
    let mut flags = HashMap::new();
    for pair in argv.chunks(2) {
        let flag = &pair[0];
        let name = flag
            .strip_prefix("--")
            .ok_or_else(|| format!("Unexpected argument '{flag}'."))?;
        match pair.get(1) {
            Some(value) if !value.starts_with("--") => {
                flags.insert(name.to_string(), value.clone());
            }
            _ => return Err(format!("{flag} needs a value.")),
        }
    }
    Ok(flags)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn parses_flag_value_pairs() {
        let flags = parse_flags(&strings(&["--base-root", ".", "--title", "feat: x"])).unwrap();
        assert_eq!(flags["base-root"], ".");
        assert_eq!(flags["title"], "feat: x");
    }

    #[test]
    fn rejects_a_flag_without_a_value() {
        assert!(parse_flags(&strings(&["--title"])).is_err());
    }

    #[test]
    fn strict_parsing_rejects_a_value_that_looks_like_a_flag() {
        let err = parse_strict_flags(&strings(&["--target", "--bin", "b"])).unwrap_err();
        assert!(err.contains("--target needs a value"));
    }

    #[test]
    fn strict_parsing_rejects_a_trailing_flag_and_a_bare_argument() {
        let err = parse_strict_flags(&strings(&["--bin", "b", "--out"])).unwrap_err();
        assert!(err.contains("--out needs a value"));
        let err = parse_strict_flags(&strings(&["target", "t"])).unwrap_err();
        assert!(err.contains("Unexpected argument 'target'"));
    }

    #[test]
    fn strict_parsing_reads_flag_and_value_pairs() {
        let flags = parse_strict_flags(&strings(&["--target", "t", "--bin", "b"])).unwrap();
        assert_eq!(flags["target"], "t");
        assert_eq!(flags["bin"], "b");
    }

    #[test]
    fn rejects_a_bare_argument() {
        assert!(parse_flags(&strings(&["oops"])).is_err());
    }
}
