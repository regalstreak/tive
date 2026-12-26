use tive_bridge::{cli, config::Config};

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|word| word == "hold")
        && let Some(state) = args.next()
    {
        return tive_bridge::hold(state.as_ref()).await;
    }
    if cli::is_wanted() {
        if let Err(why) = cli::run().await {
            eprintln!("tive: {why:#}");
            std::process::exit(1);
        }
        return Ok(());
    }
    tive_bridge::run(Config::from_env().with_token()?).await
}
