mod server;

use beecache::{BANNER, engine::Engine};
use std::{future::poll_fn, io, pin::pin, task::Poll};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .build()?;
    let engine = Engine::start(2, 256)?;
    runtime.block_on(async {
        let result = run(&engine).await;
        engine.shutdown().await?;
        result?;
        Ok(())
    })
}

async fn run(engine: &Engine) -> io::Result<()> {
    let listener = engine
        .listen(([127, 0, 0, 1], 6380).into(), 128, server::handle)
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
