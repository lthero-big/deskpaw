use super::{dress::Dressed, Attach, EarShape, ExtraPart, ExtraStyle, Eyes, Pose, QuadrupedSpec, Rgb, Tail};
use crate::{math::*, Act, Slot, State, ORIGIN};
use bytemuck::{Pod, Zeroable};

/// 着色器一次最多能画多少段骨头。
pub const MAX_PRIMS: usize = 128;
/// 角色自己最多用多少段：躯干、脖子、头、口鼻、耳朵 4、腿 12、尾巴 18。
const BARE_PRIMS: usize = 38;
// 穿满六件也不会超过上限。改了任何一个数，这里会在编译时检查。
const _: () = {
    let (mut most, mut i) = (BARE_PRIMS, 0);
    while i < Slot::ALL.len() {
        let feet = if matches!(Slot::ALL[i], Slot::Feet) { 4 } else { 1 };
        most += Slot::ALL[i].budget() * feet;
        i += 1;
    }
    assert!(most <= MAX_PRIMS);
};

/// 一段圆头骨头，已投影到画布上。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Prim {
    /// 两端的 x、y、深度、半径。
    pub a: [f32; 4],
    pub b: [f32; 4],
    /// 影子两端在地面上的位置。
    pub sh: [f32; 4],
    /// 背部朝向（视图空间）；w 是与别的骨头融合的圆滑程度。
    pub up: [f32; 4],
    /// 部位、t0、t1、哪一侧的耳朵（1 或 -1）。
    pub info: [f32; 4],
    /// 服装和白绒球自己的颜色；其他部位由花纹决定。w 由渲染器填写，用来跳过离得远的骨头。
    pub color: [f32; 4],
}

/// 给一个身体部位染色。`color.w` 为 0 表示不染。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Paint {
    pub color: [f32; 4],
    /// 条纹的颜色；w 是条数。
    pub stripe: [f32; 4],
    /// 沿骨头从哪里到哪里。
    pub range: [f32; 4],
}

/// 头部染色（头套、头巾、头盔）：按头部前/左/上方向留出脸部开口，其余整片上色。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct HoodPaint {
    pub color: [f32; 4],
    pub trim: [f32; 4],
    /// 脸部开口椭圆 [cx_l, cy_u, rx, ry]。
    pub open: [f32; 4],
    /// [min_front, 0, 0, 0]
    pub extra: [f32; 4],
}

/// 连续躯干空间染色（上衣、围裙等）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct CoatPaint {
    /// 主色与模式（w: 0 关，1 连续上衣，2 围裙前片+肩带+360°腰带）。
    pub color: [f32; 4],
    /// 辅色与饰边宽度。
    pub trim: [f32; 4],
    /// [from_along, to_along, up_min, up_max]
    pub range: [f32; 4],
}

/// 解析 3D 圆台垂坠面（百褶裙摆、披风或半围裙）。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Drape {
    pub top: [f32; 4],
    pub bot: [f32; 4],
    pub fwd: [f32; 4],
    pub left: [f32; 4],
    pub color: [f32; 4],
    pub trim: [f32; 4],
    /// [scallop_amp, collar_close, collar_trim, clasp_size]
    pub style: [f32; 4],
    pub sh: [f32; 4],
}

/// 着色器要的其他数据。布局与 `cat.wgsl` 里的 `U` 一致。
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
pub struct Uniforms {
    /// 每单位像素数、图高（由渲染器填写）、骨头数、时钟。
    pub view: [f32; 4],
    /// 头的位置和半径，以及头的前、左、上三个方向。
    pub head_c: [f32; 4],
    pub head_f: [f32; 4],
    pub head_l: [f32; 4],
    pub head_u: [f32; 4],
    pub fur: [f32; 4],
    pub fur2: [f32; 4],
    pub eye: [f32; 4],
    pub pupil: [f32; 4],
    pub outline: [f32; 4],
    pub line: [f32; 4],
    /// w：是否画耳朵内侧。
    pub inner: [f32; 4],
    /// w：是否用这个颜色，否则跟着花纹走。
    pub socks: [f32; 4],
    pub muzzle: [f32; 4],
    /// w：伸出多远，0 表示没有鼻头。
    pub nose: [f32; 4],
    /// 花纹、描边宽、眼睛样式、睁眼程度。
    pub p1: [f32; 4],
    /// 张嘴程度、等待圆圈（-1 为无）、瞳孔大小、眼睛大小。
    pub p2: [f32; 4],
    /// 影子浓度、耳朵内侧是否画满、额头白道、两只耳朵都染花纹。
    pub p3: [f32; 4],
    /// 鼻头的宽、高、下移。
    pub p4: [f32; 4],
    /// 屁股小「x」在视图空间的朝向；w 为半臂长（以臀部半径为 1），0 表示不画。
    pub butt: [f32; 4],
    /// 小「x」两条对角笔画在视图空间的单位方向（已在 CPU 预旋转 45°）。
    pub butt_d1: [f32; 4],
    pub butt_d2: [f32; 4],
    /// 衣服的染色，按部位编号排列；后 7 个是鞋子的，盖在衣服上面。
    pub paint: [Paint; 14],
    /// 头部整片头套染色。
    pub hood: HoodPaint,
    /// [0] body 槽连续上衣染色，[1] back 槽叠层围裙染色。
    pub coat: [CoatPaint; 2],
    /// [0] body 槽裙摆，[1] back 槽披风或半围裙。
    pub drapes: [Drape; 2],
}

/// 部位编号，与着色器一致。
#[derive(Clone, Copy)]
pub(super) enum Part {
    Body = 0,
    Neck,
    Head,
    Foreleg,
    Forelow,
    Hindleg,
    Hindlow,
    Paw,
    Ear,
    Tail,
    /// 服装的主色。
    Cloth,
    /// 服装的辅色和白绒球，明暗比主色浅一些。
    Trim,
    Muzzle,
}

/// 一帧四足角色。
#[derive(Clone, Debug)]
pub struct RigFrame {
    pub prims: Vec<Prim>,
    pub uniforms: Uniforms,
    /// 头、耳尖和落爪点在画布上的位置，供特效定位。
    pub head: V2,
    pub ear_top: V2,
    pub paw: V2,
}

pub(super) struct Rig<'a> {
    pub pose: &'a Pose,
    heading: (f32, f32),
    roll_x: (f32, f32),
    roll_y: (f32, f32),
    pub rolling: bool,
    pub f: V3,
    pub l: V3,
    pub u: V3,
    pub hs: f32,
    prims: Vec<Prim>,
}

