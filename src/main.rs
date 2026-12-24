mod server;

use beecache::{BANNER, engine::Engine};
use std::{future::poll_fn, io, pin::pin, task::Poll};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Port zero lets independent test processes bind without a port race.
    let port = match std::env::var("BEECACHE_PORT") {
        Ok(value) => value.parse::<u16>()?,
        Err(std::env::VarError::NotPresent) => 6379,
        Err(err) => return Err(err.into()),
    };
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    let tick = match std::env::var("BEECACHE_TICK_MS") {
        Ok(value) => std::time::Duration::from_millis(value.parse()?),
        Err(std::env::VarError::NotPresent) => beecache::storage::DEFAULT_TICK,
        Err(err) => return Err(err.into()),
    };
    let total = match std::env::var("BEECACHE_STORAGE_BYTES") {
        Ok(value) => value.parse::<usize>()?,
        Err(std::env::VarError::NotPresent) => beecache::storage::DEFAULT_STORAGE_BYTES,
        Err(err) => return Err(err.into()),
    };
    let engine = Engine::start_with_budget(2, 256, tick, total)?;
    runtime.block_on(async {
        let result = run(&engine, port).await;
        engine.shutdown().await?;
        result?;
        Ok(())
    })
}

async fn run(engine: &Engine, port: u16) -> io::Result<()> {
    let listener = engine
        .listen(([127, 0, 0, 1], port).into(), 128, server::handle)
        .await?;
    println!("{BANNER} listening on {}", listener.address);
    let mut stopped = pin!(listener.wait());
    let mut interrupt = pin!(tokio::signal::ctrl_c());
    poll_fn(|cx| match stopped.as_mut().poll(cx) {
        Poll::Ready(result) => Poll::Ready(result),
        Poll::Pending => interrupt.as_mut().poll(cx),
    })
    .await
}
