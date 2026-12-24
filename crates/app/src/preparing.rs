//! Prepares what the engine sends for the graphics card, on another thread, so
//! that the window never freezes.

use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, TryRecvError, channel};
use std::thread;

use eframe::egui;
use engine::Wake;
use thiserror::Error;

/// Draws the window again when the engine has news.
pub fn wake(context: &egui::Context) -> Wake {
    let context = context.clone();
    Arc::new(move || context.request_repaint())
}

#[derive(Debug, Error)]
#[error("The points could not be drawn. Open them again.")]
pub struct Stopped;

struct Worker<T, U> {
    work: Sender<T>,
    results: Receiver<U>,
}

/// Results come in the order in which the work was added.
pub struct Preparing<T, U> {
    context: egui::Context,
    prepare: fn(T) -> U,
    worker: Option<Worker<T, U>>,
    waiting: usize,
}

impl<T: Send + 'static, U: Send + 'static> Preparing<T, U> {
    pub fn new(context: egui::Context, prepare: fn(T) -> U) -> Self {
        Self {
            context,
            prepare,
            worker: None,
            waiting: 0,
        }
    }

    pub fn add(&mut self, item: T) {
        let worker = self
            .worker
            .get_or_insert_with(|| start(self.context.clone(), self.prepare));
        // If the worker has ended, `next` tells it.
        _ = worker.work.send(item);
        self.waiting += 1;
    }

    pub fn is_working(&self) -> bool {
        self.waiting > 0
    }

    /// `None` while nothing is ready.
    pub fn next(&mut self) -> Option<Result<U, Stopped>> {
        match self.worker.as_ref()?.results.try_recv() {
            Ok(result) => {
                self.waiting -= 1;
                Some(Ok(result))
            }
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => {
                self.forget();
                Some(Err(Stopped))
            }
        }
    }

    /// Nothing that was added before comes any more.
    pub fn forget(&mut self) {
        self.worker = None;
        self.waiting = 0;
    }
}

fn start<T: Send + 'static, U: Send + 'static>(
    context: egui::Context,
    prepare: fn(T) -> U,
) -> Worker<T, U> {
    let (work, items) = channel();
    let (sender, results) = channel();
    thread::spawn(move || {
        for item in items {
            if sender.send(prepare(item)).is_err() {
                // Nobody wants the results any more.
                break;
            }
            context.request_repaint();
        }
    });
    Worker { work, results }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    fn wait(preparing: &mut Preparing<u32, u32>) -> Result<u32, Stopped> {
        let start = Instant::now();
        loop {
            if let Some(result) = preparing.next() {
                return result;
            }
            assert!(start.elapsed() < Duration::from_secs(10), "it never comes");
            thread::sleep(Duration::from_millis(1));
        }
    }

    #[test]
    fn results_keep_their_order_and_forgotten_ones_never_come() {
        let mut preparing = Preparing::new(egui::Context::default(), |number| {
            thread::sleep(Duration::from_millis(20 / (number as u64 + 1)));
            number * 10
        });
        assert!(!preparing.is_working());
        (0..3).for_each(|number| preparing.add(number));
        assert_eq!([0; 3].map(|_| wait(&mut preparing).unwrap()), [0, 10, 20]);
        assert!(!preparing.is_working());

        preparing.add(0);
        preparing.forget();
        assert!(!preparing.is_working());
        preparing.add(7);
        assert_eq!(wait(&mut preparing).unwrap(), 70);
    }

    #[test]
    fn a_failure_is_told_and_the_next_work_starts_anew() {
        let mut preparing = Preparing::new(egui::Context::default(), |number| {
            assert!(number > 0, "on purpose");
            number
        });
        preparing.add(0);
        assert!(wait(&mut preparing).is_err());
        assert!(!preparing.is_working());
        preparing.add(4);
        assert_eq!(wait(&mut preparing).unwrap(), 4);
    }
}