fn sin_cos(a: f32) -> (f32, f32) {
    (sin(a), cos(a))
}
fn project(w: V3) -> V3 {
    v3(w.x + ORIGIN.0, w.y * CAM_SIN + w.z * CAM_COS + ORIGIN.1, -w.y * CAM_COS + w.z * CAM_SIN)
}
fn ground(w: V3) -> V2 {
    v2(w.x + w.z * 0.24 + ORIGIN.0, (w.y - w.z * 0.02) * CAM_SIN + ORIGIN.1 - 1.0)
}

const WHITE: Rgb = [0.985, 0.98, 0.96];

/// 添加一段骨头时可省略的细节。
#[derive(Clone, Copy)]
pub(super) struct Extra {
    pub up: V3,
    pub t0: f32,
    pub t1: f32,
    pub side: f32,
    pub color: Rgb,
}
pub(super) const UP: Extra = Extra { up: v3(0.0, 0.0, 1.0), t0: 0.0, t1: 1.0, side: 0.0, color: [0.0; 3] };

impl Rig<'_> {
    fn rot(&self, v: V3) -> V3 {
        if !self.rolling {
            return v;
        }
        let ((sx, cx), (sy, cy)) = (self.roll_x, self.roll_y);
        let a = v3(v.x * cy + v.z * sy, v.y, -v.x * sy + v.z * cy);
        v3(a.x, a.y * cx - a.z * sx, a.y * sx + a.z * cx)
    }
    fn turn(&self, q: V3) -> V3 {
        let (sh, ch) = self.heading;
        v3(q.x * ch - q.y * sh, q.x * sh + q.y * ch, q.z)
    }
    fn world(&self, mut q: V3) -> V3 {
        const PIVOT: f32 = 23.0;
        let squash = self.pose.squash;
        q.z -= PIVOT;
        q = self.rot(q);
        q.z += PIVOT;
        q.x *= 1.0 - squash * 0.5;
        q.y *= 1.0 - squash * 0.5;
        q.z = q.z * (1.0 + squash) + self.pose.lift;
        self.turn(q)
    }
    pub(super) fn project_pt(&self, w: V3) -> V3 {
        project(self.world(w))
    }
    pub(super) fn project_ground(&self, w: V3) -> V2 {
        ground(self.world(w))
    }
    pub(super) fn view_dir(&self, d: V3) -> V3 {
        let w = self.turn(self.rot(d));
        v3(w.x, w.y * CAM_SIN + w.z * CAM_COS, -w.y * CAM_COS + w.z * CAM_SIN)
    }
    fn flat(&self, p: V3) -> V2 {
        let q = project(self.world(p));
        v2(q.x, q.y)
    }
    /// 头上的一点：前、左、上。
    fn on_head(&self, f: f32, l: f32, u: f32) -> V3 {
        self.pose.head + (self.f * f + self.l * l + self.u * u) * self.hs
    }
    pub fn add(&mut self, (a, ra): (V3, f32), (b, rb): (V3, f32), part: Part, blend: f32, e: Extra) {
        let (wa, wb) = (self.world(a), self.world(b));
        let (ga, gb) = (ground(wa), ground(wb));
        self.prims.push(Prim {
            a: project(wa).with(ra),
            b: project(wb).with(rb),
            sh: [ga.x, ga.y, gb.x, gb.y],
            up: self.view_dir(e.up).with(blend),
            info: [part as u8 as f32, e.t0, e.t1, e.side],
            color: rgb(e.color, 1.0),
        });
    }
    fn leg(&mut self, root: V3, paw: V3, front: bool, leg_length: f32, leg_fluff: f32) {
        let bend = leg_length.clamp(0.5, 1.0);
        let knee = V3::mix(root, paw, 0.52) + v3(if front { -2.0 * bend } else { 4.0 * bend }, 0.0, 0.0);
        let foot = paw + v3(3.2 * (0.8 + 0.2 * bend), 0.0, 0.0);
        let (r, upper, lower) =
            if front { (8.0, Part::Foreleg, Part::Forelow) } else { (9.4, Part::Hindleg, Part::Hindlow) };
        let lf = leg_fluff;
        self.add((root, r + 1.2 * lf), (knee, 6.7 + 2.0 * lf), upper, 6.0, Extra { t1: 0.5, ..UP });
        self.add((knee, 6.7 + 2.0 * lf), (paw, 6.0 + 1.4 * lf), lower, 4.0, Extra { t0: 0.5, ..UP });
        self.add((paw, 6.2), (foot, 6.0), Part::Paw, 2.0, UP);
    }

    fn ears(&mut self, shape: EarShape, e: f32, head_width: f32) {
        let back = self.pose.ear_back;
        let hw = (head_width - 1.0).max(0.0);
        for side in [1.0f32, -1.0] {
            let whole = Extra { up: self.f, side, ..UP };
            let (low, high) = (Extra { t1: 0.5, ..whole }, Extra { t0: 0.5, ..whole });
            match shape {
                EarShape::Long => {
                    let flop = 0.12 + back * 0.7;
                    let base = self.on_head(-1.0, side * 7.0, 11.0);
                    let mid = self.on_head(-3.0 - 18.0 * flop, side * 9.0, 12.0 + 22.0 * e);
                    let tip = self.on_head(
                        -4.0 - 46.0 * flop,
                        side * (11.0 + 6.0 * flop),
                        10.0 + 46.0 * e * (1.0 - flop * 0.5),
                    );
                    self.add((base, 6.0), (mid, 7.2), Part::Ear, 5.0, low);
                    self.add((mid, 7.2), (tip, 3.6), Part::Ear, 3.0, high);
                }
                EarShape::Round => {
                    let base = self.on_head(-2.0, side * 12.0, 12.0);
                    let tip = self.on_head(-3.0 - 4.0 * back, side * 14.0, 17.0);
                    self.add((base, 7.0 * e), (tip, 7.0 * e), Part::Ear, 2.0, whole);
                }
                EarShape::Floppy => {
                    let base = self.on_head(-2.0, side * (13.0 + 6.0 * hw), 12.0);
                    let mid = self.on_head(-3.0 - 6.0 * back, side * (20.0 + 6.0 * hw), 6.0);
                    let tip = self.on_head(-2.0 - 12.0 * back, side * (21.0 + 6.0 * hw), 6.0 - 15.0 * e);
                    self.add((base, 6.0), (mid, 7.5 * e), Part::Ear, 3.0, low);
                    self.add((mid, 7.5 * e), (tip, 6.0 * e), Part::Ear, 2.0, high);
                }
                EarShape::Pointed => {
                    // 两段骨头，中间宽，像叶子而不是尖刺。
                    let tuck = self.pose.tuck;
                    let tall = (24.0 - 6.0 * back) * e * (1.0 - tuck * 0.55);
                    let base = self.on_head(-2.0, side * 9.0, 7.0);
                    let mid = self.on_head(-2.5 - 4.0 * back, side * (11.0 + 2.0 * back), 9.0 + tall * 0.5);
                    let tip = self.on_head(-4.0 - 11.0 * back, side * (13.0 + 6.0 * back), 9.0 + tall);
                    self.add((base, 10.5), (mid, 6.9), Part::Ear, 6.0, low);
                    self.add((mid, 6.9), (tip, 1.5 + tuck * 3.0), Part::Ear, 5.0, high);
                }
                EarShape::Bat => {
                    // 宽圆大立耳（法斗、柯基、萨摩耶）：耳根靠上外侧且紧收，避免背面漏出黑斑；耳型宽短圆润。
                    let tuck = self.pose.tuck;
                    let spread = 10.6 + 13.0 * hw;
                    let tall = (15.2 - 3.5 * back) * e * (1.0 - tuck * 0.5);
                    let base = self.on_head(-1.0, side * spread, 9.8);
                    let mid = self.on_head(-1.8 - 2.5 * back, side * (spread + 2.6 + 1.5 * back), 11.0 + tall * 0.52);
                    let tip = self.on_head(-2.4 - 6.0 * back, side * (spread + 3.4 + 3.0 * back), 11.2 + tall);
                    self.add((base, 6.0 * e.sqrt()), (mid, 8.2 * e), Part::Ear, 2.0, low);
                    self.add((mid, 8.2 * e), (tip, 6.8 * e + tuck * 1.2), Part::Ear, 2.5, high);
                }
                EarShape::SemiFlop => {
                    // 半立折耳（边牧等）：下半段立起，耳尖自然向外前微折，避开耳机头梁。
                    let tuck = self.pose.tuck;
                    let tall = (15.5 - 3.5 * back) * e * (1.0 - tuck * 0.5);
                    let base = self.on_head(-3.0, side * 9.5, 8.0);
                    let mid = self.on_head(-2.8 - 3.0 * back, side * (12.8 + 2.0 * back), 10.5 + tall);
                    let tip = self.on_head(1.8 - 8.0 * back, side * (19.5 + 3.0 * back), 9.0 + tall * 0.52);
                    self.add((base, 8.4), (mid, 6.6 * e.sqrt()), Part::Ear, 5.0, low);
                    self.add((mid, 6.6 * e.sqrt()), (tip, 4.4 * e), Part::Ear, 3.5, high);
                }
                EarShape::None => return,
            }
        }
    }

    fn tail(
        &mut self,
        tail: &Tail,
        fur: Rgb,
        tail_upright: f32,
        hip_r: f32,
        time: f32,
        cloak: bool,
    ) -> Option<(V3, V3, V3, V3)> {
        let pose = self.pose;
        // 站立时尾根高度为 7，蜷身、趴下和坐下时低于 -3。随骨骼过渡逐渐收进披风。
        let visible = if cloak { smooth((pose.tail_base.z + 3.) / 10.) } else { 1. };
        if visible == 0. {
            return None;
        }
        let standing = smooth((pose.tail_up - 0.15) / 0.45);
        let low_k = tail_upright * standing;
        let default_anchor = (pose.hip + pose.tail_base, v3(-1.0, 0.0, 0.0), v3(0.0, 1.0, 0.0), v3(0.0, 0.0, 1.0));
        let (length, fluff, curl, lift) = match *tail {
            Tail::Puff { size, white } => {
                // 短绒尾够不到领口，整个藏在披风下。
                if cloak {
                    return None;
                }
                let n = pose.hip + v3(-hip_r * 0.95, 0.0, 4.0);
                let part = if white { Part::Trim } else { Part::Tail };
                self.add(
                    (n, 7.0 * size),
                    (n + v3(-1.0, 0.0, 1.0), 7.0 * size),
                    part,
                    1.0,
                    Extra { color: WHITE, ..UP },
                );
                return Some(default_anchor);
            }
            Tail::Paddle { length, width, thickness, color } => {
                let mut base = pose.tail_base;
                base.z -= 4.2 * low_k;
                let root = pose.hip + base;
                let el = pose.tail_up * (1.0 - 0.98 * low_k) - 0.48 * low_k;
                let sd = pose.tail_side + pose.tail_wave * sin(time * 3.0) * 0.14;
                let dir = v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el));
                let up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
                let lat = V3::cross(dir, up).unit();
                let len = 42.0 * length * (1.0 - pose.tuck * 0.35) * visible;
                let half_w = 11.4 * width * (1.0 - pose.tuck * 0.20) * visible;
                let r = 4.2 * thickness;
                let mut stem_end = root + dir * (len * 0.28);
                if !self.rolling {
                    stem_end.z = stem_end.z.max(5.0);
                }
                let stem_blend = if cloak { 0.0 } else { 7.0 };
                self.add((root, 7.6), (stem_end, 6.2), Part::Tail, stem_blend, Extra { up, t0: 0.0, t1: 0.28, ..UP });
                for lat_k in [-1.0f32, -0.5, 0.0, 0.5, 1.0] {
                    // 根部向尾柄自然收拢，避免背面在尾根露出五根竖起的“手指”端帽。
                    let s0 = 0.20 + 0.14 * lat_k * lat_k;
                    let s1 = 1.0 - 0.14 * lat_k * lat_k;
                    let mut pa = root + dir * (len * s0) + lat * (half_w * lat_k * 0.42);
                    let mut pb = root + dir * (len * s1) + lat * (half_w * lat_k);
                    if !self.rolling {
                        pa.z = pa.z.max(4.4);
                        pb.z = pb.z.max(4.4);
                    }
                    let ra = r * (0.88 - 0.16 * lat_k.abs());
                    let rb = r * (0.92 - 0.20 * lat_k.abs());
                    let e = Extra { up, t0: s0, t1: s1, side: 10.0 + lat_k, color };
                    self.add((pa, ra), (pb, rb), Part::Cloth, 3.8, e);
                }
                return Some((root, dir, lat, up));
            }
            Tail::Fin { length, fin_size } => {
                let mut base = pose.tail_base;
                base.z -= 5.2 * low_k;
                let root = pose.hip + base;
                let mut p = root;
                let mut el = pose.tail_up * (1.0 - 0.99 * low_k) - 0.24 * low_k;
                let mut sd = pose.tail_side;
                let count = 5usize;
                let n = count as f32;
                let seg = 31.0 * length * (1.0 - pose.tuck * 0.45) * visible / n;
                let mut dir = v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el));
                let mut up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
                let first_dir = dir;
                let first_up = up;
                for i in 0..count {
                    dir = v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el));
                    up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
                    let mut q = p + dir * seg;
                    if !self.rolling {
                        q.z = q.z.max(6.4);
                    }
                    let (t0, t1) = (i as f32 / n, (i + 1) as f32 / n);
                    let r0 = 10.6 * (1.0 - 0.56 * t0);
                    let r1 = 10.6 * (1.0 - 0.56 * t1);
                    let blend = if i == 0 && !cloak { 7.0 } else { 3.5 };
                    self.add((p, r0), (q, r1), Part::Tail, blend, Extra { up, t0, t1, ..UP });
                    p = q;
                    let w = i as f32 / (n - 1.0);
                    el += pose.tail_curl * (1.0 - 0.98 * low_k) * 0.35;
                    sd += (pose.tail_side_curl + pose.tail_wave * sin(time * 3.4 - w * 2.4)) * 0.45;
                }
                let fs = fin_size * (1.0 - pose.tuck * 0.35) * visible;
                let fin_e = Extra { up, color: fur, ..UP };
                let u_mid = p + dir * (8.5 * fs) + up * (5.2 * fs);
                let u_tip = p + dir * (16.0 * fs) + up * (8.8 * fs);
                self.add((p, 4.6 * fs), (u_mid, 4.4 * fs), Part::Cloth, 4.0, fin_e);
                self.add((u_mid, 4.4 * fs), (u_tip, 2.2 * fs), Part::Cloth, 2.5, fin_e);
                let mut l_mid = p + dir * (5.6 * fs) - up * (4.4 * fs);
                let mut l_tip = p + dir * (10.8 * fs) - up * (8.2 * fs);
                if !self.rolling {
                    l_mid.z = l_mid.z.max(5.0);
                    l_tip.z = l_tip.z.max(4.5);
                }
                self.add((p, 4.4 * fs), (l_mid, 4.0 * fs), Part::Cloth, 4.0, fin_e);
                self.add((l_mid, 4.0 * fs), (l_tip, 2.1 * fs), Part::Cloth, 2.5, fin_e);
                return Some((root, first_dir, V3::cross(first_dir, first_up).unit(), first_up));
            }
            Tail::Thick { length, base_radius, tip_radius } => {
                let mut base = pose.tail_base;
                base.z -= 4.8 * low_k;
                let root = pose.hip + base;
                let mut p = root;
                let mut el = pose.tail_up * (1.0 - 0.98 * low_k) - 0.34 * low_k;
                let mut sd = pose.tail_side;
                let count = 5usize;
                let n = count as f32;
                let seg = 50.0 * length * (1.0 - pose.tuck * 0.45) * visible / n;
                let first_dir = v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el));
                let first_up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
                let rad = |t: f32| base_radius * (1.0 - t).powf(0.85) + tip_radius * t;
                for i in 0..count {
                    let dir = v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el));
                    let up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
                    let (t0, t1) = (i as f32 / n, (i + 1) as f32 / n);
                    let (r0, r1) = (rad(t0), rad(t1));
                    let mut q = p + dir * seg;
                    if !self.rolling {
                        q.z = q.z.max(r1.max(4.5));
                    }
                    let blend = if i == 0 && !cloak { 7.5 } else { 4.2 };
                    self.add((p, r0), (q, r1), Part::Tail, blend, Extra { up, t0, t1, ..UP });
                    p = q;
                    let w = i as f32 / (n - 1.0);
                    let share = 7.0 / n * (0.55 + 0.9 * w);
                    el += pose.tail_curl * (1.0 - 0.98 * low_k) * 0.6 * share;
                    sd += (pose.tail_side_curl + pose.tail_wave * sin(time * 2.8 - w * 3.0) * 0.45) * share;
                }
                return Some((root, first_dir, V3::cross(first_dir, first_up).unit(), first_up));
            }
            Tail::Long { length, fluff, curl, lift } => (length, fluff, curl, lift),
        };
        let c = curl * tail_upright;
        let mut base = pose.tail_base;
        if c > 0.0 && base.z < 0.0 {
            base.z += 5.5 * c.min(1.0);
        }
        let mut p = pose.hip + base;
        let mut el = pose.tail_up;
        let mut sd = pose.tail_side;
        let mut curl_scale = 1.0f32;
        let mut low_k = 0.0f32;
        if lift.abs() > 1e-6 {
            // 仅在站立/走跑（tail_up > 0.15）时调整自然尾角，坐姿与趴地保持原贴地姿态。
            let standing = smooth((pose.tail_up - 0.15) / 0.45);
            let k = tail_upright * standing;
            if lift < 0.0 {
                let drop = (-lift).min(1.2) * k;
                let s = drop.min(1.0);
                // 将猫式高竖尾压回水平/略下垂，正面不露出头顶，同时保持自然臀线。
                el = el * (1.0 - 0.85 * s) - 0.30 * drop;
                curl_scale = 1.0 - 0.88 * s;
                base.z -= 1.8 * s;
                p = pose.hip + base;
                low_k = s;
            } else {
                el += lift * k;
            }
        }
        if c > 0.0 {
            el += 0.48 * c + (0.25 - pose.tail_up).max(0.0) * 0.55 * c.min(1.0);
            sd /= 1.0 + 0.42 * c;
        }
        // 被提起时尾巴本来会下垂，穿披风时让它从上沿伸出。
        if cloak && !self.rolling {
            el = el.max(0.4);
        }
        let feathered_low = lift < 0.0 && fluff > 1.0;
        let count = if feathered_low { 14usize } else { 18usize };
        let n = count as f32;
        let seg = 60.0 * length * (1.0 - pose.tuck * 0.55) / n * visible;
        let core_fluff = if feathered_low { 1.0 + (fluff - 1.0) * 0.18 } else { fluff };
        let radius = |t: f32| {
            5.2 - 2.2 * t
                + (core_fluff - 1.0) * 4.2 * sin(PI * (0.12 + t * 0.86).min(1.0))
                + if t == 0.0 && !cloak { 0.8 } else { 0.0 }
        };
        let mut spine_pts = [v3(0.0, 0.0, 0.0); 15];
        let mut spine_ups = [v3(0.0, 0.0, 0.0); 15];
        if feathered_low {
            spine_pts[0] = p;
            spine_ups[0] = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
        }
        for i in 0..count {
            let mut q = p + v3(-cos(el) * cos(sd), cos(el) * sin(sd), sin(el)) * seg;
            if !self.rolling {
                q.z = q.z.max(4.5);
            }
            let (t0, t1) = (i as f32 / n, (i + 1) as f32 / n);
            // 垂直于每段尾骨轴向的法线：按角色固定的 lift/curl 选择，避免姿势变化时一帧内翻转。
            let perp_up = v3(sin(el) * cos(sd), -sin(el) * sin(sd), cos(el));
            let up = if lift < 0.0 {
                perp_up
            } else if curl > 0.0 {
                perp_up * -1.0
            } else {
                v3(-1.0, 0.0, 0.0)
            };
            let blend = if i == 0 && !cloak {
                7.0
            } else if feathered_low {
                2.5
            } else {
                1.5
            };
            let e = Extra { up, t0, t1, ..UP };
            self.add((p, radius(t0)), (q, radius(t1)), Part::Tail, blend, e);
            if feathered_low {
                spine_pts[i + 1] = q;
                spine_ups[i + 1] = perp_up;
            }
            p = q;
            // 越靠近尾尖卷得越多，并有一道慢波传过去。
            let w = i as f32 / (n - 1.0);
            let share = 7.0 / n * (0.55 + 0.9 * w);
            el += (pose.tail_curl * curl_scale + 0.54 * c) * 1.16 * share;
            sd += (pose.tail_side_curl + pose.tail_wave * sin(time * 3.2 - w * 3.4)) * share;
        }
        if feathered_low {
            // 下垂/水平长毛尾只在下侧挂出羽饰长毛（14 + 4 = 18 段长尾），顶部保持修长顺滑。
            let f = fluff - 1.0;
            let plume_scale = low_k * (1.0 - pose.tuck * 0.85);
            let t_start = 0.50 - 0.36 * low_k;
            let t_end = 0.92 - 0.06 * low_k;
            let sample = |arr: &[V3; 15], t: f32| {
                let s = (t * n).clamp(0.0, n);
                let i = (s.floor() as usize).min(count - 1);
                V3::mix(arr[i], arr[i + 1], s - i as f32)
            };
            let arch = |u: f32| sin(PI * u.clamp(0.0, 1.0));
            for j in 0..4usize {
                let (u0, u1) = (j as f32 / 4.0, (j + 1) as f32 / 4.0);
                let (t0, t1) = (t_start + (t_end - t_start) * u0, t_start + (t_end - t_start) * u1);
                let (up0, up1) = (sample(&spine_ups, t0).unit(), sample(&spine_ups, t1).unit());
                let hang0 = f * 12.0 * plume_scale * arch(u0 * 0.85 + 0.08);
                let hang1 = f * 12.0 * plume_scale * arch(u1 * 0.85 + 0.08);
                let mut pa = sample(&spine_pts, t0) - up0 * hang0;
                let mut pb = sample(&spine_pts, t1) - up1 * hang1;
                if !self.rolling {
                    pa.z = pa.z.max(4.5);
                    pb.z = pb.z.max(4.5);
                }
                let r0 = (2.0 + f * 3.8 * arch(u0 * 0.85 + 0.08)) * (0.55 + 0.45 * low_k);
                let r1 = (2.0 + f * 3.8 * arch(u1 * 0.85 + 0.08)) * (0.55 + 0.45 * low_k);
                let e = Extra { up: up0, t0, t1, ..UP };
                self.add((pa, r0), (pb, r1), Part::Tail, 4.5, e);
            }
        }
        Some(default_anchor)
    }

    fn extras(
        &mut self,
        extras: &[ExtraPart],
        spec: &QuadrupedSpec,
        worn: &Dressed,
        hip_r: f32,
        chest_r: f32,
        tail_anchor: Option<(V3, V3, V3, V3)>,
    ) {
        if extras.is_empty() {
            return;
        }
        let pose = self.pose;
        let has_hat = worn.has_slot(Slot::Head);
        let left = v3(0.0, 1.0, 0.0);
        let body_delta = pose.chest - pose.hip;
        let body_len = body_delta.length().max(1.0);
        let body_front = body_delta * (1.0 / body_len);
        let body_up = V3::cross(body_front, left).unit();
        let body_span = body_len / 28.0;
        let body_origin = V3::mix(pose.hip, pose.chest, 0.5) + body_up * ((hip_r + chest_r) * 0.5);

        let neck_center = V3::mix(pose.chest, pose.head, 0.45);
        let neck_up = (pose.head - pose.chest).unit();
        let neck_front = (v3(neck_up.z, 0.0, -neck_up.x) + v3(0.001, 0.0, 0.0)).unit();
        let neck_r = 12.6 * spec.chub.max(self.hs * (1.0 + 0.22 * spec.fluff));
        let neck_origin = neck_center + neck_front * neck_r;

        for ex in extras {
            if ex.hide_with_hat && has_hat {
                continue;
            }
            let (origin, ax_f, ax_l, ax_u, rad_scale, default_up) = match ex.on {
                Attach::Head => (pose.head, self.f * self.hs, self.l * self.hs, self.u * self.hs, self.hs, self.u),
                Attach::Neck => (neck_origin, neck_front, left, neck_up, spec.chub, neck_up),
                Attach::Body => {
                    let sit_k = if ex.style == ExtraStyle::Leaf {
                        let roll_mag = pose.roll_x.hypot(pose.roll_y);
                        let unrolled = (1.0 - smooth(roll_mag / 0.50)) * (1.0 - smooth(pose.tuck / 0.50));
                        smooth((body_front.z - 0.30) / 0.55) * unrolled
                    } else {
                        0.0
                    };
                    if sit_k > 0.0 {
                        let leaf_up = V3::mix(body_up, v3(0.0, 0.0, 1.0), 0.92 * sit_k).unit();
                        let leaf_front = V3::cross(left, leaf_up).unit();
                        let leaf_span = body_span + (1.0 - body_span) * 0.55 * sit_k;
                        let leaf_origin = V3::mix(pose.hip, pose.chest, 0.5)
                            + leaf_up * ((hip_r + chest_r) * 0.5 - 2.5 * sit_k);
                        (
                            leaf_origin,
                            leaf_front * leaf_span,
                            left * spec.chub,
                            leaf_up * spec.chub,
                            spec.chub,
                            leaf_up,
                        )
                    } else {
                        (
                            body_origin,
                            body_front * body_span,
                            left * spec.chub,
                            body_up * spec.chub,
                            spec.chub,
                            body_up,
                        )
                    }
                }
                Attach::Tail => {
                    let Some((tail_root, tail_dir, tail_lat, tail_up)) = tail_anchor else {
                        continue;
                    };
                    (tail_root, tail_dir, tail_lat, tail_up, 1.0, tail_up)
                }
            };
            let part = if ex.as_muzzle {
                Part::Muzzle
            } else if ex.trim {
                Part::Trim
            } else {
                Part::Cloth
            };
            let color = ex.color.unwrap_or(spec.coat.fur);
            let style_tag = match ex.style {
                ExtraStyle::Solid => 0.0,
                ExtraStyle::Leaf => 3.0,
            };
            let e = Extra { up: default_up, t0: ex.t_range[0], t1: ex.t_range[1], side: style_tag, color };
            let sides: &[f32] = if ex.mirror { &[1.0, -1.0] } else { &[1.0] };
            for &side in sides {
                let pt = |[f, l, u]: [f32; 3]| {
                    let mut p = origin + ax_f * f + ax_l * (l * side) + ax_u * u;
                    if matches!(ex.on, Attach::Body | Attach::Tail) && !self.rolling {
                        p.z = p.z.max(4.2);
                    }
                    p
                };
                self.add((pt(ex.from), ex.radii[0] * rad_scale), (pt(ex.to), ex.radii[1] * rad_scale), part, ex.blend, e);
            }
        }
    }
}

