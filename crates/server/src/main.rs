mod cli;

use std::{
    env,
    future::IntoFuture,
    io::{self, IsTerminal, Write},
    net::SocketAddr,
    process::ExitCode,
    sync::Arc,
    time::Duration,
};

use server::{Config, JobManager, app};
use tokio::{net::TcpListener, runtime::Runtime, sync::oneshot};
use tracing::{info, warn};
use tracing_subscriber::EnvFilter;

/// How long open connections may continue after a shutdown signal.
const SHUTDOWN_GRACE: Duration = Duration::from_secs(8);

fn main() -> ExitCode {
    match cli::parse(env::args_os().skip(1)) {
        Ok(cli::Command::Serve) => serve_forever(),
        Ok(cli::Command::Help) => print_line(cli::HELP),
        Ok(cli::Command::Version) => {
            print_line(concat!("image-converter ", env!("CARGO_PKG_VERSION")))
        }
        Err(error) => {
            eprintln!("エラー: {error}");
            ExitCode::from(2)
        }
    }
}

/// Unlike `println!`, a closed pipe (`--help | head -1`) does not panic.
fn print_line(text: &str) -> ExitCode {
    match writeln!(io::stdout(), "{text}") {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => ExitCode::FAILURE,
    }
}

fn serve_forever() -> ExitCode {
    // No control characters in the journal or in redirected output. NO_COLOR stays honored.
    let ansi = io::stdout().is_terminal() && env::var_os("NO_COLOR").is_none_or(|v| v.is_empty());
    tracing_subscriber::fmt()
        .with_ansi(ansi)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info")),
        )
        .init();
    let runtime = match Runtime::new() {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("エラー: 実行環境を準備できませんでした: {error}");
            return ExitCode::FAILURE;
        }
    };
    let result = runtime.block_on(run());
    // A conversion cannot be interrupted. Do not wait for it.
    runtime.shutdown_background();
    if let Err(error) = result {
        eprintln!("エラー: {error}");
        return ExitCode::FAILURE;
    }
    ExitCode::SUCCESS
}

async fn run() -> Result<(), String> {
    let config = Config::from_env().map_err(|error| error.to_string())?;
    let bind_addr = config.bind_addr;
    let listener = TcpListener::bind(bind_addr)
        .await
        .map_err(|error| format!("{bind_addr} で待ち受けを開始できませんでした: {error}"))?;
    let jobs =
        JobManager::start(config, Arc::new(codec::convert)).map_err(|error| error.to_string())?;
    info!(address = %bind_addr, "サーバーを起動しました");

    let (stopping, stopped) = oneshot::channel();
    let closing = Arc::clone(&jobs);
    let signal = async move {
        shutdown_signal().await;
        info!("サーバーを終了します");
        closing.close();
        let _ = stopping.send(());
    };
    let service = app(Arc::clone(&jobs)).into_make_service_with_connect_info::<SocketAddr>();
    let serve = axum::serve(listener, service).with_graceful_shutdown(signal);
    let deadline = async {
        if stopped.await.is_err() {
            std::future::pending::<()>().await;
        }
        tokio::time::sleep(SHUTDOWN_GRACE).await;
    };
    let result = tokio::select! {
        result = serve.into_future() => {
            result.map_err(|error| format!("サーバーの実行に失敗しました: {error}"))
        }
        () = deadline => {
            warn!("残っている接続を打ち切ります");
            Ok(())
        }
    };
    jobs.clear();
    result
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
