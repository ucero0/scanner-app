use std::time::Duration;

use anyhow::Result;
use device_api::RawFrame;
use rayon::prelude::*;
use recording::{FrameSource, SessionReader};

/// Frames in memory at once: about 120 MB.
const BATCH: usize = 32;

/// Processes a recording on all processor cores. Results arrive in order.
pub fn process_all<T: Send>(
    reader: &mut SessionReader,
    work: impl Fn(&RawFrame) -> Result<T> + Sync,
    mut take: impl FnMut(T) -> Result<()>,
) -> Result<()> {
    loop {
        let mut batch = Vec::with_capacity(BATCH);
        while batch.len() < BATCH
            && let Some(raw) = reader.next_frame(Duration::ZERO)?
        {
            batch.push(raw);
        }
        if batch.is_empty() {
            return Ok(());
        }
        let results: Vec<_> = batch.par_iter().map(&work).collect();
        for result in results {
            take(result?)?;
        }
    }
}
