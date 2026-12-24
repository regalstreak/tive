use tive_bridge::{cli, config::Config};

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    if cli::is_wanted() {
        if let Err(why) = cli::run().await {
            eprintln!("tive: {why:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    tive_bridge::run(Config::from_env().with_token()?).await
}
