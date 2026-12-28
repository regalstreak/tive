use tive_bridge::{cli, config::Config};

#[tokio::main(worker_threads = 2)]
async fn main() -> anyhow::Result<()> {
    if tive_bridge::opener::is_wanted() {
        std::process::exit(tive_bridge::opener::run().await);
    }
    let mut args = std::env::args_os().skip(1);
    if args.next().is_some_and(|word| word == "hold")
        && let Some(state) = args.next()
    {
        return tive_bridge::hold(state.as_ref()).await;
    }
    let words: Vec<_> = std::env::args().skip(2).collect();
    match std::env::args().nth(1).as_deref() {
        Some("hear") if words.len() == 1 => return tive_bridge::hear(words[0].as_ref()),
        Some("seat") => return tive_bridge::shared::seat(words).await,
        Some("share") => return tive_bridge::shared::share(words).await,
        _ => {}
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
