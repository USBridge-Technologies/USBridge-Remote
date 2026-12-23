use std::{collections::VecDeque, sync::Mutex};

use tokio::sync::Notify;

use crate::lock;

/// What a device has to tell until the host asks. If it asks too rarely, the
/// oldest is forgotten.
pub struct Queue {
    most: usize,
    waiting: Mutex<VecDeque<Vec<u8>>>,
    came: Notify,
    /// Only the first who waits gets the next one, which keeps the order.
    turn: tokio::sync::Mutex<()>,
}

impl Queue {
    pub fn new(most: usize) -> Self {
        Self { most, waiting: Mutex::default(), came: Notify::new(), turn: tokio::sync::Mutex::default() }
    }

    pub fn push(&self, report: Vec<u8>) {
        let mut waiting = lock(&self.waiting);
        if waiting.len() == self.most {
            waiting.pop_front();
        }
        waiting.push_back(report);
        self.came.notify_one();
    }

    pub async fn next(&self) -> Vec<u8> {
        let _turn = self.turn.lock().await;
        loop {
            if let Some(report) = lock(&self.waiting).pop_front() {
                return report;
            }
            self.came.notified().await;
        }
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use tokio::time::timeout;

    use super::*;

    #[tokio::test]
    async fn keeps_the_newest_in_order() {
        let queue = Queue::new(3);
        for n in 0..5 {
            queue.push(vec![n]);
        }
        for n in 2..5 {
            assert_eq!(queue.next().await, [n]);
        }
        // Who stopped waiting took nothing along.
        assert!(timeout(Duration::from_millis(10), queue.next()).await.is_err());
        let (next, ()) = tokio::join!(queue.next(), async { queue.push(vec![9]) });
        assert_eq!(next, [9]);
    }
}