pub(super) fn rgb(c: Rgb, w: f32) -> [f32; 4] {
    [c[0], c[1], c[2], w]
}
fn maybe(c: Option<Rgb>) -> [f32; 4] {
    c.map_or([0.0; 4], |c| rgb(c, 1.0))
}
fn flag(on: bool) -> f32 {
    if on {
        1.0
    } else {
        0.0
    }
}

/// 按角色的身长、腿长比例微调姿势。默认值 1.0 时原样返回，保证现有角色逐比特不变。
fn scaled_pose(pose: &Pose, spec: &QuadrupedSpec, state: &State) -> Pose {
    if (spec.body_length - 1.0).abs() < 1e-6 && (spec.leg_length - 1.0).abs() < 1e-6 {
        return *pose;
    }
    let mut p = *pose;
    if (spec.body_length - 1.0).abs() >= 1e-6 {
        let dl = (spec.body_length - 1.0) * (1.0 - pose.tuck * 0.75);
        let horiz = ((pose.chest.x - pose.hip.x).abs() / 28.0).clamp(0.45, 1.15);
        let dx_hip = -22.0 * dl * horiz;
        let dx_front = 6.0 * dl * horiz;
        p.hip.x += dx_hip;
        p.hl.x += dx_hip;
        p.hr.x += dx_hip;
        p.chest.x += dx_front;
        p.head.x += dx_front;
        // 打字或伸爪拨球/光标时前爪已对准目标，不因身长而偏离。
        let paw_scale = if state.act == Act::Type {
            0.0
        } else if let Some((_, _, w)) = state.bat {
            1.0 - w
        } else {
            1.0
        };
        p.fl.x += dx_front * paw_scale;
        p.fr.x += dx_front * paw_scale;
    }
    if (spec.leg_length - 1.0).abs() >= 1e-6 {
        let upright = (1.0 - pose.tuck) * (1.0 - (pose.roll_x.abs() / (PI * 0.5)).min(1.0));
        let leg_d = (spec.leg_length - 1.0) * upright;
        let clearance = (pose.hip.z.min(pose.chest.z) - 12.0).max(0.0);
        let body_dz = clearance * leg_d;
        let extra_hip_dz = (pose.hip.z - pose.chest.z).max(0.0) * 0.35 * leg_d;
        p.hip.z += body_dz + extra_hip_dz;
        p.chest.z += body_dz;
        p.head.z += body_dz;
        if pose.chest.z >= 13.0 {
            p.chest.z = p.chest.z.max(13.0);
        }
        if pose.head.z >= 18.0 {
            p.head.z = p.head.z.max(18.0);
        }
    }
    p
}

