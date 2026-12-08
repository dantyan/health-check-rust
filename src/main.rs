use clap::Parser;
use reqwest::{Client, StatusCode};
use serde::Deserialize;
use std::fs;
use std::path::{Path, PathBuf};
use std::process;
use std::process::ExitCode;
use std::time::Duration;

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
struct EndpointConfig {
    list: Vec<String>,
}

fn load_config(path: &Path) -> Result<Config, Box<dyn std::error::Error>> {
    let content = fs::read_to_string(path)?;
    let config: Config = toml::from_str(&content)?;
    Ok(config)
}

async fn send_request(client: &Client, endpoint: &str) -> reqwest::Result<StatusCode> {
    let response = client.get(endpoint).send().await?.error_for_status()?;
    Ok(response.status())
}

async fn send_telegram_message(
    client: &Client,
    url: &str,
    chat_id: &str,
    message: &str,
) -> reqwest::Result<()> {
    client
        .post(url)
        .form(&[("chat_id", chat_id), ("text", message)])
        .send()
        .await?
        .error_for_status()?;
    Ok(())
}

async fn check_endpoints(client: &Client, config: &Config, telegram_url: &str) -> bool {
    let mut all_available = true;
    for endpoint in &config.endpoint.list {
        match send_request(client, endpoint).await {
            Ok(status) => println!("{endpoint}: {status}"),
            Err(err) => {
                all_available = false;
                let message = format!("Endpoint недоступен: {endpoint}");
                eprintln!("{message} ({})", err.without_url());
                if let Err(err) =
                    send_telegram_message(client, telegram_url, &config.telegram.group, &message)
                        .await
                {
                    eprintln!(
                        "Не удалось отправить уведомление в Telegram: {}",
                        err.without_url()
                    );
                }
            }
        }
    }
    all_available
}

#[tokio::main]
async fn main() -> Result<ExitCode, Box<dyn std::error::Error>> {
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

    println!("Запуск {} (debug={})", config.app_name, config.debug);

    let client = Client::builder().timeout(Duration::from_secs(10)).build()?;
    let telegram_url = format!(
        "https://api.telegram.org/bot{}/sendMessage",
        config.telegram.token
    );
    let all_available = check_endpoints(&client, &config, &telegram_url).await;
    Ok(ExitCode::from(u8::from(!all_available)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn alerts_for_failed_endpoint_and_continues_after_telegram_error() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let config: Config = toml::from_str(&format!(
            r#"app_name = "Health check"
            [telegram]
            token = "test"
            group = "-123"
            [endpoint]
            list = ["http://{address}/bad", "http://{address}/healthy"]"#
        ))
        .unwrap();

        let server = tokio::spawn(async move {
            for (request, status) in [
                ("GET /bad", "503 Service Unavailable"),
                ("POST /sendMessage", "400 Bad Request"),
                ("GET /healthy", "200 OK"),
            ] {
                let (stream, _) = listener.accept().await.unwrap();
                let mut reader = BufReader::new(stream);
                let mut line = String::new();
                reader.read_line(&mut line).await.unwrap();
                assert_eq!(line, format!("{request} HTTP/1.1\r\n"));

                let mut content_length = 0;
                loop {
                    line.clear();
                    assert_ne!(reader.read_line(&mut line).await.unwrap(), 0);
                    if line == "\r\n" {
                        break;
                    }
                    if let Some(length) = line.strip_prefix("content-length:") {
                        content_length = length.trim().parse().unwrap();
                    }
                }
                if request.starts_with("POST") {
                    let mut body = vec![0; content_length];
                    reader.read_exact(&mut body).await.unwrap();
                    let body = String::from_utf8(body).unwrap();
                    assert!(body.starts_with("chat_id=-123&text=Endpoint+"));
                    assert!(body.ends_with(&format!(
                        "http%3A%2F%2F{}%2Fbad",
                        address.to_string().replace(':', "%3A")
                    )));
                }
                let response =
                    format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
                reader
                    .get_mut()
                    .write_all(response.as_bytes())
                    .await
                    .unwrap();
            }
        });

        let client = Client::builder()
            .no_proxy()
            .timeout(Duration::from_secs(2))
            .build()
            .unwrap();
        let telegram_url = format!("http://{address}/sendMessage");
        assert!(!check_endpoints(&client, &config, &telegram_url).await);
        tokio::time::timeout(Duration::from_secs(2), server)
            .await
            .unwrap()
            .unwrap();
    }
}
