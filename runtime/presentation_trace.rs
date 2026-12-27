// SPDX-License-Identifier: GPL-3.0-or-later
//! Bounded, process-local presentation trace. Events are retained cheaply and printed only after a >500 ms gap.
//! `frame_id` is the SwapEnd CLOCK_MONOTONIC `queued_ns` value carried downstream in FRAME.time_ns.
//! Zero means uncorrelated; `ts_ns` is always the independent monotonic event timestamp. Each linked binary/process
//! owns its own static ring, so diagnostics must be collected from ikernel, ikernel-gpuhost, xnuhost, and the Metal bridge logs.

use std::sync::Mutex;

pub const GAP_NS: u64 = 500_000_000;
const CAPACITY: usize = 128;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Event {
    ts_ns: u64,
    frame_id: u64,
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
        Self {
            events: [Event { ts_ns: 0, frame_id: 0, name: "", detail: 0 }; CAPACITY],
            len: 0,
            next: 0,
            last_anchor_ns: 0,
        }
    }

    fn push(&mut self, event: Event, anchor: bool) -> Option<u64> {
        self.events[self.next] = event;
        self.next = (self.next + 1) % CAPACITY;
        self.len = (self.len + 1).min(CAPACITY);
        let gap = (anchor && self.last_anchor_ns != 0)
            .then(|| event.ts_ns.saturating_sub(self.last_anchor_ns))
            .filter(|gap| *gap > GAP_NS);
        if anchor {
            self.last_anchor_ns = event.ts_ns;
        }
        gap
    }

    fn ordered(&self) -> impl Iterator<Item = Event> + '_ {
        let start = (self.next + CAPACITY - self.len) % CAPACITY;
        (0..self.len).map(move |i| self.events[(start + i) % CAPACITY])
    }
}

static TRACE: Mutex<Buffer> = Mutex::new(Buffer::new());

/// Record one event. `frame_id` is SwapEnd's CLOCK_MONOTONIC `queued_ns` carried downstream, not this event's timestamp.
/// `detail` carries a swap/command sequence, buffer id, or status. A zero frame id is explicitly uncorrelated.
pub fn record(name: &'static str, frame_id: u64, detail: u64, anchor: bool) {
    let mut ts = libc::timespec { tv_sec: 0, tv_nsec: 0 };
    // SAFETY: clock_gettime writes the supplied timespec and needs no additional preconditions.
    unsafe { libc::clock_gettime(libc::CLOCK_MONOTONIC, &mut ts) };
    let ns = (ts.tv_sec as u64).saturating_mul(1_000_000_000).saturating_add(ts.tv_nsec as u64);
    let mut trace = TRACE.lock().unwrap_or_else(|e| e.into_inner());
    let gap = trace.push(Event { ts_ns: ns, frame_id, name, detail }, anchor);
    if let Some(gap_ns) = gap {
        eprintln!(
            "presentation_trace scope=process_local pid={} gap_ns={gap_ns} trigger={name} frame_id={} detail={detail}",
            unsafe { libc::getpid() },
            if frame_id == 0 { "uncorrelated".to_owned() } else { frame_id.to_string() }
        );
        for event in trace.ordered() {
            eprintln!(
                "presentation_trace scope=process_local pid={} ts_ns={} frame_id={} event={} detail={}",
                unsafe { libc::getpid() },
                event.ts_ns,
                if event.frame_id == 0 { "uncorrelated".to_owned() } else { event.frame_id.to_string() },
                event.name,
                event.detail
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
        assert_eq!(b.push(Event { ts_ns: 1_000, frame_id: 41, name: "swap_end", detail: 0 }, true), None);
        assert_eq!(b.push(Event { ts_ns: 2_000, frame_id: 41, name: "frame_delivery", detail: 7 }, false), None);
        assert_eq!(b.push(Event { ts_ns: 500_001_000, frame_id: 42, name: "swap_end", detail: 0 }, true), None);
        assert_eq!(
            b.push(Event { ts_ns: 1_000_001_001, frame_id: 43, name: "swap_end", detail: 0 }, true),
            Some(500_000_001)
        );
        let events: Vec<_> = b.ordered().collect();
        assert_eq!(events[0].frame_id, events[1].frame_id);
        assert_eq!(events[1].name, "frame_delivery");
    }

    #[test]
    fn swap_end_frame_id_is_preserved_through_scanout_stages() {
        let frame_id = 9_876_543_210;
        let swap_id = 73;
        let stages = [
            "swap_begin",
            "swap_end",
            "native_window_queue",
            "scanout_frame_enqueue",
            "dmabuf_frame_delivery",
            "xnuhost_frame_received",
            "kms_flip_begin",
            "kms_flip_return",
            "release_fence_handoff",
            "buffer_release",
        ];
        let mut b = Buffer::new();
        for (i, name) in stages.into_iter().enumerate() {
            let (event_frame, detail) = match name {
                "swap_begin" => (0, swap_id),
                "swap_end" => (frame_id, swap_id),
                _ => (frame_id, 0),
            };
            let _ = b.push(Event { ts_ns: i as u64 + 1, frame_id: event_frame, name, detail }, false);
        }
        let events: Vec<_> = b.ordered().collect();
        assert_eq!(events.iter().map(|event| event.name).collect::<Vec<_>>(), stages);
        assert_eq!(events[0].frame_id, 0);
        assert_eq!(events[0].detail, events[1].detail);
        assert!(events[1..].iter().all(|event| event.frame_id == frame_id));
        assert_ne!(events[1].ts_ns, events[1].frame_id);
    }

    #[test]
    fn zero_frame_id_is_reserved_for_uncorrelated_local_events() {
        let mut b = Buffer::new();
        let _ = b.push(Event { ts_ns: 1, frame_id: 0, name: "metal_cb_commit", detail: 17 }, false);
        let event = b.ordered().next().unwrap();
        assert_eq!(event.frame_id, 0);
        assert_eq!(event.detail, 17);
    }

    #[test]
    fn ring_is_bounded_and_keeps_newest_events_in_order() {
        let mut b = Buffer::new();
        for n in 1..=(CAPACITY as u64 + 3) {
            let _ = b.push(Event { ts_ns: n, frame_id: n, name: "event", detail: 0 }, false);
        }
        let events: Vec<_> = b.ordered().collect();
        assert_eq!(events.len(), CAPACITY);
        assert_eq!(events[0].frame_id, 4);
        assert_eq!(events[CAPACITY - 1].frame_id, CAPACITY as u64 + 3);
    }
}