fn skeleton<'a>(pose: &'a Pose, spec: &QuadrupedSpec, state: &State) -> Rig<'a> {
    // 头的三个方向
    let ((syaw, cyaw), (sp, cp), (sr, cr)) =
        (sin_cos(pose.head_yaw), sin_cos(pose.head_pitch), sin_cos(pose.head_roll));
    let f = v3(cyaw * cp, syaw * cp, sp);
    let l0 = v3(-syaw, cyaw, 0.0);
    let u0 = V3::cross(f, l0);
    let hs = spec.head * 1.1;
    Rig {
        pose,
        heading: sin_cos(state.heading + state.spin()),
        roll_x: sin_cos(pose.roll_x),
        roll_y: sin_cos(pose.roll_y),
        rolling: pose.roll_x.abs() > 0.01 || pose.roll_y.abs() > 0.01,
        f,
        l: l0 * cr + u0 * sr,
        u: u0 * cr - l0 * sr,
        hs,
        prims: Vec::new(),
    }
}

impl super::Quadruped {
    /// Front left/right, hind left/right. Canvas offsets from ORIGIN and height above ground.
    pub fn contacts(&self, state: &State) -> [[f32; 3]; 4] {
        let p = scaled_pose(&self.pose, &self.spec, state);
        let r = skeleton(&p, &self.spec, state);
        [p.fl, p.fr, p.hl, p.hr].map(|paw| {
            let w = r.world(paw + v3(1.6 * (0.8 + 0.2 * self.spec.leg_length.clamp(0.5, 1.)), 0., 0.));
            [w.x, w.y * CAM_SIN, w.z - 6.]
        })
    }
}

