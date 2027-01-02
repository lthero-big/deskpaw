/// Hide immediately. Require two consecutive clear samples before showing again.
#[derive(Default)]
pub struct Fullscreen(u8);
impl Fullscreen {
    pub fn sample(&mut self, covered: bool) {
        self.0 = if covered { 2 } else { self.0.saturating_sub(1) };
    }
    pub fn hidden(&self) -> bool {
        self.0 != 0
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
    consecutive: bool,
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
            self.consecutive = false;
        } else if changed && self.quiet > 0.08 {
            self.consecutive = self.since.is_some_and(|age| age < 0.7);
            self.since = Some(0.);
        }
        self.consecutive && self.since.is_some_and(|age| age < 0.9)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    fn mouse_and_timeout_cancel_bursts() {
        let mut a = InputActivity::default();
        for i in 0..10 {
            assert!(!a.sample(0.1, Some(i), true));
        }
        assert!(!a.sample(0.1, Some(10), false));
        assert!(a.sample(0.1, Some(11), false));
        assert!(a.sample(0.4, Some(11), false));
        assert!(!a.sample(0.6, Some(11), false));
        assert!(!a.sample(0.1, Some(12), false));
        assert!(a.sample(0.1, Some(13), false));
        assert!(!a.sample(0.01, Some(14), true));
        assert!(!a.sample(0.01, Some(15), false));
    }
}
