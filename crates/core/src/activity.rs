/// After startup, require two successive samples before changing visibility in either direction.
#[derive(Default)]
pub struct Fullscreen {
    hidden: bool,
    pending: bool,
}
impl Fullscreen {
    pub fn at_startup(covered: bool) -> Self {
        Self { hidden: covered, pending: false }
    }

    pub fn sample(&mut self, covered: bool) {
        if self.pending && covered != self.hidden {
            self.hidden = covered;
        }
        self.pending = covered != self.hidden;
    }
    pub fn hidden(&self) -> bool {
        self.hidden
    }
    pub fn covers(window: [i32; 4], screen: [i32; 4], shell: bool, maximized_with_caption: bool) -> bool {
        !shell
            && !maximized_with_caption
            && window[0] <= screen[0]
            && window[1] <= screen[1]
            && window[2] >= screen[2]
            && window[3] >= screen[3]
    }
}

/// Only anonymous input timestamps and mouse activity enter this detector.
#[derive(Default)]
pub struct InputActivity {
    last: Option<u32>,
    quiet: f64,
    since: Option<f64>,
    changes: u8,
}
impl InputActivity {
    /// Read the anonymous timestamp lazily. Disabled and blocked modes never query the system.
    pub fn typing(
        &mut self,
        dt: f64,
        enabled: bool,
        mouse: &crate::MouseSample,
        read: impl FnOnce() -> (Option<u32>, bool),
    ) -> bool {
        if !enabled {
            *self = Self::default();
            return false;
        }
        let (stamp, pointer_event) = read();
        self.sample(
            dt,
            stamp,
            pointer_event
                || mouse.left
                || mouse.right
                || mouse.other
                || mouse.left_clicks > 0
                || mouse.right_clicks > 0
                || mouse.other_clicks > 0
                || mouse.scroll != 0.,
        )
    }

    fn sample(&mut self, dt: f64, stamp: Option<u32>, mouse: bool) -> bool {
        let changed = self.last.zip(stamp).is_some_and(|(a, b)| a != b);
        self.last = stamp;
        self.quiet += dt;
        self.since = self.since.map(|age| age + dt);
        if mouse || stamp.is_none() {
            self.quiet = 0.;
            self.since = None;
            self.changes = 0;
        } else if changed && self.quiet > 0.08 {
            // Three keys can produce six changes (down and up). No key data is available.
            self.changes = if self.since.is_some_and(|age| age < 0.9) { self.changes.saturating_add(1) } else { 1 };
            self.since = Some(0.);
        }
        self.changes >= 7 && self.since.is_some_and(|age| age < 0.9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_applies_immediately_then_requires_confirmation() {
        for covered in [true, false] {
            let mut f = Fullscreen::at_startup(covered);
            assert_eq!(f.hidden(), covered);
            for sample in [!covered, covered, !covered] {
                f.sample(sample);
                assert_eq!(f.hidden(), covered);
            }
            f.sample(!covered);
            assert_eq!(f.hidden(), !covered);
        }
    }

    #[test]
    fn coverage_and_focus_changes() {
        let screen = [-1920, 0, 0, 1080];
        assert!(Fullscreen::covers(screen, screen, false, false));
        assert!(Fullscreen::covers([-1921, -1, 1, 1081], screen, false, false));
        assert!(!Fullscreen::covers(screen, screen, true, false));
        assert!(!Fullscreen::covers(screen, screen, false, true));
        assert!(!Fullscreen::covers([-1920, 0, 0, 1040], screen, false, false));
        assert!(!Fullscreen::covers([0, 0, 1920, 1080], screen, false, false));
        let mut f = Fullscreen::default();
        for covered in [true, false, true] {
            f.sample(covered);
            assert!(!f.hidden());
        }
        for covered in [true, false, true, false] {
            f.sample(covered);
            assert!(f.hidden());
        }
        f.sample(false);
        assert!(!f.hidden());
    }
    #[test]
    fn disabled_never_polls_and_mouse_input_never_counts() {
        use crate::MouseSample;
        let mut a = InputActivity::default();
        assert!(!a.typing(0.1, false, &MouseSample::default(), || panic!("polled while off")));
        for mouse in [
            MouseSample { left_clicks: 1, ..Default::default() },
            MouseSample { right_clicks: 1, ..Default::default() },
            MouseSample { other_clicks: 1, ..Default::default() },
            MouseSample { left: true, ..Default::default() },
            MouseSample { scroll: -1., ..Default::default() },
        ] {
            for i in 0..5 {
                assert!(!a.typing(0.1, true, &mouse, || (Some(i), false)));
            }
        }
    }
    #[test]
    fn single_keys_and_shortcuts_never_start_typing() {
        for hold in [3, 5, 7] {
            for keys in 1..=3 {
                let mut a = InputActivity::default();
                let mut stamp = 0;
                for frame in 0..100 {
                    // One timestamp change per press and one per release, in reverse order.
                    if (0..keys).any(|i| frame == 10 + i || frame == 10 + hold + keys - 1 - i) {
                        stamp += 1;
                    }
                    assert!(!a.sample(1. / 60., Some(stamp), false), "{keys} keys, held {hold} frames");
                }
            }
        }
    }

    #[test]
    fn normal_and_slow_typing_survive_releases_until_mouse_or_timeout() {
        for period in [9, 40] {
            let mut a = InputActivity::default();
            let mut stamp = 0;
            for frame in 0..(5 * period) {
                if frame % period == 0 || frame % period == 4 {
                    stamp += 1;
                }
                let typing = a.sample(1. / 60., Some(stamp), false);
                if frame >= 4 * period {
                    assert!(typing);
                }
            }
            assert!(!a.sample(1., Some(stamp), false));
            for i in 1..=7 {
                assert_eq!(a.sample(0.1, Some(stamp + i), false), i == 7);
            }
            assert!(!a.sample(0.01, Some(stamp + 8), true));
            assert!(!a.sample(0.01, Some(stamp + 9), false));
        }
    }
}
