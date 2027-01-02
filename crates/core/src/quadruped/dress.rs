//! 把服装拼到四足骨骼上。

use super::{
    rig::{rgb, CoatPaint, Drape, Extra, HoodPaint, Paint, Part, Rig, UP},
    EarShape, QuadrupedSpec, Rgb,
};
use crate::{math::*, CoatMode, DrapeAnchor, Facing, Garment, Limb, Shape, Slot};

/// `dress` 返回的着装着色参数（染色、头套、连续上衣、解析垂坠面）。
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct DressedOut {
    pub paint: [Paint; 14],
    pub hood: HoodPaint,
    pub coat: [CoatPaint; 2],
    pub drapes: [Drape; 2],
}

/// 身上的服装和选定的颜色，按部位的顺序排列。
#[derive(Clone, Debug, Default)]
pub(super) struct Dressed {
    items: Vec<(Slot, Vec<Shape>, [Rgb; 2], bool)>,
    pub cloak: bool,
}

impl Dressed {
    pub fn new(on: &[(&Garment, [Rgb; 2])]) -> Self {
        let cloak = on.iter().any(|(g, _)| {
            g.slot == Slot::Back
                && g.shapes.iter().any(|shape| matches!(shape, Shape::Drape { anchor: DrapeAnchor::Cloak, .. }))
        });
        let items = on.iter().map(|(g, colors)| (g.slot, g.shapes.clone(), *colors, g.hides_ears)).collect();
        Self { items, cloak }
    }
    pub fn hides_ears(&self) -> bool {
        self.items.iter().any(|(_, _, _, hides)| *hides)
    }
    pub fn has_slot(&self, slot: Slot) -> bool {
        self.items.iter().any(|(s, _, _, _)| *s == slot)
    }
}

/// 一个部位在身上的位置：服装里的坐标怎么变成骨骼坐标。
struct Mount {
    origin: V3,
    /// 圆环的中心。脖子的坐标从表面算起，圆环却要绕着中间。
    center: V3,
    /// 前、左、上。
    axes: [V3; 3],
    scale: f32,
    /// 形状粗细的比例。
    thick: f32,
    /// 圆环半径的比例。
    ring: f32,
    /// 圆环从左边开始画，而不是从前面。
    from_left: bool,
    /// 宽脸（`head_width > 1`）眼镜腿向耳侧外展的附加宽度；默认 0 时与原公式逐比特一致。
    flare: f32,
    /// 眼镜在侧面与背面时将背向镜头的一侧镜框/鼻梁平滑收进头内，避免翘出头部轮廓。
    occlude_back: bool,
}

impl Mount {
    fn offset(&self, [f, l, u]: [f32; 3], scale: f32) -> V3 {
        (self.axes[0] * f + self.axes[1] * l + self.axes[2] * u) * scale
    }
    fn at(&self, [f, l, u]: [f32; 3]) -> V3 {
        let l = if self.flare > 0.0 && l.abs() > 1e-4 {
            let back = ((16.0 - f) / 12.0).clamp(0.0, 1.0);
            l + l.signum() * self.flare * back
        } else {
            l
        };
        self.origin + self.offset([f, l, u], self.scale)
    }
}

