//! Desktop coordinates are physical pixels. A stamp never follows later DPI changes.
use cat_core::{sole_shape_for_footwear, FootprintLibrary, FootprintMark, PawStamp, TrackSurface};
use cat_settings::{Settings, Track};
use std::sync::Arc;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Rect, Transform};

#[derive(Clone, Debug)]
pub struct Stamp {
    pub seconds: u8,
    pub shape_id: String,
    pub paw: Arc<PawStamp>,
    pub surface: Arc<TrackSurface>,
    pub at: [i32; 2],
    pub angle: f32,
    pub scale: f32,
    pub strength: f32,
    pub speck: bool,
}

impl Stamp {
    pub fn bitmap(&self, dry: u8) -> Pixmap {
        let k = self.scale * self.paw.size;
        let n = (26. * k).ceil().clamp(8., 192.) as u32;
        let mut img = Pixmap::new(n, n).unwrap();
        let center = n as f32 / 2.;
        let mut path = PathBuilder::new();
        for mark in &self.paw.marks {
            match mark {
                FootprintMark::Oval { center: [x, y], radii: [w, h] } => {
                    if let Some(rect) = Rect::from_xywh(x - w, y - h, w * 2., h * 2.) {
                        path.push_oval(rect);
                    }
                }
                FootprintMark::Polygon(pts) => {
                    if let Some((&[x0, y0], rest)) = pts.split_first() {
                        path.move_to(x0, y0);
                        for &[x, y] in rest {
                            path.line_to(x, y);
                        }
                        path.close();
                    }
                }
            }
        }
        if self.speck {
            for &[x, y, r] in &self.surface.specks {
                path.push_circle(x, y, r);
            }
        }
        let Some(path) = path.finish() else { return img };
        let (sin, cos) = self.angle.sin_cos();
        for layer in &self.surface.layers {
            let [r, g, b, a] = layer.color;
            let mut paint = Paint::default();
            paint.set_color_rgba8(r, g, b, a);
            let s = (k.min(192. / 26.)) * (1. - dry as f32 * self.surface.dry_shrink) * layer.scale;
            let tr = Transform::from_row(cos * s, sin * s, -sin * s, cos * s, center, center + layer.dy * s);
            img.fill_path(&path, &paint, FillRule::Winding, tr, None);
        }
        img
    }
}

// Four paws × 2.6 walking cycles/s × 30 s plus rounding margin.
pub const LIMIT: usize = 320;
pub fn make_room<T>(items: &mut Vec<T>) -> Option<T> {
    (items.len() == LIMIT).then(|| items.remove(0))
}

#[derive(Default)]
pub struct Steps {
    last: Option<[f64; 2]>,
    airborne: [bool; 4],
    count: u32,
    distance: f64,
}