impl QuadrupedSpec {
    /// 不穿衣服时这只四足角色固定使用的图元数量，与 `build` 一一对应。
    pub fn bare_prims(&self) -> usize {
        let mut n = 3 + 12; // 躯干、脖子、头、四条腿（各 3 段）
        if self.crown_puff > 0.0 {
            n += 3;
        }
        if let Some(m) = &self.muzzle {
            n += 1;
            if m.jowls > 0.0 {
                n += 2;
            }
        }
        n += match self.ears.shape {
            EarShape::None => 0,
            EarShape::Round => 2,
            _ => 4,
        };
        n += match self.tail {
            Tail::Puff { .. } => 1,
            Tail::Long { .. } => 18,
            Tail::Paddle { .. } => 6,
            Tail::Fin { .. } => 9,
            Tail::Thick { .. } => 5,
        };
        n + self.extras.iter().map(ExtraPart::cost).sum::<usize>()
    }
}

fn luma(c: Rgb) -> f32 {
    c[0] * 0.3 + c[1] * 0.59 + c[2] * 0.11
}

fn color_dist(a: Rgb, b: Rgb) -> f32 {
    (a[0] - b[0]).abs() + (a[1] - b[1]).abs() + (a[2] - b[2]).abs()
}

fn mix_rgb(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}

