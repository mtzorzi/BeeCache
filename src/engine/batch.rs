//! One validated command, one owner, one instant.
use super::{Bytes, Shard, WriteError};
use tokio::time::Instant;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Batch {
    Get,
    Set,
    Delete,
    Exists,
}

pub enum BatchReply {
    Values(Vec<Option<Bytes>>),
    Stored,
    Count(i64),
    CrossSlot,
    InvalidArguments,
    TooLarge,
}

impl Batch {
    pub(super) fn execute(
        self,
        shard: &mut Shard,
        args: &[Bytes],
    ) -> Result<BatchReply, WriteError> {
        let now = Instant::now();
        Ok(match self {
            Self::Set => {
                let mut pairs = Vec::new();
                for pair in args.rchunks_exact(2) {
                    if !pairs.iter().any(|&(key, _)| key == pair[0].as_ref()) {
                        pairs.push((pair[0].as_ref(), pair[1].as_ref()));
                    }
                }
                pairs.reverse();
                shard.set_many(&pairs, now)?;
                BatchReply::Stored
            }
            Self::Get => {
                // Check the whole reply before promoting hits or retaining buffers.
                let fits = args.iter().try_fold(1024 * 1024usize, |left, key| {
                    left.checked_sub(shard.live_len(key, now))
                });
                if fits.is_none() {
                    return Ok(BatchReply::TooLarge);
                }
                BatchReply::Values(
                    args.iter()
                        .map(|key| shard.get_at(key, now).cloned())
                        .collect(),
                )
            }
            Self::Delete => {
                BatchReply::Count(args.iter().filter(|k| shard.delete_at(k, now)).count() as i64)
            }
            Self::Exists => BatchReply::Count(
                args.iter()
                    .filter(|k| shard.get_at(k, now).is_some())
                    .count() as i64,
            ),
        })
    }
}