impl Steps {
    #[allow(clippy::too_many_arguments)]
    pub fn sample(
        &mut self,
        settings: &Settings,
        footprints: &FootprintLibrary,
        body: &cat_core::Puppet,
        state: &cat_core::State,
        at: [f64; 2],
        scale: f64,
        mut emit: impl FnMut(Stamp),
    ) {
        use cat_core::{Act, Puppet};
        let surface = match &settings.track {
            Track::Off => None,
            other => footprints.surface(other.as_str()).cloned(),
        };
        let Some(surface) = surface else {
            *self = Self::default();
            return;
        };
        if !matches!(state.act, Act::Walk | Act::Run) {
            *self = Self::default();
            return;
        }
        let Some([x, y]) = self.last.replace(at) else { return };
        let (dx, dy) = (at[0] - x, at[1] - y);
        let d = dx.hypot(dy) / scale;
        if d > 96. || d < 0.001 {
            self.airborne = [false; 4];
            self.distance = 0.;
            return;
        }
        let angle = dy.atan2(dx) as f32 + std::f32::consts::FRAC_PI_2;
        let seconds = settings.track_seconds_for(&surface.id, surface.default_seconds);
        let mut place = |shape_id: &str, rear: bool, x: f32, y: f32| {
            let (resolved_id, paw) = footprints.paw_for(shape_id, rear);
            let point = [
                (at[0].round() + f64::from(x) * scale).round() as i32,
                (at[1].round() - f64::from(y) * scale).round() as i32,
            ];
            self.count += 1;
            let strength = if surface.fade_per_step > 0.0 {
                (1. - self.count as f32 * surface.fade_per_step).max(surface.min_strength)
            } else {
                1.
            };
            let speck = surface.speck_every > 0 && self.count % u32::from(surface.speck_every) == 1;
            emit(Stamp {
                seconds,
                shape_id: resolved_id,
                paw,
                surface: surface.clone(),
                at: point,
                angle,
                scale: scale as f32,
                strength,
                speck,
            });
        };
        match body {
            Puppet::Quadruped(q) => {
                for (i, [x, y, h]) in q.contacts(state).into_iter().enumerate() {
                    if h > 2. {
                        self.airborne[i] = true;
                    }
                    if h <= 0.65 && std::mem::take(&mut self.airborne[i]) {
                        match q.footwear.as_deref() {
                            Some(shoe) => place(sole_shape_for_footwear(shoe), false, x, y),
                            None => place(&q.spec.footprint, i >= 2, x, y),
                        }
                    }
                }
            }
            Puppet::Biped(b) => {
                for (i, [x, y, h]) in b.contacts(state).into_iter().enumerate() {
                    if h > 2. {
                        self.airborne[i] = true;
                    }
                    if h <= 0.65 && std::mem::take(&mut self.airborne[i]) {
                        match b.footwear.as_deref() {
                            Some(shoe) => place(sole_shape_for_footwear(shoe), false, x, y),
                            None => place(&b.spec.footprint, false, x, y),
                        }
                    }
                }
            }
            Puppet::Picture(..) => {
                self.distance += d;
                if self.distance >= 19. {
                    self.distance %= 19.;
                    place("dot", false, 0., 0.);
                }
            }
        }
    }
}

impl Stamp {
    /// Only checked on contact. Do not stack another window on a still-visible
    /// mark when the animal follows the same route or lands in its own tracks.
    pub fn covers(&self, next: &Stamp, age: f32) -> bool {
        if self.surface.id != next.surface.id
            || self.seconds != next.seconds
            || self.shape_id != next.shape_id
            || self.scale != next.scale
            || age >= self.seconds as f32 * 0.85
        {
            return false;
        }
        let dx = self.at[0] as f64 - next.at[0] as f64;
        let dy = self.at[1] as f64 - next.at[1] as f64;
        let radius = 14. * f64::from(self.scale * self.paw.size);
        dx * dx + dy * dy < radius * radius
    }