impl Rig<'_> {
    pub fn dress(
        &mut self,
        worn: &Dressed,
        spec: &QuadrupedSpec,
        hip_r: f32,
        chest_r: f32,
        time: f32,
    ) -> DressedOut {
        let mut out = DressedOut::default();
        for (slot, shapes, colors, hides_ears) in &worn.items {
            let is_glasses = *slot == Slot::Eyes
                && shapes
                    .iter()
                    .any(|s| matches!(s, Shape::Ring { .. } | Shape::Capsule { mirror: true, .. }));
            for m in self.mounts(*slot, *hides_ears, is_glasses, spec, hip_r, chest_r) {
                for s in shapes {
                    self.shape(&m, s, colors, *slot == Slot::Back, time);
                }
            }
            for s in shapes {
                match *s {
                    Shape::Paint { on, from, to, stripes, color } => {
                        let part = match on {
                            Limb::Torso => Part::Body,
                            Limb::Neck => Part::Neck,
                            Limb::UpperArm => Part::Foreleg,
                            Limb::Forearm => Part::Forelow,
                            Limb::Thigh => Part::Hindleg,
                            Limb::Shin => Part::Hindlow,
                        };
                        out.paint[part as usize + if *slot == Slot::Feet { 7 } else { 0 }] = Paint {
                            color: rgb(colors[color], 1.0),
                            stripe: rgb(colors[1], stripes),
                            range: [from, to, 0.0, 0.0],
                        };
                    }
                    Shape::Hood { face_center, face_size, min_front, trim_width, color } => {
                        out.hood = HoodPaint {
                            color: rgb(colors[color], 1.0),
                            trim: rgb(colors[1 - color], trim_width),
                            open: [face_center[0], face_center[1], face_size[0], face_size[1]],
                            extra: [min_front, 0.0, 0.0, 0.0],
                        };
                    }
                    Shape::Coat { mode, from, to, up_range, trim_width, color } => {
                        let idx = if *slot == Slot::Back { 1 } else { 0 };
                        let mode_w = match mode {
                            CoatMode::Tunic => 1.0,
                            CoatMode::Apron => 2.0,
                        };
                        out.coat[idx] = CoatPaint {
                            color: rgb(colors[color], mode_w),
                            trim: rgb(colors[1 - color], trim_width),
                            range: [from, to, up_range[0], up_range[1]],
                        };
                    }
                    Shape::Drape {
                        anchor,
                        top,
                        bot,
                        radii,
                        aspect,
                        open,
                        pleats,
                        scallop,
                        trim_width,
                        collar_close,
                        collar_trim,
                        clasp_size,
                        sway,
                        color,
                    } => {
                        let idx = if *slot == Slot::Back { 1 } else { 0 };
                        out.drapes[idx] = self.build_drape(
                            anchor,
                            top,
                            bot,
                            radii,
                            aspect,
                            open,
                            pleats,
                            scallop,
                            trim_width,
                            collar_close,
                            collar_trim,
                            clasp_size,
                            sway,
                            colors,
                            color,
                            spec,
                            hip_r,
                            chest_r,
                            time,
                        );
                    }
                    Shape::Capsule { .. } | Shape::Ring { .. } => {}
                }
            }
        }
        out
    }

    #[allow(clippy::too_many_arguments)]
    fn build_drape(
        &self,
        anchor: DrapeAnchor,
        top: [f32; 3],
        bot: [f32; 3],
        radii: [f32; 2],
        aspect: f32,
        open: f32,
        pleats: f32,
        scallop: f32,
        trim_width: f32,
        collar_close: f32,
        collar_trim: f32,
        clasp_size: f32,
        sway: f32,
        colors: &[Rgb; 2],
        color: usize,
        spec: &QuadrupedSpec,
        hip_r: f32,
        chest_r: f32,
        time: f32,
    ) -> Drape {
        let pose = self.pose;
        let bl = spec.body_length;
        let chub = spec.chub;
        let fluff_r = 1.0 + 0.08 * spec.fluff;
        let sway_y = sin(time * 2.4) * sway;
        let (top_w, mut bot_w, r_scale) = match anchor {
            DrapeAnchor::Skirt => {
                // 后开前半围裙（open < -0.01）略靠前锚定，使前片顺胸前直接落到裙摆，不被前腿隔断。
                let anchor_t = if open < -0.01 { 0.52 } else { 0.35 };
                let waist = V3::mix(pose.hip, pose.chest, anchor_t);
                let top_w = waist + v3(top[0] * bl * chub, top[1] * chub, top[2] * chub);
                let bot_w = waist + v3(bot[0] * bl * chub, bot[1] * chub + sway_y, bot[2] * chub);
                (top_w, bot_w, chub * fluff_r)
            }
            DrapeAnchor::Cloak => {
                let body_top = (pose.hip.z + hip_r).max(pose.chest.z + chest_r);
                let upright = ((pose.head.z - pose.chest.z) / 24.0).clamp(0.0, 1.0);
                // 趴伏时也始终高于背部最高点，防止萨摩耶蓬松肩背穿出破洞。
                let min_clear = 1.15f32.max(top[2]);
                let z_off = (1.15 + (min_clear - 1.15) * upright) * chub;
                // 坐姿躯干竖起时领口略后收，避免与宽脸下巴发生深度穿插红点。
                let sit_back = (pose.chest.z - pose.hip.z - 8.0).clamp(0.0, 18.0) * 0.22;
                // 深鞠躬时领口随肩线后移，避免耳尖和头顶从领面穿出。
                let bow_back = (pose.hip.z - pose.chest.z - 10.0).clamp(0.0, 8.0) * 2.8;
                let top_w = v3(
                    pose.chest.x + top[0] * bl * chub - sit_back - bow_back,
                    top[1] * chub,
                    body_top + z_off,
                );
                let tuck_k = 1.0 - 0.45 * pose.tuck;
                let bot_w = v3(
                    pose.hip.x + bot[0] * bl * chub * tuck_k,
                    bot[1] * chub + sway_y,
                    pose.hip.z + bot[2] * chub * tuck_k,
                );
                let loft = (0.95 + 0.05 * upright) * (1.0 - 0.18 * pose.tuck);
                (top_w, bot_w, chub.max(self.hs) * fluff_r * loft)
            }
        };
        if !self.rolling {
            bot_w.z = bot_w.z.max(6.0);
        }
        // 避免趴伏或翻滚时圆台压扁到零高度导致着色器退化。
        if top_w.z - bot_w.z < 8.0 {
            bot_w.z = top_w.z - 8.0;
        }
        let eff_aspect = aspect * bl.sqrt();
        let (r_top, r_bot) = (radii[0] * r_scale, radii[1] * r_scale);
        let tp = self.project_pt(top_w);
        let bp = self.project_pt(bot_w);
        let gt = self.project_ground(top_w);
        let gb = self.project_ground(bot_w);
        let fwd = self.view_dir(v3(1.0, 0.0, 0.0));
        let left = self.view_dir(v3(0.0, 1.0, 0.0));
        Drape {
            top: tp.with(r_top),
            bot: bp.with(r_bot),
            fwd: fwd.with(eff_aspect),
            left: left.with(open),
            color: rgb(colors[color], pleats),
            trim: rgb(colors[1 - color], trim_width),
            style: [scallop, collar_close, collar_trim, clasp_size],
            sh: [gt.x, gt.y, gb.x, gb.y],
        }
    }

    fn mounts(
        &self,
        slot: Slot,
        hides_ears: bool,
        is_glasses: bool,
        spec: &QuadrupedSpec,
        hip_r: f32,
        chest_r: f32,
    ) -> Vec<Mount> {
        let pose = self.pose;
        let left = v3(0.0, 1.0, 0.0);
        match slot {
            Slot::Head if hides_ears => {
                let hw = (spec.head_width - 1.0).max(0.0);
                let s = self.hs * (1.0 + 0.08 * spec.fluff);
                let wide = 1.0 + 0.85 * hw;
                vec![Mount {
                    origin: pose.head,
                    center: pose.head,
                    axes: [self.f, self.l * wide, self.u],
                    scale: s,
                    thick: spec.head * (1.0 + 0.08 * spec.fluff),
                    ring: s,
                    from_left: true,
                    flare: 0.0,
                    occlude_back: false,
                }]
            }
            Slot::Head => {
                let shift = self.u * ((1.4 * spec.fluff + 5.2 * spec.crown_puff) * self.hs);
                vec![Mount {
                    origin: pose.head + shift,
                    center: pose.head + shift,
                    axes: [self.f, self.l, self.u],
                    scale: self.hs,
                    thick: spec.head,
                    ring: self.hs,
                    from_left: true,
                    flare: 0.0,
                    occlude_back: false,
                }]
            }
            Slot::Eyes => {
                let hw = (spec.head_width - 1.0).max(0.0);
                let shift = self.f * ((1.2 * spec.fluff + 1.8 * hw) * self.hs);
                let wide = 1.0 + 0.42 * hw;
                vec![Mount {
                    origin: pose.head + shift,
                    center: pose.head + shift,
                    axes: [self.f, self.l * wide, self.u],
                    scale: self.hs,
                    thick: spec.head,
                    ring: self.hs,
                    from_left: true,
                    flare: 4.6 * hw,
                    occlude_back: is_glasses,
                }]
            }
            Slot::Ears => {
                let s = self.hs * (1.0 + 0.09 * spec.fluff + 0.14 * spec.crown_puff);
                let hw = 1.0 + (spec.head_width - 1.0) * 0.95;
                // 无耳且宽头（head_width > 1）的头部胶囊顶缘比标准头低约 3.6*hs；仅对该组合微调耳饰高度，不改动任何其他角色。
                let drop = if spec.ears.shape == EarShape::None && spec.head_width > 1.0 {
                    self.u * (-3.0 * self.hs)
                } else {
                    v3(0.0, 0.0, 0.0)
                };
                vec![Mount {
                    origin: pose.head + drop,
                    center: pose.head + drop,
                    axes: [self.f, self.l * hw, self.u],
                    scale: s,
                    thick: spec.head,
                    ring: s,
                    from_left: true,
                    flare: 0.0,
                    occlude_back: false,
                }]
            }
            Slot::Neck => {
                let center = V3::mix(pose.chest, pose.head, 0.42);
                let up = (pose.head - pose.chest).unit();
                let front = (v3(up.z, 0.0, -up.x) + v3(0.001, 0.0, 0.0)).unit();
                let r = 12.6 * spec.chub.max(self.hs * (1.0 + 0.22 * spec.fluff));
                vec![Mount {
                    origin: center + front * r,
                    center,
                    axes: [front, left, up],
                    scale: 1.0,
                    thick: 1.0,
                    ring: r,
                    from_left: false,
                    flare: 0.0,
                    occlude_back: false,
                }]
            }
            Slot::Body | Slot::Back => {
                let front = (pose.chest - pose.hip).unit();
                let up = V3::cross(front, left).unit();
                let origin = V3::mix(pose.hip, pose.chest, 0.5) + up * ((hip_r + chest_r) * 0.5);
                vec![Mount {
                    origin,
                    center: origin,
                    axes: [front * spec.body_length, left, up],
                    scale: spec.chub,
                    thick: spec.chub,
                    ring: spec.chub,
                    from_left: false,
                    flare: 0.0,
                    occlude_back: false,
                }]
            }
            Slot::Feet => [pose.fl, pose.fr, pose.hl, pose.hr]
                .map(|paw| Mount {
                    origin: paw,
                    center: paw,
                    axes: [v3(1.0, 0.0, 0.0), left, v3(0.0, 0.0, 1.0)],
                    scale: 1.0,
                    thick: 1.0,
                    ring: 1.0,
                    from_left: false,
                    flare: 0.0,
                    occlude_back: false,
                })
                .into(),
        }
    }

    /// 眼镜在侧面与背面时将背向镜头一侧的镜框/镜片/鼻梁平滑收入头球内，防止远侧镜框翘出头的轮廓；
    /// 正面与斜前视角保持零改动。
    fn tuck_backfacing(&self, p: V3, r: f32, m: &Mount, side: f32) -> (V3, f32) {
        if !m.occlude_back {
            return (p, r);
        }
        let head_c = self.pose.head;
        let rel = p - head_c;
        let len = rel.length();
        if len < 1e-3 {
            return (p, r);
        }
        let dir = rel * (1.0 / len);
        let hide = if side.abs() < 0.1 {
            let face_facing = self.view_dir(self.f).z;
            smooth((0.50 - face_facing) / 0.18)
        } else {
            let eye_dir = (self.f * 0.90 + self.l * (side * 0.43)).unit();
            let eye_facing = self.view_dir(eye_dir).z;
            smooth((0.18 - eye_facing) / 0.24)
        };
        if hide <= 1e-4 {
            return (p, r);
        }
        let tucked = V3::mix(p, head_c + dir * (len * 0.30), hide);
        (tucked, r * (1.0 - 0.70 * hide))
    }

    fn shape(&mut self, m: &Mount, s: &Shape, colors: &[Rgb; 2], trails: bool, time: f32) {
        let look =
            |color: usize| (if color == 0 { Part::Cloth } else { Part::Trim }, Extra { color: colors[color], ..UP });
        let sides = |mirror: bool| if mirror { &[1.0f32, -1.0][..] } else { &[1.0][..] };
        match *s {
            Shape::Capsule { from, to, radii, sway, blend, mirror, color, fixed_color } => {
                let (part, e) = match fixed_color {
                    Some(rgb) => (Part::Trim, Extra { color: rgb, ..UP }),
                    None => look(color),
                };
                let wave = sin(time * 2.0);
                for side in sides(mirror) {
                    let eye_side = if mirror { *side } else { 0.0 };
                    let end = |[f, l, u]: [f32; 3], sway: f32, r: f32| {
                        let r = r * m.thick;
                        let mut p = m.at([f, l * side + sway * wave, u]);
                        // 披风拖到地上时贴着地面，不穿下去
                        if trails && !self.rolling {
                            p.z = p.z.max(r * 0.6);
                        }
                        self.tuck_backfacing(p, r, m, eye_side)
                    };
                    let (a, b) = (end(from, sway[0], radii[0]), end(to, sway[1], radii[1]));
                    self.add(a, b, part, blend, e);
                }
            }
            Shape::Ring { at: [f, l, u], size, thickness, segments, facing, blend, mirror, color } => {
                let (part, e) = look(color);
                let r = thickness * m.thick;
                for side in sides(mirror) {
                    let eye_side = if mirror { *side } else { 0.0 };
                    let point = |i: usize| {
                        let a = i as f32 / segments as f32 * 2.0 * PI;
                        let (x, y) = if m.from_left { (-sin(a), cos(a)) } else { (cos(a), sin(a)) };
                        let (x, y) = (x * size[0], y * size[1]);
                        let ring = match facing {
                            Facing::Up => [x, y, 0.0],
                            Facing::Front => [0.0, y, x],
                        };
                        m.center + m.offset([f, l * side, u], m.scale) + m.offset(ring, m.ring)
                    };
                    for i in 0..segments {
                        let a = self.tuck_backfacing(point(i), r, m, eye_side);
                        let b = self.tuck_backfacing(point(i + 1), r, m, eye_side);
                        self.add(a, b, part, blend, e);
                    }
                }
            }
            Shape::Paint { .. } | Shape::Hood { .. } | Shape::Coat { .. } | Shape::Drape { .. } => {}
        }
    }
}
