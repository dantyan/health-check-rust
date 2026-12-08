use clap::Parser;
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;

/// Пример CLI-приложения с загрузкой конфигурации
#[derive(Parser, Debug)]
#[command(version, about)]
struct Cli {
    /// Путь к TOML-файлу конфигурации
    #[arg(short, long, value_name = "FILE", default_value = "config.toml")]
    config: PathBuf,
}

#[derive(Debug, Deserialize)]
struct Config {
    app_name: String,
    #[serde(default)]
    debug: bool,
    telegram: TelegramConfig,
    endpoint: EndpointConfig,
}

#[derive(Debug, Deserialize)]
struct TelegramConfig {
    token: String,
    group: String,
}

#[derive(Debug, Deserialize)]
struct EndpointConfig{
    list: Vec<String>,
}

fn load_config(path: &Path) -> Result<Config, Box<dyn std::error::Error>> {
    let content = fs::read_to_string(path)?;
    let config: Config = toml::from_str(&content)?;
    Ok(config)
}

fn main() {
    // 1. Парсим аргументы командной строки (при ошибке или --help clap сам завершит программу)
    let cli = Cli::parse();

    // 2. Загружаем конфиг по переданному пути
    let config = load_config(&cli.config).unwrap_or_else(|err| {
        eprintln!(
            "Не удалось загрузить конфиг '{}': {err}",
            cli.config.display()
        );
        process::exit(1);
    });

    println!(
        "Запуск {} (debug={}) на {}:{}\n{}",
        config.app_name, config.debug, config.telegram.token, config.telegram.group,
        config.endpoint.list.join("\n")
    );
}