    // Only alpha changes while filling in. Water also contracts in steps.
    pub fn appearance(&self, age: f32, newer: usize) -> Option<(u8, u8)> {
        let t = age / f32::from(self.seconds);
        if t >= 1. || newer >= LIMIT {
            return None;
        }
        let opacity = (age / 0.1).min(1.) * ((1. - t) * 2.).min(1.) * ((LIMIT - newer) as f32 / 12.).min(1.);
        let dry = if self.surface.dry_steps > 1 {
            (f32::from(self.surface.dry_steps) * t) as u8
        } else {
            0
        };
        Some((((self.strength * opacity * 51.).round() as u8) * 5, dry))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cat_core::{builtins, Act, Drawing, Puppet, State, ORIGIN};

    fn make_stamp(shape: &str, rear: bool, surface: &str, seconds: u8, scale: f32, speck: bool) -> Stamp {
        let lib = FootprintLibrary::builtin();
        let (shape_id, paw) = lib.paw_for(shape, rear);
        let surface = lib.surface(surface).unwrap().clone();
        Stamp { seconds, shape_id, paw, surface, at: [0; 2], angle: 0., scale, strength: 1., speck }
    }

    #[test]
    fn old_settings_and_static_budget() {
        let saved: cat_settings::Settings = serde_json::from_str(r#"{"enabled":true}"#).unwrap();
        assert_eq!(saved.track, Track::Off);
        assert_eq!(saved.track_seconds, [8, 4, 10]);
        for (style, life) in [("snow", 8.), ("wet", 4.), ("mud", 10.)] {
            let stamp = make_stamp("bear", false, style, life as u8, 20., true);
            assert_eq!(stamp.appearance(life, 0), None);
            assert_eq!(stamp.appearance(1., LIMIT), None);
            assert!(stamp.appearance(1., LIMIT - 1).unwrap().0 < 25);
            assert_eq!(stamp.appearance(0.2, 0), stamp.appearance(0.3, 0));
            assert!(stamp.bitmap(0).width() <= 192);
            let mut prev = None;
            let mut rasters = 0;
            for i in 0..1440 {
                if let Some((_, dry)) = stamp.appearance(i as f32 / 144., 0) {
                    if prev != Some(dry) {
                        rasters += 1;
                        prev = Some(dry);
                    }
                }
            }
            assert_eq!(rasters, if style == "wet" { 8 } else { 1 });
        }
    }

    #[test]
    fn prints_match_rendered_paws() {
        let lib = FootprintLibrary::builtin();
        for c in builtins() {
            let mut puppet = Puppet::new(&c);
            for style in [Track::Snow, Track::Wet, Track::Mud] {
                let mut settings = Settings::default();
                settings.track = style.clone();
                for act in [Act::Walk, Act::Run] {
                    for dpi in [1., 1.5, 2.] {
                        let mut steps = Steps::default();
                        let mut hits = 0;
                        let scale = dpi * c.anchor.scale as f64;
                        for f in 0..81 {
                            let mut state = State::still(act, 0., -0.65, 1.);
                            state.phase = f as f32 / 40.;
                            puppet.snap(&state);
                            let stride = if act == Act::Run { 8. } else { 4. };
                            let at = [-800. + f as f64 * stride, -400. + f as f64 * stride * 0.5];
                            steps.sample(&settings, lib, &puppet, &state, at, scale, |s| {
                                hits += 1;
                                assert_eq!(s.surface.id, style.as_str());
                                let Drawing::Rig(r) = puppet.draw(&state) else { panic!() };
                                // Invert the view projection independently using the rendered paw segments.
                                assert!(
                                    r.prims.iter().filter(|p| p.info[0] == 7.).any(|p| {
                                        let x = (p.a[0] + p.b[0]) * 0.5 - ORIGIN.0;
                                        let y = (p.a[1] + p.b[1]) * 0.5 - ORIGIN.1;
                                        let z = (p.a[2] + p.b[2]) * 0.5;
                                        let ground = (y * 0.42 - z * 0.9075) / (0.42 * 0.42 + 0.9075 * 0.9075) * 0.42;
                                        (at[0] + x as f64 * scale - s.at[0] as f64).abs() < 0.51
                                            && (at[1] - ground as f64 * scale - s.at[1] as f64).abs() < 0.51
                                            && y * 0.9075 + z * 0.42 < 6.7
                                    }),
                                    "{} {act:?} {f}",
                                    c.id
                                );
                            });
                        }
                        assert!(hits >= 4, "{} {act:?} {hits}", c.id);
                        for mode in [Track::Off, style.clone()] {
                            settings.track = mode;
                            for act in [Act::Idle, Act::Sleep, Act::Drag, Act::Walk, Act::Run] {
                                for x in [0., 0., 5000., 5000.] {
                                    steps.sample(
                                        &settings,
                                        lib,
                                        &puppet,
                                        &State::still(act, 0., 0., 1.),
                                        [x, 0.],
                                        scale,
                                        |_| panic!("spurious contact"),
                                    );
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn animated_chase_and_style_switch() {
    use cat_core::{Act, Body, Puppet, State};
    let lib = FootprintLibrary::builtin();
    for c in cat_core::builtins() {
        let mut puppet = Puppet::new(&c);
        let mut steps = Steps::default();
        let mut prints = Vec::new();
        for (i, mode) in [Track::Snow, Track::Wet, Track::Mud, Track::Off].into_iter().enumerate() {
            let before = prints.len();
            let mut settings = Settings::default();
            settings.track = mode.clone();
            for frame in 0..120 {
                let f = i * 120 + frame;
                let mut s = State::still(Act::Run, 0., 0., 5.);
                s.phase = (f % 12) as f32 / 12.;
                puppet.tick(&s, 1. / 60.);
                steps.sample(&settings, lib, &puppet, &s, [f as f64 * 7., -50.], 1., |stamp| prints.push(stamp));
            }
            if mode == Track::Off {
                assert_eq!(before, prints.len());
            } else {
                assert!(prints.len() >= before + 8, "{} {mode:?} {}", c.id, prints.len() - before);
            }
            assert!(prints[before..].iter().all(|p| p.surface.id == mode.as_str()));
            assert_eq!(prints[0].surface.id, "snow");
        }
        assert!(prints.iter().all(|s| s.appearance(10., 0).is_none()));
    }
}

#[test]
fn duration_is_captured_at_contact_and_walk_fits_budget() {
    use cat_core::{Act, Body, Puppet, State};
    let lib = FootprintLibrary::builtin();
    let c = &cat_core::builtins()[0];
    for mode in [Track::Snow, Track::Wet, Track::Mud] {
        let mut settings = Settings::default();
        settings.track = mode;
        settings.set_track_seconds(30);
        let mut steps = Steps::default();
        let mut puppet = Puppet::new(c);
        let mut marks = Vec::new();
        for frame in 0..1800 {
            let mut s = State::still(Act::Walk, 0., 0., 2.6);
            s.phase = (frame as f32 * 2.6 / 60.).fract();
            puppet.tick(&s, 1. / 60.);
            if frame == 1740 {
                settings.set_track_seconds(2);
            }
            steps.sample(&settings, lib, &puppet, &s, [frame as f64 * 4., -300.], 1., |stamp| {
                assert!(make_room(&mut marks).is_none());
                marks.push(stamp);
            });
        }
        assert!(marks.len() > 100 && marks.len() <= LIMIT);
        let first = marks[0].clone();
        assert!(first.covers(&first, 20.));
        assert!(!first.covers(&first, 29.));
        assert!(!first.covers(&Stamp { seconds: 2, ..first.clone() }, 1.));
        assert!(!first.covers(&Stamp { at: [20000, 0], ..first.clone() }, 1.));
        assert!(first.appearance(29., 0).unwrap().0 > 0);
        assert_eq!(first.appearance(30., 0), None);
        assert_eq!(marks.last().unwrap().appearance(2., 0), None);
    }
    let mut marks = Vec::new();
    for i in 0usize..2000 {
        assert_eq!(make_room(&mut marks), i.checked_sub(LIMIT));
        marks.push(i);
        assert!(marks.len() <= LIMIT);
    }
}

#[test]
fn claws_and_character_defaults_at_native_size() {
    use cat_core::{Character, Look};
    let lib = FootprintLibrary::builtin();
    let mut doc = cat_core::builtins()[0].to_json();
    doc["id"] = "new-pet".into();
    for kind in [None, Some("dog"), Some("fox")] {
        if let Some(name) = kind {
            doc["footprint"] = name.into();
        } else {
            doc.as_object_mut().unwrap().remove("footprint");
        }
        let character = Character::parse("test", &serde_json::to_vec(&doc).unwrap(), |_| unreachable!()).unwrap();
        let Look::Quadruped(spec) = character.look else { panic!() };
        assert_eq!(
            spec.footprint,
            match kind {
                None => "cat",
                Some("dog") => "dog",
                _ => "fox",
            }
        );
        for style in ["snow", "wet", "mud"] {
            let (shape_id, paw) = lib.paw_for(&spec.footprint, false);
            let stamp = Stamp {
                shape_id,
                paw,
                surface: lib.surface(style).unwrap().clone(),
                seconds: 8,
                scale: 1.,
                angle: 0.,
                at: [0; 2],
                strength: 1.,
                speck: false,
            };
            let image = stamp.bitmap(0);
            // The short rounded tip reaches row 4 or 5, never the old sharp point above it.
            assert!(image.pixels()[..26 * 4].iter().all(|pixel| pixel.alpha() == 0));
            let tips = image.pixels()[..26 * 6].iter().filter(|pixel| pixel.alpha() > 80).count();
            if kind.is_some() {
                assert!(tips >= 2, "{kind:?} {style:?}: {tips}");
                let zoom = Stamp { scale: 4., ..stamp.clone() }.bitmap(0);
                let width = if kind == Some("fox") { 0.77 } else { 1.08 };
                for side in [-width, width] {
                    for (toe, row) in [(1.95, 34), (5., 46)] {
                        let x = (52. + 4. * side * toe) as usize;
                        let column = zoom.pixels().chunks_exact(104).take(row).map(|line| line[x].alpha());
                        // No transparent gap from the first covered pixel to the pad centre.
                        assert!(column.skip_while(|a| *a < 64).all(|a| a >= 64));
                    }
                }
            } else {
                assert_eq!(tips, 0);
            }
        }
    }
}

#[test]
fn content_pack_five_characters_footprints_match_paws() {
    use cat_core::{load_dir, Act, Drawing, Puppet, State, ORIGIN};
    let lib = FootprintLibrary::builtin();
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../content/characters");
    let (chars, bad) = load_dir(&dir).unwrap();
    assert!(bad.is_empty(), "{bad:?}");
    assert_eq!(chars.len(), 5);
    let expected = [
        ("beaver", "web"),
        ("shark", "dot"),
        ("crocodile", "web"),
        ("panda", "bear"),
        ("cabbage-dog", "dog"),
    ];
    for (id, want_shape) in expected {
        let c = chars.iter().find(|c| c.id == id).unwrap();
        let mut puppet = Puppet::new(c);
        for style in [Track::Snow, Track::Wet, Track::Mud] {
            let mut settings = Settings::default();
            settings.track = style.clone();
            for act in [Act::Walk, Act::Run] {
                let mut steps = Steps::default();
                let mut hits = 0usize;
                let scale = f64::from(c.anchor.scale);
                for f in 0..81 {
                    let mut state = State::still(act, 0., -0.65, 1.);
                    state.phase = f as f32 / 40.;
                    puppet.snap(&state);
                    let stride = if act == Act::Run { 8. } else { 4. };
                    let at = [-800. + f as f64 * stride, -400. + f as f64 * stride * 0.5];
                    steps.sample(&settings, lib, &puppet, &state, at, scale, |s| {
                        hits += 1;
                        assert_eq!(s.shape_id, want_shape, "{id} 脚印形状不符");
                        assert_eq!(s.surface.id, style.as_str());
                        let Drawing::Rig(r) = puppet.draw(&state) else { panic!() };
                        assert!(
                            r.prims.iter().filter(|p| p.info[0] == 7.).any(|p| {
                                let x = (p.a[0] + p.b[0]) * 0.5 - ORIGIN.0;
                                let y = (p.a[1] + p.b[1]) * 0.5 - ORIGIN.1;
                                let z = (p.a[2] + p.b[2]) * 0.5;
                                let ground = (y * 0.42 - z * 0.9075) / (0.42 * 0.42 + 0.9075 * 0.9075) * 0.42;
                                (at[0] + x as f64 * scale - s.at[0] as f64).abs() < 0.51
                                    && (at[1] - ground as f64 * scale - s.at[1] as f64).abs() < 0.51
                                    && y * 0.9075 + z * 0.42 < 6.7
                            }),
                            "{id} {act:?} #{f}"
                        );
                    });
                }
                assert!(hits >= 4, "{id} {act:?} {style:?} 脚印过少：{hits}");
            }
        }
    }
}
