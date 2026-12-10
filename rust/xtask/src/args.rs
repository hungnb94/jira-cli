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
    fn rejects_a_bare_argument() {
        assert!(parse_flags(&strings(&["oops"])).is_err());
    }
}
