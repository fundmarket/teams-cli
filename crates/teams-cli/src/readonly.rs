use anyhow::Result;
use anyhow::bail;
use std::ffi::OsStr;

pub fn read_only_mode() -> Result<bool> {
    parse_read_only(std::env::var_os("TEAMS_READONLY").as_deref())
}

fn parse_read_only(value: Option<&OsStr>) -> Result<bool> {
    match value {
        None => Ok(false),
        Some(v) if v == "1" => Ok(true),
        Some(v) if v == "0" => Ok(false),
        Some(v) => bail!("invalid value for TEAMS_READONLY: {v:?} (expected \"0\" or \"1\")"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    use std::os::unix::ffi::OsStrExt;

    fn parse(value: Option<&str>) -> Result<bool> {
        parse_read_only(value.map(OsStr::new))
    }

    #[test]
    fn unset_is_not_read_only() {
        assert!(!parse(None).unwrap());
    }

    #[test]
    fn zero_is_not_read_only() {
        assert!(!parse(Some("0")).unwrap());
    }

    #[test]
    fn one_is_read_only() {
        assert!(parse(Some("1")).unwrap());
    }

    #[test]
    fn other_values_are_rejected() {
        for value in ["", "true", "yes", " 1", "2"] {
            let error = parse(Some(value)).unwrap_err();
            assert!(
                error
                    .to_string()
                    .contains("invalid value for TEAMS_READONLY"),
                "{value:?}"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn non_unicode_value_is_rejected() {
        assert!(parse_read_only(Some(OsStr::from_bytes(b"\xff"))).is_err());
    }
}
