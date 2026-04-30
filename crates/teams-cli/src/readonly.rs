use anyhow::Result;
use anyhow::bail;

pub fn read_only_mode() -> Result<bool> {
    match std::env::var("TEAMS_READONLY") {
        Ok(val) if val == "1" => Ok(true),
        Ok(val) if val == "0" => Ok(false),
        Err(_) => Ok(false),
        Ok(val) => bail!("invalid value for TEAMS_READONLY: {val:?} (expected \"0\" or \"1\")"),
    }
}
