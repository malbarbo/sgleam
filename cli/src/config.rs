use std::io::ErrorKind;
use std::path::PathBuf;

use crate::repl_reader::Theme;

pub struct Config {
    pub theme: Theme,
}

fn config_path() -> Option<PathBuf> {
    dirs::config_dir().map(|mut p| {
        p.push(crate::NAME);
        p.push("config");
        p
    })
}

pub fn load() -> Config {
    let mut config = Config { theme: Theme::Dark };
    let Some(path) = config_path() else {
        return config;
    };
    let content = match std::fs::read_to_string(&path) {
        Ok(content) => content,
        Err(e) if e.kind() == ErrorKind::NotFound => return config,
        Err(e) => {
            eprintln!("Could not read {}: {e}", path.display());
            return config;
        }
    };
    for line in content.lines() {
        if let Some((key, value)) = line.split_once('=')
            && key.trim() == "theme"
        {
            match Theme::parse(value.trim()) {
                Some(theme) => config.theme = theme,
                None => eprintln!(
                    "Unknown theme in {}: {}. Use 'light' or 'dark'.",
                    path.display(),
                    value.trim()
                ),
            }
        }
    }
    config
}

pub fn save(theme: Theme) -> std::io::Result<()> {
    let Some(path) = config_path() else {
        return Ok(());
    };
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&path, format!("theme={}\n", theme.name()))
}
