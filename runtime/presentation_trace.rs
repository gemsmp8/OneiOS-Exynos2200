// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded diagnostic-only presentation trace. Events are retained cheaply and printed only after a >500 ms gap.

use std::sync::Mutex;

pub const GAP_NS: u64 = 500_000_000;
const CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Event {
    ns: u64,
    frame: u64,
    name: &'static str,
    detail: u64,
}

struct Buffer {
    events: [Event; CAPACITY],
    len: usize,
    next: usize,
    last_anchor_ns: u64,
}

impl Buffer {
    const fn new() -> Self {
        Self { events: [Event { ns: 0, frame: 0, name: "", detail: 0 }; CAPACITY], len: 0, next: 0, last_anchor_ns: 0 }
    }

    fn push(&mut self, event: Event, anchor: bool) -> Option<u64> {
        self.events[self.next] = event;
        self.next = (self.next + 1) % CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
        let gap = (anchor && self.last_anchor_ns != 0)
            .then(|| event.ns.saturating_sub(self.last_anchor_ns))
            .filter(|gap| *gap > GAP_NS);
        if anchor {
            self.last_anchor_ns = event.ns;
        }
        gap
    }

    fn ordered(&self) -> impl Iterator<Item = Event> + '_ {
        let start = (self.next + CAPACITY - self.len) % CAPACITY;
        (0..self.len).map(move |i| self.events[(start + i) % CAPACITY])
    }
}

static TRACE: Mutex<Buffer> = Mutex::new(Buffer::new());

/// Record one event. `frame` is SwapEnd's CLOCK_MONOTONIC timestamp downstream; `detail` carries a local sequence,
/// buffer id, or status. A zero frame means the stage has only a local command-buffer correlation id.
pub fn record(name: &'static str, frame: u64, detail: u64, anchor: bool) {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the supplied timespec and needs no additional preconditions.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    let ns = (ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64);
    let mut trace = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    let gap = trace.push(Event { ns, frame, name, detail }, anchor);
    if let Some(gap_ns) = gap {
        eprintln!("presentation_trace gap_ns={gap_ns} trigger={name} frame_ns={frame} detail={detail}");
        for event in trace.ordered() {
            eprintln!(
                "presentation_trace ts_ns={} frame_ns={} event={} detail={}",
                event.ns, event.frame, event.name, event.detail
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn correlation_and_gap_threshold_are_deterministic() {
        let mut b = Buffer::new();
        assert_eq!(b.push(Event { ns: 1_000, frame: 41, name: "swap_end", detail: 0 }, true), None);
        assert_eq!(b.push(Event { ns: 2_000, frame: 41, name: "frame_delivery", detail: 7 }, false), None);
        assert_eq!(b.push(Event { ns: 500_001_000, frame: 42, name: "swap_end", detail: 0 }, true), None);
        assert_eq!(
            b.push(Event { ns: 1_000_001_001, frame: 43, name: "swap_end", detail: 0 }, true),
            Some(500_000_001)
        );
        let events: Vec<_> = b.ordered().collect();
        assert_eq!(events[0].frame, events[1].frame);
        assert_eq!(events[1].name, "frame_delivery");
    }

    #[test]
    fn ring_is_bounded_and_keeps_newest_events_in_order() {
        let mut b = Buffer::new();
        for n in 1..=(CAPACITY as u64 + 3) {
            let _ = b.push(Event { ns: n, frame: n, name: "event", detail: 0 }, false);
        }
        let events: Vec<_> = b.ordered().collect();
        assert_eq!(events.len(), CAPACITY);
        assert_eq!(events[0].frame, 4);
        assert_eq!(events[CAPACITY - 1].frame, CAPACITY as u64 + 3);
    }
}