fn pick_contrast(bgs: [Rgb; 2]) -> Rgb {
    const CANDIDATES: [Rgb; 3] = [[0.12, 0.09, 0.08], [0.90, 0.86, 0.80], [0.68, 0.50, 0.34]];
    let mut best = CANDIDATES[0];
    let mut best_d = -1.0f32;
    for c in CANDIDATES {
        let d = color_dist(c, bgs[0]).min(color_dist(c, bgs[1]));
        if d > best_d {
            best_d = d;
            best = c;
        }
    }
    best
}

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct CoatFlags {
    pub customized: bool,
    pub nose_customized: bool,
}

/// 仅在用户改过毛色时保障深浅极端毛色下眼睛、闭眼线和微笑嘴角仍看得清，不改动着色器，未改毛色时逐比特不变。
fn face_colors(
    spec: &QuadrupedSpec,
    eyes: Eyes,
    eye_open: f32,
    coat_flags: CoatFlags,
) -> (Rgb, Rgb, f32, Option<Rgb>) {
    let mut eye_col = spec.eyes.color;
    let mut pupil_col = spec.eyes.pupil;
    let mut pupil_size = spec.eyes.pupil_size;
    let mut nose_col = spec.nose.as_ref().map(|n| n.color);
    if !coat_flags.customized {
        return (eye_col, pupil_col, pupil_size, nose_col);
    }

    let coat = &spec.coat;
    let eye_bgs = match coat.pattern {
        super::Pattern::Points | super::Pattern::Panda => [coat.fur2, coat.fur2],
        super::Pattern::Husky if !coat.blaze => [coat.fur2, coat.fur2],
        super::Pattern::Patches => [coat.fur, coat.fur2],
        _ => [coat.fur, coat.fur],
    };
    let min_dist = |c: Rgb| color_dist(c, eye_bgs[0]).min(color_dist(c, eye_bgs[1]));

    let closed_or_happy =
        matches!(eyes, Eyes::Closed | Eyes::Happy) || (eyes == Eyes::Open && eye_open < 0.25);
    if closed_or_happy {
        // 与 cat.wgsl 闭眼/开心眼选色逻辑一致，检测其输出与眼睛底毛的对比度。
        let mut wgsl_c = spec.eyes.pupil;
        if color_dist(spec.eyes.color, coat.fur) > 0.5 && spec.eyes.pupil_size < 0.8 {
            wgsl_c = spec.eyes.color;
        }
        if color_dist(wgsl_c, coat.fur) < 0.3 {
            wgsl_c = spec.eyes.color;
        }
        if min_dist(wgsl_c) < 0.55 {
            let chosen = if min_dist(spec.eyes.pupil) >= 0.65 {
                spec.eyes.pupil
            } else if min_dist(spec.eyes.color) >= 0.65 {
                spec.eyes.color
            } else {
                pick_contrast(eye_bgs)
            };
            eye_col = chosen;
            pupil_col = chosen;
        }
    } else if eyes == Eyes::Dizzy {
        if min_dist(eye_col) < 0.55 {
            eye_col = if min_dist(spec.eyes.pupil) >= 0.65 { spec.eyes.pupil } else { pick_contrast(eye_bgs) };
        }
    } else {
        // 睁眼：若虹膜与瞳孔都与眼周毛色过近（如黑眼角色改纯黑毛），抬亮虹膜边缘并留出环宽。
        let hidden = eye_bgs
            .iter()
            .any(|&bg| color_dist(eye_col, bg) < 0.48 && color_dist(pupil_col, bg) < 0.48);
        if hidden {
            eye_col = pick_contrast(eye_bgs);
            pupil_size = pupil_size.min(0.74);
        } else if pupil_size < 0.65 && min_dist(eye_col) < 0.35 {
            eye_col = mix_rgb(eye_col, pick_contrast(eye_bgs), 0.35);
        }
    }

    // 未手动改鼻子颜色时，若下脸/口鼻底毛过暗导致默认鼻头与微笑嘴角融进毛色，轻微拉开对比。
    if !coat_flags.nose_customized {
        if let Some(nc) = nose_col {
            let mouth_bg = if let Some(mc) = spec.muzzle.as_ref().and_then(|m| m.color) {
                mc
            } else {
                match coat.pattern {
                    super::Pattern::Tuxedo
                    | super::Pattern::Points
                    | super::Pattern::Urajiro
                    | super::Pattern::Husky
                    | super::Pattern::Mask => coat.fur2,
                    super::Pattern::Feather => mix_rgb(coat.fur, coat.fur2, 0.30),
                    _ => coat.fur,
                }
            };
            if color_dist(nc, mouth_bg) < 0.38 {
                nose_col = Some(if luma(mouth_bg) < 0.35 { [0.42, 0.38, 0.36] } else { [0.16, 0.13, 0.12] });
            }
        }
    }

    (eye_col, pupil_col, pupil_size, nose_col)
}

