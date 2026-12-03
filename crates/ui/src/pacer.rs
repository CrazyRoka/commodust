use std::time::{Duration, Instant};

/// Exact PAL C64 frame period: 19,656 cycles / 985,248 Hz ≈ 19.9503 ms (~50.125 Hz).
pub const PAL_FRAME_DURATION: Duration = Duration::from_nanos(19_950_307);

/// Exact NTSC C64 frame period: 17,095 cycles / 1,022,727 Hz ≈ 16.7151 ms (~59.826 Hz).
pub const NTSC_FRAME_DURATION: Duration = Duration::from_nanos(16_715_116);

/// Monotonic frame pacer that tracks `next_deadline += frame_duration` so OS
/// sleep overshoot does not accumulate drift, while clamping large stalls so
/// pausing/dragging never causes runaway fast-forward.
pub struct FramePacer {
    next_deadline: Instant,
    frame_duration: Duration,
}

impl FramePacer {
    pub fn new(now: Instant, frame_duration: Duration) -> Self {
        Self {
            next_deadline: now,
            frame_duration,
        }
    }

    /// Update the target frame duration (e.g. PAL <-> NTSC switch) and resync deadline.
    pub fn set_frame_duration(&mut self, now: Instant, frame_duration: Duration) {
        self.next_deadline = now;
        self.frame_duration = frame_duration;
    }

    /// Resync deadline to `now` (e.g. after leaving unlimited-FPS mode).
    pub fn reset(&mut self, now: Instant) {
        self.next_deadline = now;
    }

    /// Advance the target deadline by one frame and return how long to sleep
    /// relative to `now`, or `None` if already past the deadline.
    /// If `now` is far behind (e.g. > 2 frames past deadline), clamp `next_deadline`
    /// to `now` to prevent runaway catch-up bursts.
    pub fn next_sleep(&mut self, now: Instant) -> Option<Duration> {
        self.next_deadline = self.next_deadline + self.frame_duration;

        if self.next_deadline > now {
            Some(self.next_deadline - now)
        } else {
            if now.saturating_duration_since(self.next_deadline) > self.frame_duration * 2 {
                self.next_deadline = now;
            }
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pal_and_ntsc_durations_match_hardware_rates() {
        let pal_fps = 1.0 / PAL_FRAME_DURATION.as_secs_f64();
        let ntsc_fps = 1.0 / NTSC_FRAME_DURATION.as_secs_f64();

        assert!((pal_fps - 50.1245).abs() < 0.01, "PAL FPS was {pal_fps}");
        assert!((ntsc_fps - 59.8261).abs() < 0.01, "NTSC FPS was {ntsc_fps}");
    }

    #[test]
    fn steady_frames_sleep_remaining_budget() {
        let t0 = Instant::now();
        let frame = Duration::from_millis(20);
        let mut pacer = FramePacer::new(t0, frame);

        // Frame 1 finishes in 3ms -> sleep 17ms to hit t0 + 20ms.
        assert_eq!(
            pacer.next_sleep(t0 + Duration::from_millis(3)),
            Some(Duration::from_millis(17))
        );

        // Frame 2 finishes at t0 + 23ms -> sleep 17ms to hit t0 + 40ms.
        assert_eq!(
            pacer.next_sleep(t0 + Duration::from_millis(23)),
            Some(Duration::from_millis(17))
        );
    }

    #[test]
    fn sleep_overshoot_is_absorbed_without_drift() {
        let t0 = Instant::now();
        let frame = Duration::from_millis(20);
        let mut pacer = FramePacer::new(t0, frame);

        // Frame 1 finishes at t0 + 2ms -> requests 18ms sleep (deadline = t0 + 20ms).
        assert_eq!(
            pacer.next_sleep(t0 + Duration::from_millis(2)),
            Some(Duration::from_millis(18))
        );

        // Suppose OS oversleeps by 4ms, so Frame 2 starts at t0 + 24ms and finishes at t0 + 26ms.
        // Deadline for Frame 2 is t0 + 40ms (NOT t0 + 44ms!), so sleep shrinks to 14ms.
        assert_eq!(
            pacer.next_sleep(t0 + Duration::from_millis(26)),
            Some(Duration::from_millis(14))
        );
    }

    #[test]
    fn brief_overrun_skips_sleep_and_recovers_on_next_frame() {
        let t0 = Instant::now();
        let frame = Duration::from_millis(20);
        let mut pacer = FramePacer::new(t0, frame);

        // Frame 1 took 25ms (5ms late) -> no sleep, deadline was t0 + 20ms.
        assert_eq!(pacer.next_sleep(t0 + Duration::from_millis(25)), None);

        // Frame 2 took 5ms (finishes at t0 + 30ms) -> next deadline is t0 + 40ms -> sleeps 10ms.
        assert_eq!(
            pacer.next_sleep(t0 + Duration::from_millis(30)),
            Some(Duration::from_millis(10))
        );
    }

    #[test]
    fn large_stall_clamps_deadline_to_prevent_fast_forward_burst() {
        let t0 = Instant::now();
        let frame = Duration::from_millis(20);
        let mut pacer = FramePacer::new(t0, frame);

        // Simulate a 500ms stall (e.g. file dialog or window drag).
        let after_stall = t0 + Duration::from_millis(500);
        assert_eq!(pacer.next_sleep(after_stall), None);

        // Immediately following frame takes 2ms -> must sleep ~18ms (NOT 0ms catch-up burst!).
        assert_eq!(
            pacer.next_sleep(after_stall + Duration::from_millis(2)),
            Some(Duration::from_millis(18))
        );
    }

    #[test]
    fn reset_and_set_frame_duration_resync_deadline() {
        let t0 = Instant::now();
        let mut pacer = FramePacer::new(t0, PAL_FRAME_DURATION);

        // After 1 second of unlimited FPS, reset at t1.
        let t1 = t0 + Duration::from_secs(1);
        pacer.reset(t1);
        assert_eq!(
            pacer.next_sleep(t1 + Duration::from_millis(1)),
            Some(PAL_FRAME_DURATION - Duration::from_millis(1))
        );

        // Switch to NTSC at t2.
        let t2 = t1 + Duration::from_millis(50);
        pacer.set_frame_duration(t2, NTSC_FRAME_DURATION);
        assert_eq!(
            pacer.next_sleep(t2 + Duration::from_millis(1)),
            Some(NTSC_FRAME_DURATION - Duration::from_millis(1))
        );
    }
}
