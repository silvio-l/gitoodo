//! Holds setup events (onboarding, token wizard, setup run) in memory while the usage choice is
//! still open. A yes sends them in order with their original time, a no drops them. Never written
//! to disk: a restart before the choice loses them, which is the safe side.

use super::taxonomy::Event;
use std::collections::VecDeque;

/// At most this many events are held; the oldest go first.
pub const CAPACITY: usize = 200;

#[derive(Debug, Default)]
pub struct OnboardingBuffer {
    items: VecDeque<(Event, i64)>,
}

impl OnboardingBuffer {
    /// Holds `event` that happened at `at` (unix seconds).
    pub fn push(&mut self, event: Event, at: i64) {
        if self.items.len() == CAPACITY {
            self.items.pop_front();
        }
        self.items.push_back((event, at));
    }

    /// Everything held, oldest first; the buffer is empty afterwards.
    pub fn take(&mut self) -> Vec<(Event, i64)> {
        self.items.drain(..).collect()
    }

    pub fn clear(&mut self) {
        self.items.clear();
    }

    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_order_and_drops_the_oldest_beyond_capacity() {
        let mut buffer = OnboardingBuffer::default();
        for at in 0..(CAPACITY as i64 + 5) {
            buffer.push(Event::Start, at);
        }
        assert_eq!(buffer.len(), CAPACITY);
        let items = buffer.take();
        assert_eq!(items.first().map(|i| i.1), Some(5));
        assert_eq!(items.last().map(|i| i.1), Some(CAPACITY as i64 + 4));
        assert!(buffer.is_empty());
    }
}