pub(super) fn build(
    pose: &Pose,
    tail_upright: f32,
    spec: &QuadrupedSpec,
    worn: &Dressed,
    state: &State,
    eyes: Eyes,
    coat_flags: CoatFlags,
) -> RigFrame {
    let time = state.time;
    let pose = &scaled_pose(pose, spec, state);
    let mut r = skeleton(pose, spec, state);
    r.prims.reserve_exact(MAX_PRIMS);
    let hs = r.hs;

    // 躯干和头
    let fl = spec.fluff;
    let axis = (pose.chest - pose.hip).unit();
    let back = Extra { up: (v3(-axis.z, 0.0, axis.x) + v3(0.0, 0.0, 0.001)).unit(), ..UP };
    let (hip_r, chest_r) = (pose.hip_r * spec.chub, pose.chest_r * spec.chub);
    // 跑步腾空时背面最陡。只收进披风下的臀部和后腿根，脚、尾骨和服装仍用原锚点。
    let cloak = worn.cloak;
    let hip = if cloak { pose.hip + v3(4., 0., -3.) } else { pose.hip };
    r.add((hip, if cloak { hip_r * 0.75 } else { hip_r }), (pose.chest, chest_r), Part::Body, 0.0, back);
    let neck = V3::mix(pose.chest, pose.head, 0.6);
    r.add((pose.chest, chest_r * (0.92 + 0.14 * fl)), (neck, (13.0 + 4.8 * fl) * hs), Part::Neck, 9.0, back);
    let crown = Extra { up: r.u, ..UP };
    let hw = (spec.head_width - 1.0).max(0.0);
    if hw > 1e-4 {
        // 宽脸头型（法斗、萨摩耶等）：左右横向胶囊，正面更宽更圆润，仍只占 1 段图元。
        let half = 17.5 * hw;
        let rad = (16.8 + 1.2 * fl) * hs;
        let (a, b) = (r.on_head(0.2, half, -0.4), r.on_head(0.2, -half, -0.4));
        r.add((a, rad), (b, rad), Part::Head, 7.0, crown);
    } else {
        let (a, b) = (r.on_head(-1.5, 0.0, 2.0 + 1.0 * fl), r.on_head(3.0, 0.0, -3.0));
        r.add((a, (18.0 + 1.5 * fl) * hs), (b, (16.0 + 1.1 * fl) * hs), Part::Head, 8.0, crown);
    }
    if spec.crown_puff > 0.0 && !worn.hides_ears() {
        // 头顶蓬松毛团（泰迪）：用圆团轮廓表现卷毛蓬头，无需噪点着色。
        let cp = spec.crown_puff;
        let top_a = r.on_head(-1.5, 0.0, 12.0);
        let top_b = r.on_head(-1.5, 0.0, 16.0 * cp);
        r.add((top_a, 11.4 * cp * hs), (top_b, 10.6 * cp * hs), Part::Head, 2.5, crown);
        for side in [1.0f32, -1.0] {
            let sa = r.on_head(-1.0, side * 8.2, 9.5);
            let sb = r.on_head(-1.2, side * 9.8, 12.5 * cp);
            r.add((sa, 9.2 * cp * hs), (sb, 8.6 * cp * hs), Part::Head, 2.5, crown);
        }
    }
    if let Some(m) = &spec.muzzle {
        let (a, b) = (r.on_head(8.0, 0.0, -6.0), r.on_head(m.length, 0.0, -m.drop));
        r.add((a, m.base_radius * hs), (b, m.tip_radius * hs), Part::Muzzle, m.blend, crown);
        if m.jowls > 0.0 {
            let j = m.jowls;
            for side in [1.0f32, -1.0] {
                let ja = r.on_head(m.length + 1.2, side * 5.6, -m.drop - 1.5);
                let jb = r.on_head(m.length - 0.5, side * 7.2, -m.drop - 5.6 * j);
                r.add((ja, 6.2 * j * hs), (jb, 5.2 * j * hs), Part::Muzzle, 3.0, crown);
            }
        }
    }
    if !worn.hides_ears() {
        r.ears(spec.ears.shape, spec.ears.size, spec.head_width);
    }

    r.leg(pose.chest + v3(0.0, 6.0, -3.0), pose.fl, true, spec.leg_length, spec.leg_fluff);
    r.leg(pose.chest + v3(0.0, -6.0, -3.0), pose.fr, true, spec.leg_length, spec.leg_fluff);
    r.leg(hip + v3(-1.0, 7.0, -3.0), pose.hl, false, spec.leg_length, spec.leg_fluff);
    r.leg(hip + v3(-1.0, -7.0, -3.0), pose.hr, false, spec.leg_length, spec.leg_fluff);
    let tail_anchor = r.tail(&spec.tail, spec.coat.fur, tail_upright, hip_r, time, cloak);
    r.extras(&spec.extras, spec, worn, hip_r, chest_r, tail_anchor);
    let dressed_out = r.dress(worn, spec, hip_r, chest_r, time);
    debug_assert!(r.prims.len() <= MAX_PRIMS);

    // 脸的方位、颜色和开关
    let hc = project(r.world(r.on_head(1.2, 0.0, 0.0)));
    let coat = &spec.coat;
    let lum = coat.fur[0] * 0.3 + coat.fur[1] * 0.59 + coat.fur[2] * 0.11;
    let line = coat.fur.map(|x| if lum < 0.25 { x + (1.0 - x) * 0.26 } else { x * 0.72 });
    let nose = spec.nose.as_ref();
    let (eye_col, pupil_col, pupil_size, nose_col) = face_colors(spec, eyes, pose.eye_open, coat_flags);
    let spinner = if state.act == Act::Loading { frac(time * 1.1) } else { -1.0 };
    // 屁股上的小「x」：跟躯干一起走；长尾角色放在尾根与下腹花纹之间（蓬尾按蓬松度略下移），坐姿温和下移避免埋地，短圆尾按尾球相对臀部比例下移。
    let tail_drop = match spec.tail {
        Tail::Long { fluff, lift, .. } => 0.08 * (fluff - 1.0).max(0.0) + if lift < 0.0 { 0.28 } else { 0.0 },
        Tail::Puff { size, .. } => 0.90 * (7.0 * size / hip_r).min(0.55),
        Tail::Paddle { .. } | Tail::Fin { .. } | Tail::Thick { .. } => 0.28,
    };
    let butt_z = ((-axis.z * 0.25).clamp(-0.15, 0.0) - 0.06 - tail_drop).clamp(-0.56, 0.0);
    let butt_x = -(1.0 - butt_z * butt_z).max(0.01).sqrt();
    let butt_local = v3(butt_x, 0.0, butt_z).unit();
    let butt_f = r.view_dir(butt_local);
    let butt_arm = if butt_f.z > 0.15 { (3.1 / hip_r).clamp(0.15, 0.24) } else { 0.0 };
    let body_up = r.view_dir(back.up);
    let butt_l = V3::cross(body_up, butt_f).unit();
    let butt_u = V3::cross(butt_f, butt_l);
    let inv_s2 = std::f32::consts::FRAC_1_SQRT_2;
    let butt_d1 = (butt_l + butt_u) * inv_s2;
    let butt_d2 = (butt_l - butt_u) * inv_s2;
    let uniforms = Uniforms {
        view: [0.0, 0.0, r.prims.len() as f32, time],
        head_c: hc.with((19.0 + 1.4 * fl) * hs),
        head_f: r.view_dir(r.f).with(0.0),
        head_l: r.view_dir(r.l).with(0.43),
        head_u: r.view_dir(r.u).with(0.0),
        fur: rgb(coat.fur, 1.0),
        fur2: rgb(coat.fur2, 1.0),
        eye: rgb(eye_col, 1.0),
        pupil: rgb(pupil_col, 1.0),
        outline: rgb(spec.outline, 1.0),
        line: rgb(line, 1.0),
        inner: maybe(spec.ears.inner),
        socks: maybe(coat.socks),
        muzzle: maybe(spec.muzzle.as_ref().and_then(|m| m.color)),
        nose: nose.map_or([0.0; 4], |n| rgb(nose_col.unwrap_or(n.color), n.reach)),
        p1: [coat.pattern as u8 as f32, 3.4 * spec.outline_width, eyes as u8 as f32, pose.eye_open],
        p2: [pose.mouth, spinner, pupil_size, spec.eyes.size],
        p3: [0.17, flag(spec.ears.shape == EarShape::Round), flag(coat.blaze), flag(spec.ears.both_marked)],
        p4: nose.map_or([0.0; 4], |n| [n.width, n.height, n.drop, flag(n.smile)]),
        butt: butt_f.with(butt_arm),
        butt_d1: butt_d1.with(0.0),
        butt_d2: butt_d2.with(0.0),
        paint: dressed_out.paint,
        hood: dressed_out.hood,
        coat: dressed_out.coat,
        drapes: dressed_out.drapes,
    };
    let tips = [13.0, -13.0].map(|l| r.flat(r.on_head(-4.0, l, 38.0)).y);
    let lead = ((pose.fr.x - pose.fl.x) / 12.0 + 0.5).clamp(0.0, 1.0);
    RigFrame {
        uniforms,
        head: v2(hc.x, hc.y),
        ear_top: v2(hc.x, tips[0].max(tips[1])),
        paw: r.flat(V3::mix(pose.fl, pose.fr, lead) + v3(5.0, 0.0, -4.0)),
        prims: r.prims,
    }
}
