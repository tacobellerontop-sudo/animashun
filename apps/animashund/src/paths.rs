use std::path::PathBuf;

fn env_dir(var: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(std::env::temp_dir).join("animashun")
}

/// `%APPDATA%\animashun\config.toml`
pub fn config_file() -> PathBuf {
    env_dir("APPDATA").join("config.toml")
}

/// `%LOCALAPPDATA%\animashun\animashund.log`
pub fn log_file() -> PathBuf {
    env_dir("LOCALAPPDATA").join("animashund.log")
}

/// `%LOCALAPPDATA%\animashun\cache`
pub fn cache_dir() -> PathBuf {
    env_dir("LOCALAPPDATA").join("cache")
}
