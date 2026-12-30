use std::{env, net::SocketAddr, process::ExitCode};

use server::{app, parse_allowed_hosts, parse_bind_addr};
use tokio::net::TcpListener;
use tracing::info;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    if let Err(error) = run().await {
        eprintln!("エラー: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

fn environment(name: &str) -> Result<Option<String>, server::ConfigError> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(env::VarError::NotUnicode(_)) => {
            Err(server::ConfigError::NonUnicodeEnvironment(name.to_owned()))
        }
    }
}

async fn run() -> Result<(), String> {
    let bind_value = environment("BIND_ADDR").map_err(|error| error.to_string())?;
    let hosts_value = environment("ALLOWED_HOSTS").map_err(|error| error.to_string())?;
    let bind_addr: SocketAddr =
        parse_bind_addr(bind_value.as_deref()).map_err(|error| error.to_string())?;
    let allowed_hosts =
        parse_allowed_hosts(hosts_value.as_deref()).map_err(|error| error.to_string())?;
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|error| format!("{bind_addr} で待ち受けを開始できませんでした: {error}"))?;
    info!(address = %bind_addr, "サーバーを起動しました");
    axum::serve(listener, app(allowed_hosts))
        .with_graceful_shutdown(shutdown_signal())
        .await
        .map_err(|error| format!("サーバーの実行に失敗しました: {error}"))?;
    Ok(())
}

async fn shutdown_signal() {
    let ctrl_c = async {
        if let Err(error) = tokio::signal::ctrl_c().await {
            tracing::error!(%error, "Ctrl-C シグナルの待機に失敗しました");
        }
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(error) => tracing::error!(%error, "SIGTERM の待機に失敗しました"),
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! { _ = ctrl_c => {}, _ = terminate => {}, }
}
