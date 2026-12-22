pub mod engine;
pub mod resp2;
pub mod storage;

pub const BANNER: &str = concat!("BeeCache ", env!("CARGO_PKG_VERSION"));

#[cfg(test)]
mod tests {
    use super::BANNER;

    #[test]
    fn banner_shows_name_and_package_version() {
        assert_eq!(
            BANNER.strip_prefix("BeeCache "),
            Some(env!("CARGO_PKG_VERSION"))
        );
    }
}
