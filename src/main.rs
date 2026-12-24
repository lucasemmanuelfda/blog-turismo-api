use clap::Parser;
use tracing_subscriber::EnvFilter;

use blog_turismo_api::{
    cli::{self, Cli},
    config::Settings,
};

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| EnvFilter::new("info,sqlx=warn")),
        )
        .init();

    let settings = Settings::from_env();
    let parsed = Cli::parse();

    if let Err(err) = cli::run_cli(parsed, settings).await {
        eprintln!("Erro: {err}");
        std::process::exit(1);
    }
}
