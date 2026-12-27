mod resources;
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
        .enable_time()
        .build()?;
    let tick = match std::env::var("BEECACHE_TICK_MS") {
        Ok(value) => std::time::Duration::from_millis(value.parse()?),
        Err(std::env::VarError::NotPresent) => beecache::storage::DEFAULT_TICK,
        Err(err) => return Err(err.into()),
    };
    let plan = resources::Plan::load()?;
    let policy = eviction_policy(
        std::env::var("BEECACHE_EVICTION"),
        std::env::var("BEECACHE_SIEVE_RESERVE_PERCENT"),
    )?;
    let engine = Engine::start_with_policy(plan.workers, plan.queue, tick, plan.storage, policy)?;
    runtime.block_on(async {
        let result = run(&engine, port, &plan).await;
        engine.shutdown().await?;
        result?;
        Ok(())
    })
}

async fn run(engine: &Engine, port: u16, plan: &resources::Plan) -> io::Result<()> {
    let buffer = plan.buffer;
    let listener = engine
        .listen(
            ([127, 0, 0, 1], port).into(),
            plan.connections,
            move |s, session| server::handle_sized(s, session, buffer),
        )
        .await?;
    println!("{BANNER} listening on {}", listener.address);
    let mut stopped = pin!(listener.wait());
    let mut interrupt = pin!(tokio::signal::ctrl_c());
    let mut monitor = pin!(plan.monitor());
    poll_fn(|cx| {
        let _ = monitor.as_mut().poll(cx);
        match stopped.as_mut().poll(cx) {
            Poll::Ready(result) => Poll::Ready(result),
            Poll::Pending => interrupt.as_mut().poll(cx),
        }
    })
    .await
}

fn storage_bytes(input: &str) -> Result<usize, &'static str> {
    const INVALID: &str =
        "BEECACHE_STORAGE_BYTES requires an integer byte count or a size such as 32M or 1GiB";
    const OVERFLOW: &str = "BEECACHE_STORAGE_BYTES exceeds the supported byte range";
    let number = input.trim_end_matches(|c: char| c.is_ascii_alphabetic());
    let suffix = &input[number.len()..];
    let multiplier = match suffix.as_bytes() {
        [] | [b'B' | b'b'] => 1u64,
        [unit] | [unit, b'B' | b'b'] | [unit, b'I' | b'i', b'B' | b'b'] => {
            match unit.to_ascii_uppercase() {
                b'K' => 1 << 10,
                b'M' => 1 << 20,
                b'G' => 1 << 30,
                b'T' => 1 << 40,
                _ => return Err(INVALID),
            }
        }
        _ => return Err(INVALID),
    };
    number
        .parse::<u64>()
        .map_err(|_| INVALID)?
        .checked_mul(multiplier)
        .and_then(|bytes| usize::try_from(bytes).ok())
        .ok_or(OVERFLOW)
}

fn eviction_policy(
    name: Result<String, std::env::VarError>,
    reserve: Result<String, std::env::VarError>,
) -> Result<EvictionPolicy, &'static str> {
    use std::env::VarError::NotPresent;
    match name.as_deref() {
        Err(NotPresent) | Ok("noeviction") => Ok(EvictionPolicy::NoEviction),
        Ok("lru") => Ok(EvictionPolicy::Lru),
        Ok("sieve") => {
            const INVALID: &str = "BEECACHE_SIEVE_RESERVE_PERCENT must be between 0 and 99.999 with at most three decimal places";
            let percent = match reserve {
                Err(NotPresent) => Default::default(),
                Ok(value) => value.parse().map_err(|_| INVALID)?,
                Err(_) => return Err(INVALID),
            };
            Ok(EvictionPolicy::Sieve(percent))
        }
        _ => Err("BEECACHE_EVICTION must be noeviction, sieve or lru"),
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
    assert_eq!(
        eviction_policy(Ok("lru".into()), Ok("bad".into())),
        Ok(EvictionPolicy::Lru)
    );
    for invalid in ["", "random", "SIEVE", "sieve "] {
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

#[test]
fn storage_size_units() {
    for (unit, bytes) in [
        ("", 1u64),
        ("B", 1),
        ("K", 1 << 10),
        ("M", 1 << 20),
        ("G", 1 << 30),
        ("T", 1 << 40),
    ] {
        let expected = usize::try_from(bytes).ok();
        assert_eq!(storage_bytes(&format!("1{unit}")).ok(), expected);
        if bytes > 1 {
            for suffix in ["b", "B", "iB", "IB"] {
                assert_eq!(storage_bytes(&format!("1{unit}{suffix}")).ok(), expected);
            }
        }
    }
    for input in [
        "33554432",
        "+33554432",
        "33554432b",
        "32M",
        "32Mb",
        "32mb",
        "32MiB",
        "32768k",
    ] {
        assert_eq!(storage_bytes(input), Ok(33_554_432));
    }
}

#[test]
fn storage_size_rejects_invalid_or_overflowing_input() {
    for input in [
        "", "B", "M", "-1", "1.5G", "1 M", " 1", "1G ", "1GBB", "1Gi", "2P", "0x10", "1_024",
        "1MB2", "1µ",
    ] {
        assert!(storage_bytes(input).is_err(), "{input}");
    }
    assert_eq!(storage_bytes(&usize::MAX.to_string()), Ok(usize::MAX));
    assert!(storage_bytes(&format!("{}0", usize::MAX)).is_err());
    assert!(storage_bytes(&format!("{}K", usize::MAX / 1024 + 1)).is_err());
    assert!(storage_bytes(&format!("{}G", u64::MAX)).is_err());
}
