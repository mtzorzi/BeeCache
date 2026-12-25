mod server;

use beecache::{
    BANNER,
    engine::{Engine, EvictionPolicy},
};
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
    let policy = eviction_policy(
        std::env::var("BEECACHE_EVICTION"),
        std::env::var("BEECACHE_SIEVE_RESERVE_PERCENT"),
    )?;
    let engine = Engine::start_with_policy(2, 256, tick, total, policy)?;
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

fn eviction_policy(
    name: Result<String, std::env::VarError>,
    reserve: Result<String, std::env::VarError>,
) -> Result<EvictionPolicy, &'static str> {
    use std::env::VarError::NotPresent;
    match name.as_deref() {
        Err(NotPresent) | Ok("noeviction") => Ok(EvictionPolicy::NoEviction),
        Ok("sieve") => {
            const INVALID: &str = "BEECACHE_SIEVE_RESERVE_PERCENT must be between 0 and 99.999 with at most three decimal places";
            let percent = match reserve {
                Err(NotPresent) => Default::default(),
                Ok(value) => value.parse().map_err(|_| INVALID)?,
                Err(_) => return Err(INVALID),
            };
            Ok(EvictionPolicy::Sieve(percent))
        }
        _ => Err("BEECACHE_EVICTION must be noeviction or sieve"),
    }
}

#[test]
fn sieve_requires_explicit_selection() {
    use std::env::VarError::{NotPresent, NotUnicode};
    assert_eq!(
        eviction_policy(Err(NotPresent), Err(NotPresent)),
        Ok(EvictionPolicy::NoEviction)
    );
    assert_eq!(
        eviction_policy(Ok("noeviction".into()), Ok("bad".into())),
        Ok(EvictionPolicy::NoEviction)
    );
    for invalid in ["", "lru", "SIEVE", "sieve "] {
        assert!(eviction_policy(Ok(invalid.into()), Err(NotPresent)).is_err());
    }
    assert!(eviction_policy(Err(NotUnicode("bad".into())), Err(NotPresent)).is_err());
}

#[test]
fn sieve_reserve_configuration() {
    use std::env::VarError::{NotPresent, NotUnicode};
    let select = |value| eviction_policy(Ok("sieve".into()), value);
    let default = Ok(EvictionPolicy::Sieve(Default::default()));
    assert_eq!(select(Err(NotPresent)), default);
    for value in ["12.5", "12,50", "12.500"] {
        assert_eq!(select(Ok(value.into())), default);
    }
    assert_eq!(
        select(Ok("6,25".into())),
        Ok(EvictionPolicy::Sieve("6.25".parse().unwrap()))
    );
    for invalid in [
        "",
        "100",
        "100.001",
        "-1",
        "NaN",
        "1e1",
        "1.",
        ".2",
        "1.2,3",
        "0.0001",
        "5%",
        " 2",
        "999999999999999",
    ] {
        assert!(select(Ok(invalid.into())).is_err());
    }
    assert!(select(Err(NotUnicode("bad".into()))).is_err());
}
