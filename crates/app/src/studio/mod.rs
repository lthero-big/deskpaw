//! Shared by the Windows host and headless screenshot tests.
mod actions;
#[cfg_attr(not(target_os = "macos"), allow(dead_code))]
pub mod host_plan;
pub mod input;
mod pages;
mod paint;
mod preview;
mod wardrobe;
pub use preview::PreviewAction;
use cat_core::{Character, Garment, Look, Outfit, Slot, Wardrobe, Worn};
use cat_settings::{Plaything, Settings};
pub use input::Key;
use paint::Canvas;
pub use paint::Patches;
use std::collections::VecDeque;
use tiny_skia::Pixmap;

pub const PAGE_CHARACTERS: usize = 0;
pub const PAGE_WARDROBE: usize = 1;
pub const PAGE_ACTIONS: usize = 2;
pub const PAGE_SETTINGS: usize = 3;

pub const NAME: &str = "DeskPaw（桌爪）";
/// The same 36-unit paw artwork feeds the title bar and Win32 icon.
pub const PAW: [(i32, i32, i32); 7] =
    [(8, 17, 3), (15, 11, 3), (22, 11, 3), (28, 17, 3), (14, 24, 5), (22, 24, 5), (18, 21, 5)];
pub const BRAND: u32 = 0xd9512c;
pub fn icon_pixels() -> [u32; 1024] {
    std::array::from_fn(|i| {
        let x = ((i % 32) as i32 * 36 + 18) / 32;
        let y = ((31 - i / 32) as i32 * 36 + 18) / 32;
        if PAW.iter().any(|&(a, b, r)| (x - a).pow(2) + (y - b).pow(2) <= r * r) {
            0xffffffff
        } else if (x - x.clamp(11, 25)).pow(2) + (y - y.clamp(11, 25)).pow(2) <= 121 {
            0xff000000 | BRAND
        } else {
            0
        }
    })
}
pub fn name(c: &Character) -> &str {
    match c.id.as_str() {
        "midnight" => "黑猫",
        "marmalade" => "橘猫",
        "tuxedo" => "奶牛猫",
        "calico" => "三花猫",
        "siamese" => "暹罗猫",
        "smoke" => "灰猫",
        "fox" => "狐狸",
        "bunny" => "兔子",
        "bear" => "小熊",
        "puppy" => "小狗",
        "hamster" => "仓鼠",
        "shiba" => "柴犬",
        "corgi" => "柯基",
        "golden" => "金毛",
        "husky" => "哈士奇",
        "border-collie" => "边牧",
        "samoyed" => "萨摩耶",
        "frenchie" => "法斗",
        "poodle" => "泰迪",
        "duck" => "柯尔鸭",
        "sleepy-duck" => "困困鸭",
        _ => &c.name,
    }
}
fn selected(s: &Settings, all: &[Character]) -> usize {
    all.iter().position(|c| c.id == s.selected).unwrap_or(0)
}
/// 读取存档里的原始搭配（不做内置衣橱裁剪，用于判断是否依赖内容包服装）。
pub fn outfit_raw(s: &Settings, c: &Character) -> Outfit {
    s.outfits
        .get(&c.id)
        .and_then(|v| Outfit::parse("outfit", v.to_string().as_bytes()).ok())
        .unwrap_or_else(|| c.outfit.clone())
}
/// 按当前有效衣橱读取搭配并清理不满足 `requires` 的服装。
pub fn outfit_with(s: &Settings, c: &Character, w: &Wardrobe) -> Outfit {
    let mut o = outfit_raw(s, c);
    o.sanitize(w);
    o
}
#[cfg(test)]
pub fn outfit(s: &Settings, c: &Character) -> Outfit {
    outfit_with(s, c, Wardrobe::builtin())
}
/// 搭配的名称，最多八个字，空位为 `\0`。
pub type Label = [char; 8];
fn label(s: &str) -> Label {
    let mut v = ['\0'; 8];
    v.iter_mut().zip(s.trim().chars()).for_each(|(to, c)| *to = c);
    v
}
/// 保存的搭配：在搭配的内容之外多一个 `name`，按当前衣橱清理失效依赖。
fn preset_with(v: &serde_json::Value, w: &Wardrobe) -> Option<(String, Outfit)> {
    let mut v = v.as_object()?.clone();
    let name = v.remove("name").and_then(|n| n.as_str().map(str::to_owned)).unwrap_or_else(|| "搭配".into());
    let mut o = Outfit::parse("preset", serde_json::Value::Object(v).to_string().as_bytes()).ok()?;
    o.sanitize(w);
    Some((name, o))
}
#[cfg(test)]
fn preset(v: &serde_json::Value) -> Option<(String, Outfit)> {
    preset_with(v, Wardrobe::builtin())
}
/// 还没用过的默认名称。
fn unused(s: &Settings) -> String {
    let taken: Vec<_> = s.presets.iter().filter_map(|v| preset_with(v, Wardrobe::builtin())).map(|v| v.0).collect();
    (1..).map(|n| format!("搭配 {n}")).find(|n| !taken.contains(n)).unwrap()
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Field {
    Shortcut(usize),
    Size,
    Opacity,
    OutlineWidth,
    OutlineColor,
    Volume,
    Hide,
    Dot,
    Nap,
    Audio,
    ClickSound,
    Keys,
    Aside,
    Fullscreen,
    Speed,
    Tracks,
    TrackTime,
    AutoUpdate,
    AutoContent,
    ContentRow,
    Version,
    Bat,
    IdleMoves,
    /// 睡醒后、晕倒醒来后多久追光标。
    SleepWait,
    FallWait,
    Chase,
    /// 开机自动启动（以系统实际登记为准，不保存在 settings.json）。
    Autostart,
    /// 启动时打开设置。
    Startup,
}
/// 醒后追光标速度的慢、中、快三档。
pub const LIMITS: [f64; 3] = [1200., 1600., 2400.];
use Field::*;
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Action {
    Record(usize),
    Bind(usize, Option<cat_settings::Hotkey>),
    Page(usize),
    Pick(usize),
    /// 角色页分类筛选；`None` 表示全部。
    CategoryFilter(Option<cat_core::Category>),
    /// 角色页切换当前编辑的毛色部位。
    CoatTab(usize),
    /// 修改当前角色指定毛色部位的颜色。
    CoatColor(usize, u32),
    /// 打开当前角色指定毛色部位的取色弹窗。
    CoatPalette(usize),
    /// 恢复当前角色的默认毛色。
    CoatReset,
    /// 动作页选中/取消选中某个闲置小动作卡片（选中时播放预览）。
    SelectIdleMove(usize),
    /// 动作页单独开关某个闲置小动作。
    ToggleIdleMove(usize),
    /// 动作页点击「试一下」让桌面上的宠物马上做一次。
    TryIdleMove(usize),
    Follow(bool),
    Toggle(Field),
    Slide(Field),
    /// 点击数值进入直接输入状态。
    EditNumber(Field),
    /// 直接写入数值（放在 Edit.1 中，使用界面显示单位）。
    SetNumber(Field),
    /// 加减按钮，每次一档。
    Step(Field, i32),
    Limit(usize),
    CheckUpdate,
    OpenFolder,
    InstallUpdate,
    ContentAction,
    ToyPick(usize),
    TrackPick(usize),
    /// 换装页切换部位（0..7 为部位，7 为套装）。
    Tab(usize),
    /// 头饰分组筛选（0 全部、1 帽饰、2 头套、3 主题）。
    HeadGroup(usize),
    Wear(Slot, Option<usize>),
    Palette(Slot, usize),
    Color(Slot, usize, u32),
    OutlineColorPick(Option<u32>),
    OutlinePalette,
    /// 取色框里的饱和度与明度、色相、十六进制输入框和复制按钮。
    Shade,
    Hue,
    FocusColorInput,
    CopyColor,
    Random,
    Clear,
    Save,
    ConfirmSave(Label),
    Load(usize),
    /// 一键穿齐内置套装。
    LoadSet(usize),
    Delete(usize),
    ConfirmDelete(usize),
    Cancel,
    /// 点在弹窗的空白处，什么也不做。
    Hold,
    /// 左侧实时预览与放大弹层内互动（仅在设置窗口内发生，不影响桌面宠物）。
    Preview(PreviewAction),
    Close,
}
use Action::*;
impl Action {
    pub fn changes_outfit(self) -> bool {
        match self {
            Wear(..) | Color(..) | Load(_) | LoadSet(_) | Clear | Random => true,
            // Pick 重建场景，毛色及描边由 Scene::apply 单独同步。
            Record(_) | Bind(..) | Page(_) | Pick(_) | CategoryFilter(_) | CoatTab(_) | CoatColor(..)
            | CoatPalette(_) | CoatReset | SelectIdleMove(_) | ToggleIdleMove(_) | TryIdleMove(_) | Follow(_)
            | Toggle(_) | Slide(_) | EditNumber(_) | SetNumber(_) | Step(..) | Limit(_) | CheckUpdate | OpenFolder
            | ContentAction | InstallUpdate | ToyPick(_) | TrackPick(_) | Tab(_) | HeadGroup(_) | Palette(..) | OutlineColorPick(_)
            | OutlinePalette | Shade | Hue | FocusColorInput | CopyColor | Save | ConfirmSave(_) | Delete(_)
            | ConfirmDelete(_) | Cancel | Hold | Preview(_) | Close => false,
        }
    }
}

/// 一次修改：操作、滑块位置和随机种子。
pub type Edit = (Action, f64, u64);

/// 设置窗口编辑时需要的只读目录视图（内置或内容包合并后的目录）。
#[derive(Clone, Copy)]
pub struct CatalogView<'a> {
    pub characters: &'a [Character],
    pub wardrobe: &'a Wardrobe,
    pub sets: &'a cat_core::SetLibrary,
    pub moves: &'a cat_core::MoveLibrary,
    pub toys: &'a cat_core::ToyLibrary,
    pub footprints: &'a cat_core::FootprintLibrary,
}

impl<'a> CatalogView<'a> {
    pub fn builtin(characters: &'a [Character]) -> Self {
        Self {
            characters,
            wardrobe: Wardrobe::builtin(),
            sets: cat_core::SetLibrary::builtin(),
            moves: cat_core::MoveLibrary::builtin(),
            toys: cat_core::ToyLibrary::builtin(),
            footprints: cat_core::FootprintLibrary::builtin(),
        }
    }

    pub fn from_catalog(catalog: &'a cat_update::content::Catalog) -> Self {
        Self {
            characters: &catalog.characters,
            wardrobe: &catalog.wardrobe,
            sets: &catalog.sets,
            moves: &catalog.moves,
            toys: &catalog.toys,
            footprints: &catalog.footprints,
        }
    }
}

pub fn edit(s: &mut Settings, cat: CatalogView<'_>, a: Action, value: f64, seed: u64) {
    let all = cat.characters;
    let w = cat.wardrobe;
    let moves = cat.moves;
    let c = &all[selected(s, all)];

    match a {
        Pick(i) => {
            if let Some(ch) = all.get(i) {
                s.selected = ch.id.clone();
            }
        }
        CategoryFilter(cat_filter) => s.character_category = cat_filter.map_or("all", cat_core::Category::key).into(),
        ToggleIdleMove(i) => {
            if let Some(mv) = moves.items().get(i) {
                s.toggle_idle_move(mv.id());
            }
        }
        SelectIdleMove(_) | TryIdleMove(_) => (),
        Follow(on) => s.follow_cursor = on,
        Toggle(Hide) => s.hide_pointer = !s.hide_pointer,
        Toggle(Dot) if s.hide_pointer => s.show_dot = !s.show_dot,
        Toggle(Nap) => s.naps = !s.naps,
        Toggle(Audio) => s.sounds = !s.sounds,
        Toggle(Keys) => s.keyboard_interact = !s.keyboard_interact,
        Toggle(Aside) => s.step_aside = !s.step_aside,
        Toggle(Fullscreen) => s.hide_fullscreen = !s.hide_fullscreen,
        Slide(f) if input::numeric_spec(f).is_some() => {
            let allowed = match f {
                Volume => s.sounds,
                TrackTime => s.track != cat_settings::Track::Off && cat.footprints.has_surface(s.track.as_str()),
                OutlineWidth => !matches!(c.look, Look::Picture(_)),
                _ => true,
            };
            if allowed {
                let spec = input::numeric_spec(f).unwrap();
                spec.write(s, spec.from_fraction(value));
            }
        }
        SetNumber(f) if input::numeric_spec(f).is_some() => {
            let allowed = match f {
                Volume => s.sounds,
                TrackTime => s.track != cat_settings::Track::Off && cat.footprints.has_surface(s.track.as_str()),
                OutlineWidth => !matches!(c.look, Look::Picture(_)),
                _ => true,
            };
            if allowed {
                let spec = input::numeric_spec(f).unwrap();
                spec.write(s, value);
            }
        }
        Toggle(ClickSound) if s.sounds => s.click_sound = !s.click_sound,
        Toggle(AutoContent) => s.auto_content = !s.auto_content,
        Toggle(AutoUpdate) => s.auto_update = !s.auto_update,
        Toggle(Startup) => s.open_settings_on_start = !s.open_settings_on_start,
        Toggle(Bat) => s.bat_cursor = !s.bat_cursor,
        Toggle(IdleMoves) => s.idle_moves = !s.idle_moves,
        Step(Speed, d) => s.follow_speed = (s.follow_speed + d as f64).clamp(1., 120.),
        Step(SleepWait, d) => s.sleep_wait = (s.sleep_wait + d as f64 / 2.).clamp(0., 5.),
        Step(FallWait, d) => s.fall_wait = (s.fall_wait + d as f64 / 2.).clamp(0., 5.),
        Limit(i) if i < LIMITS.len() => s.chase_limit = LIMITS[i],
        ToyPick(i) => {
            s.toy = match i {
                0 => Plaything::None,
                1 => Plaything::Any,
                _ => match cat.toys.items().get(i - 2) {
                    Some(spec) => Plaything::parse(spec.id()),
                    None => return,
                },
            };
        }
        TrackPick(i) => {
            s.track = if i == 0 {
                cat_settings::Track::Off
            } else {
                match cat.footprints.surfaces().get(i - 1) {
                    Some(surf) => cat_settings::Track::parse(&surf.id),
                    None => return,
                }
            };
        }
        _ if matches!(c.look, Look::Picture(_)) => (),
        CoatColor(k, rgb) => {
            let slots = c.color_slots();
            if let Some(slot) = slots.get(k) {
                let rgb = rgb & 0x00ff_ffff;
                if rgb == wardrobe::hex(slot.default) {
                    s.set_coat_color(&c.id, slot.key, None);
                } else {
                    s.set_coat_color(&c.id, slot.key, Some(rgb));
                }
            }
        }
        CoatReset => s.reset_coat(&c.id),
        OutlineColorPick(color) if s.outline_width > 0. => {
            s.outline_color = color.map(|n| format!("{n:06X}"));
        }
        ConfirmSave(label) => {
            let name: String = label.iter().take_while(|c| **c != '\0').collect();
            let mut v = outfit_with(s, c, w).to_json();
            v["name"] = if name.is_empty() { unused(s) } else { name }.into();
            s.presets.push(v)
        }
        ConfirmDelete(i) if i < s.presets.len() => {
            s.presets.remove(i);
        }
        Load(i) if i < s.presets.len() => {
            if let Some((_, o)) = preset_with(&s.presets[i], w) {
                s.outfits.insert(c.id.clone(), o.to_json());
            }
        }
        LoadSet(i) => {
            let available = cat.sets.available(w);
            if let Some(set) = available.get(i) {
                s.outfits.insert(c.id.clone(), set.outfit.to_json());
            }
        }
        Wear(..) | Color(..) | Random | Clear => {
            let mut o = outfit_with(s, c, w);
            match a {
                Wear(slot, i) => {
                    let worn = i
                        .and_then(|j| w.items().get(j))
                        .filter(|g| g.slot == slot)
                        .map(|g| Worn::new(&g.id));
                    if i.is_none() || worn.is_some() {
                        o.wear_slot(slot, worn, w);
                    }
                }
                Color(slot, k, rgb) => {
                    if let Some(mut item) = o.get(slot).cloned() {
                        if let Some(g) = w.get(&item.item) {
                            item.colors.extend_from_slice(&g.colors[item.colors.len().min(g.colors.len())..]);
                            if let Some(v) = item.colors.get_mut(k) {
                                *v = wardrobe::rgb(rgb);
                            }
                            o.set(slot, Some(item));
                        }
                    }
                }
                Random => o = Outfit::random(w, seed),
                Clear => o = Outfit::default(),
                _ => (),
            }
            s.outfits.insert(c.id.clone(), o.to_json());
        }
        _ => (),
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum MovePlay {
    /// 点击卡片选中：循环播放直到再次点击或切页。
    Loop(String),
    /// 点击「试一下」：只播放一遍后自动回到静止。
    Once(String),
}
impl MovePlay {
    fn id(&self) -> &str {
        match self {
            Self::Loop(id) | Self::Once(id) => id,
        }
    }
}

#[derive(Default)]
pub struct Shortcuts {
    pub recording: Option<usize>,
    pub busy: [bool; 6],
    pub error: Option<(usize, String)>,
}
pub struct Studio {
    pub shortcuts: Shortcuts,
    pub settings: Settings,
    update: crate::update::UpdateInfo,
    autostart: crate::autostart::AutostartState,
    all: Vec<Character>,
    wardrobe: Wardrobe,
    sets: cat_core::SetLibrary,
    moves: cat_core::MoveLibrary,
    toys: cat_core::ToyLibrary,
    footprints: cat_core::FootprintLibrary,
    page: usize,
    scroll: i32,
    /// 最近一次绘制算出的当前页最大滚动值，用于顶/底边界提前剪枝避免无效重绘。
    scroll_max: Option<i32>,
    /// 换装页正在看的标签，`0..Slot::ALL.len()` 为部位，`Slot::ALL.len()` 为套装。
    slot: usize,
    /// 头饰分组筛选（0 全部、1 帽饰、2 头套、3 主题）。
    head_group: usize,
    /// 角色页正在编辑的毛色部位序号。
    coat_slot: usize,
    /// 动作页当前鼠标悬停或选中的闲置小动作（平时静止，悬停或选中时才播放）。
    hovered_move: Option<String>,
    /// 点「试一下」后若光标停在同一张卡片上，等移开再重新触发悬停，避免单次播放变成无限循环。
    hover_suppressed: Option<String>,
    move_play: Option<MovePlay>,
    move_anim_start: Option<f32>,
    move_stage: Option<(String, paint::Rect, i32)>,
    move_cards: Vec<(paint::Rect, String)>,
    /// 换装页当前可见的可悬停试穿卡片，以及当前悬停试穿中的卡片。
    wardrobe_cards: Vec<(paint::Rect, Action, String)>,
    hovered_wardrobe: Option<Action>,
    preview: preview::Preview,
    popup: Option<Action>,
    /// 正在拖动的控件和它的范围。
    drag: Option<(Action, paint::Rect)>,
    /// 取色框的当前颜色。灰色没有色相，所以要单独记住。
    hsv: [f32; 3],
    /// 正在输入的搭配名称。`fresh` 表示还是默认名称，一输入就整个换掉。
    typing: String,
    fresh: bool,
    /// 正在直接输入的滑动条或步进器数值。
    numeric_edit: Option<input::NumericEdit>,
    /// 取色弹窗里的十六进制颜色输入框状态。
    color_edit: Option<input::ColorEdit>,
    /// 界面按钮请求写入系统剪贴板的文本。
    clipboard_out: Option<String>,
    /// 单次交互产生多条修改时（例如失焦提交数值同时点击其他控件），按顺序排队的后续修改。
    queued: VecDeque<Edit>,
    /// 是否按 macOS 设置页排版（隐藏仅 Windows 生效项，默认跟随目标平台）。
    macos_layout: bool,
    canvas: Canvas,
    dirty: bool,
    /// 仅右侧内容区因滚动需要局部重绘（左侧实时预览与顶部导航栏保持原位，不整窗重画）。
    scroll_only: bool,
    /// 下一帧要给出整个窗口，而不只是预览。
    full: bool,
    replay_in: u8,
    seed: u64,
}
impl Studio {
    pub fn new(settings: Settings, scale: f32, gpu: cat_render::Offscreen) -> Result<Self, String> {
        let all = cat_core::builtins();
        let wardrobe = Wardrobe::builtin().clone();
        let idx = selected(&settings, &all);
        let c0 = &all[idx];
        let o0 = outfit_with(&settings, c0, &wardrobe);
        let coat0: Vec<_> = settings.coat_colors(&c0.id).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let outline0 = (settings.outline_width as f32, settings.outline_rgb());
        let preview = preview::Preview::new(c0, o0, &wardrobe, coat0, outline0);
        Ok(Self {
            settings,
            shortcuts: Shortcuts::default(),
            update: crate::update::UpdateInfo::off(),
            autostart: crate::autostart::AutostartState::off(),
            all,
            wardrobe,
            sets: cat_core::SetLibrary::builtin().clone(),
            moves: cat_core::MoveLibrary::builtin().clone(),
            toys: cat_core::ToyLibrary::builtin().clone(),
            footprints: cat_core::FootprintLibrary::builtin().clone(),
            page: PAGE_CHARACTERS,
            scroll: 0,
            scroll_max: None,
            slot: 0,
            head_group: 0,
            coat_slot: 0,
            hovered_move: None,
            hover_suppressed: None,
            move_play: None,
            move_anim_start: None,
            move_stage: None,
            move_cards: Vec::new(),
            wardrobe_cards: Vec::new(),
            hovered_wardrobe: None,
            preview,
            popup: None,
            drag: None,
            hsv: [0.; 3],
            typing: String::new(),
            fresh: false,
            numeric_edit: None,
            color_edit: None,
            clipboard_out: None,
            queued: VecDeque::new(),
            macos_layout: cfg!(target_os = "macos"),
            canvas: Canvas::new(scale, gpu)?,
            dirty: true,
            scroll_only: false,
            full: true,
            replay_in: Self::REPLAY_DELAY,
            seed: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_nanos()
                as u64,
        })
    }
    /// 当前是否处于活跃预览互动中（用于按需驱动刷新，无互动时不提高刷新率）。
    pub fn is_interacting(&self) -> bool {
        self.preview.is_interacting()
    }
    /// 窗口刷新间隔：无互动时保持原 33ms（30Hz），绝不提高无互动刷新率。
    pub fn frame_interval(&self) -> std::time::Duration {
        if self.is_interacting() {
            std::time::Duration::from_secs_f64(1.0 / 60.0)
        } else {
            std::time::Duration::from_millis(33)
        }
    }
    #[cfg(test)]
    pub fn set_macos_layout(&mut self, on: bool) {
        self.macos_layout = on;
        self.scroll_max = None;
        self.dirty = true;
    }
    /// 放大预览弹层是否已打开。
    #[cfg(test)]
    pub fn preview_zoomed(&self) -> bool {
        self.preview.zoomed()
    }
    fn synced_move(&self) -> Option<cat_core::IdleMove> {
        self.hovered_move
            .as_deref()
            .or_else(|| self.move_play.as_ref().map(MovePlay::id))
            .and_then(|id| self.moves.get(id).cloned())
    }
    fn sync_preview_appearance(&mut self) {
        let idx = selected(&self.settings, &self.all);
        let c = &self.all[idx];
        let o = outfit_with(&self.settings, c, &self.wardrobe);
        let coat: Vec<_> = self.settings.coat_colors(&c.id).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        let outline = (self.settings.outline_width as f32, self.settings.outline_rgb());
        self.preview.sync_appearance(c, o, &self.wardrobe, coat, outline);
    }
    fn clear_wardrobe_hover(&mut self) {
        if self.hovered_wardrobe.take().is_some() {
            self.dirty = true;
        }
        if self.preview.clear_hover_outfit(&self.wardrobe) {
            self.dirty = true;
        }
    }
    fn hover_outfit_for(&self, action: Action) -> Option<Outfit> {
        let c = &self.all[selected(&self.settings, &self.all)];
        if matches!(c.look, Look::Picture(_)) {
            return None;
        }
        match action {
            Wear(slot, idx) => {
                let mut o = outfit_with(&self.settings, c, &self.wardrobe);
                let worn = idx
                    .and_then(|j| self.wardrobe.items().get(j))
                    .filter(|g| g.slot == slot)
                    .map(|g| Worn::new(&g.id));
                if idx.is_none() || worn.is_some() {
                    o.wear_slot(slot, worn, &self.wardrobe);
                    Some(o)
                } else {
                    None
                }
            }
            LoadSet(i) => self.sets.available(&self.wardrobe).get(i).map(|set| set.outfit.clone()),
            _ => None,
        }
    }
    pub fn gpu(&self) -> &cat_render::Offscreen {
        self.canvas.gpu()
    }
    /// 显卡出错后换一个设备继续，当前页面和没保存的输入都保留。
    pub fn replace_gpu(&mut self, gpu: cat_render::Offscreen) {
        self.canvas.replace_gpu(gpu);
        self.replay_in = Self::REPLAY_DELAY;
        self.dirty = true;
    }
    pub fn resize(&mut self, scale: f32) {
        self.dirty |= self.canvas.resize(scale);
    }
    pub fn jump_to(&mut self, page: usize) -> Option<Edit> {
        // 内容提醒可从任意页面直接跳转，甚至重新进入当前页，不会经过标签点击。
        let committed = self.blur();
        self.drag = None;
        self.color_edit = None;
        self.hovered_move = None;
        self.hover_suppressed = None;
        self.move_play = None;
        self.move_anim_start = None;
        self.preview.set_zoomed(false);
        self.preview.set_action_sync(None);
        self.sync_preview_appearance();
        self.page = page;
        self.scroll = 0;
        self.scroll_max = None;
        self.popup = None;
        self.dirty = true;
        self.scroll_only = false;
        self.expose();
        committed
    }
    pub fn update_info(&mut self, info: crate::update::UpdateInfo) {
        self.update = info;
        self.dirty = true;
    }
    pub fn autostart(&self) -> &crate::autostart::AutostartState {
        &self.autostart
    }
    pub fn set_autostart(&mut self, state: crate::autostart::AutostartState) {
        if self.autostart != state {
            self.autostart = state;
            self.dirty = true;
        }
    }
    /// 运行中收到新的内容包目录：立即刷新角色页、换装页、套装、动作页、玩具与脚印设置。
    pub fn set_catalog(&mut self, catalog: &cat_update::content::Catalog) {
        self.all = catalog.characters.clone();
        self.wardrobe = catalog.wardrobe.clone();
        self.sets = catalog.sets.clone();
        self.moves = catalog.moves.clone();
        self.toys = catalog.toys.clone();
        self.footprints = catalog.footprints.clone();
        self.canvas.clear_catalog_cache();
        if self.hovered_move.as_deref().is_some_and(|id| self.moves.get(id).is_none()) {
            self.hovered_move = None;
            self.move_anim_start = None;
        }
        if self.hover_suppressed.as_deref().is_some_and(|id| self.moves.get(id).is_none()) {
            self.hover_suppressed = None;
        }
        if self.move_play.as_ref().is_some_and(|p| self.moves.get(p.id()).is_none()) {
            self.move_play = None;
            self.move_anim_start = None;
        }
        if self.move_stage.as_ref().is_some_and(|(id, _, _)| self.moves.get(id).is_none()) {
            self.move_stage = None;
        }
        self.move_cards.retain(|(_, id)| self.moves.get(id).is_some());
        if let Some(Palette(slot, k)) = self.popup {
            let o = outfit_with(&self.settings, &self.all[selected(&self.settings, &self.all)], &self.wardrobe);
            if wardrobe::worn(&self.wardrobe, &o, slot).and_then(|w| w.1.get(k).copied()).is_none() {
                self.popup = None;
                self.color_edit = None;
            }
        }
        if let Some(CoatPalette(k)) = self.popup {
            let slots = self.all[selected(&self.settings, &self.all)].color_slots();
            if k >= slots.len() {
                self.popup = None;
                self.color_edit = None;
            }
        }
        self.coat_slot = 0;
        self.clear_wardrobe_hover();
        self.preview.set_moves(catalog.moves.clone());
        let mv = self.synced_move();
        self.preview.set_action_sync(mv);
        self.sync_preview_appearance();
        self.scroll_max = None;
        self.dirty = true;
    }
    pub fn sync(&mut self, s: Settings) {
        if self.settings.selected != s.selected {
            self.coat_slot = 0;
        }
        self.settings = s;
        self.popup = None;
        self.drag = None;
        self.hovered_move = None;
        self.hover_suppressed = None;
        self.move_anim_start = None;
        self.numeric_edit = None;
        self.color_edit = None;
        self.clear_wardrobe_hover();
        self.preview.set_action_sync(None);
        self.sync_preview_appearance();
        self.scroll_max = None;
        self.dirty = true;
    }
    pub fn leave(&mut self) {
        self.hover_suppressed = None;
        if self.hovered_move.take().is_some() {
            self.move_anim_start = None;
            let mv = self.synced_move();
            self.preview.set_action_sync(mv);
            self.dirty = true;
        }
        self.clear_wardrobe_hover();
        if self.preview.leave() {
            self.dirty = true;
        }
    }
    pub fn layout_changed(&mut self) {
        self.dirty = true;
    }
    pub fn cancel_record(&mut self) {
        if self.shortcuts.recording.take().is_some() {
            self.dirty = true;
        }
    }
    pub fn key_result(&mut self, keys: cat_settings::Hotkeys, busy: [bool; 6], failed: Option<usize>) {
        self.settings.hotkeys = keys;
        self.shortcuts.busy = busy;
        if let Some(i) = failed {
            self.shortcuts.error = Some((i, "系统或其他程序占用，原键保留".into()));
        }
        self.dirty = true;
    }
    pub fn record_key(&mut self, k: cat_settings::Hotkey) -> Option<Edit> {
        let i = self.shortcuts.recording?;
        if matches!(k.vk, 16..=18 | 91 | 92 | 160..=165) {
            return None;
        }
        self.cancel_record();
        if k.vk == 27 {
            return None;
        }
        if !k.valid() {
            let msg = if cfg!(target_os = "macos") {
                "请加 Ctrl、Option 或 Cmd，或单按 F1–F12"
            } else {
                "请加 Ctrl、Alt 或 Win，或单按 F1–F12"
            };
            self.shortcuts.error = Some((i, msg.into()));
            return None;
        }
        self.bind(i, Some(k))
    }
    fn bind(&mut self, i: usize, key: Option<cat_settings::Hotkey>) -> Option<Edit> {
        if let Some(j) =
            self.settings.hotkeys.iter().position(|k| key.is_some() && *k == key && self.settings.hotkeys[i] != key)
        {
            self.shortcuts.error = Some((i, format!("与「{}」重复", pages::LABELS[j])));
            return None;
        }
        Some((Bind(i, key), 0., 0))
    }
    /// 当前页面是否按像素（逻辑点）滚动，供触控板平滑滚动判定使用。
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub fn is_pixel_scroll_page(&self) -> bool {
        !self.preview.zoomed() && matches!(self.page, PAGE_CHARACTERS | PAGE_WARDROBE | PAGE_ACTIONS)
    }

    fn apply_scroll_target(&mut self, next: i32) -> bool {
        let mut changed = false;
        if self.shortcuts.recording.take().is_some() {
            self.dirty = true;
            changed = true;
        }
        let prev_dirty = self.dirty;
        self.clear_wardrobe_hover();
        if self.dirty != prev_dirty {
            changed = true;
        }
        if let Some(e) = self.commit_numeric() {
            self.queued.push_back(e);
            changed = true;
        }
        if next != self.scroll {
            self.scroll = next;
            if !self.dirty {
                self.scroll_only = true;
            }
            changed = true;
        }
        changed
    }

    /// 按离散滚轮格数（像素页每格 48dp，设置页每格 1 行）滚动；已贴顶或贴底且无状态变化时返回 `false`。
    pub fn scroll_steps(&mut self, delta: i32) -> bool {
        if delta == 0 {
            return false;
        }
        if self.popup.is_some() {
            self.cancel_record();
            return false;
        }
        if self.preview.zoomed() {
            self.cancel_record();
            if self.preview.step_zoom_wheel(delta) {
                self.dirty = true;
                return true;
            }
            return false;
        }
        match self.page {
            PAGE_CHARACTERS | PAGE_WARDROBE | PAGE_ACTIONS => self.scroll_pixels(delta.saturating_mul(48)),
            PAGE_SETTINGS => {
                let max = pages::overflow_for(&self.footprints, self.macos_layout);
                let next = (self.scroll + delta).clamp(0, max);
                self.apply_scroll_target(next)
            }
            _ => false,
        }
    }

    /// 按逻辑点平滑滚动（供 macOS 触控板含惯性滚动使用）；已贴顶或贴底且无状态变化时返回 `false`。
    pub fn scroll_pixels(&mut self, delta_dp: i32) -> bool {
        if delta_dp == 0 {
            return false;
        }
        if self.popup.is_some() {
            self.cancel_record();
            return false;
        }
        if self.preview.zoomed() {
            let step = if delta_dp > 0 { 1 } else { -1 };
            return self.scroll_steps(step);
        }
        match self.page {
            PAGE_CHARACTERS | PAGE_WARDROBE | PAGE_ACTIONS => {
                let c = &self.all[selected(&self.settings, &self.all)];
                if self.page == PAGE_WARDROBE && matches!(c.look, Look::Picture(_)) {
                    return false;
                }
                let max = self.scroll_max.unwrap_or(i32::MAX / 2);
                let next = (self.scroll + delta_dp).clamp(0, max);
                self.apply_scroll_target(next)
            }
            PAGE_SETTINGS => {
                let steps = delta_dp / 46;
                if steps != 0 { self.scroll_steps(steps) } else { false }
            }
            _ => false,
        }
    }

    pub fn wheel(&mut self, delta: i32) {
        let _ = self.scroll_steps(delta);
    }
    pub fn release(&mut self) -> bool {
        self.drag = None;
        let changed = self.preview.release();
        if changed {
            self.dirty = true;
        }
        changed
    }
    fn is_color_popup(&self) -> bool {
        matches!(self.popup, Some(Palette(..) | OutlinePalette | CoatPalette(..)))
    }
    /// 当前是否有文本/数值/颜色输入框处于活跃编辑状态。
    pub fn editing(&self) -> bool {
        self.numeric_edit.is_some() || matches!(self.popup, Some(Save)) || self.is_color_popup()
    }
    /// 取出排队中的后续修改（例如提交数值同时点击其他按钮）。
    pub fn take_edit(&mut self) -> Option<Edit> {
        self.queued.pop_front()
    }
    /// 取出界面“复制”按钮生成的剪贴板文本。
    pub fn take_copy(&mut self) -> Option<String> {
        self.clipboard_out.take()
    }
    /// 设置窗口失去焦点或开始拖动标题栏时，提交当前正在编辑的数值。
    pub fn blur(&mut self) -> Option<Edit> {
        self.cancel_record();
        self.clear_wardrobe_hover();
        if self.preview.leave() {
            self.dirty = true;
        }
        if let Some(ce) = &mut self.color_edit {
            ce.focused = false;
            self.dirty = true;
        }
        self.commit_numeric()
    }
    fn emit(&mut self, first: Option<Edit>, second: Option<Edit>) -> Option<Edit> {
        match (first, second) {
            (Some(a), Some(b)) => {
                self.queued.push_back(b);
                Some(a)
            }
            (Some(a), None) => Some(a),
            (None, b) => b,
        }
    }
    fn commit_numeric(&mut self) -> Option<Edit> {
        let edit = self.numeric_edit.take()?;
        self.dirty = true;
        let spec = input::numeric_spec(edit.field)?;
        let parsed = spec.parse(&edit.input.text)?;
        if (parsed - spec.read_with(&self.settings, &self.footprints)).abs() < 1e-6 {
            return None;
        }
        self.apply(SetNumber(edit.field), parsed)
    }
    fn open_numeric(&mut self, field: Field) {
        let c = &self.all[selected(&self.settings, &self.all)];
        if !pages::field_enabled(field, c, &self.settings, &self.update, &self.footprints) {
            return;
        }
        let Some(spec) = input::numeric_spec(field) else { return };
        self.numeric_edit = Some(input::NumericEdit::open(spec, &self.settings, &self.footprints));
        self.ensure_field_visible(field);
        self.dirty = true;
    }
    fn ensure_field_visible(&mut self, field: Field) {
        if self.page != PAGE_SETTINGS {
            return;
        }
        let Some(row) = pages::field_row_for(field, &self.footprints, self.macos_layout) else { return };
        let max = pages::overflow_for(&self.footprints, self.macos_layout);
        if row < self.scroll {
            self.scroll = row.clamp(0, max);
        } else if row >= self.scroll + 10 {
            self.scroll = (row - 9).clamp(0, max);
        }
    }
    fn apply_color_input(&mut self) -> Option<Edit> {
        let ce = self.color_edit.as_mut()?;
        ce.copied = false;
        self.dirty = true;
        match input::parse_hex_color(&ce.input.text) {
            Some(rgb) => {
                ce.invalid = false;
                self.hsv = wardrobe::to_hsv(rgb);
                match self.popup {
                    Some(Palette(slot, k)) => self.apply(Color(slot, k, rgb), 0.),
                    Some(OutlinePalette) => self.apply(OutlineColorPick(Some(rgb)), 0.),
                    Some(CoatPalette(k)) => self.apply(CoatColor(k, rgb), 0.),
                    _ => None,
                }
            }
            None => {
                ce.invalid = true;
                None
            }
        }
    }
    pub fn input(&mut self, x: i32, y: i32, down: bool) -> Option<Edit> {
        if down {
            self.cancel_record();
            self.shortcuts.error = None;
            self.drag = None;
            let hit = self.canvas.hits.iter().rev().find(|(r, _)| r.contains(x, y)).copied();
            // 再次点击当前正在编辑的数值框：取消全选、保留编辑状态
            if let Some((_, EditNumber(f))) = hit {
                if let Some(edit) = &mut self.numeric_edit {
                    if edit.field == f {
                        if edit.input.selected_all {
                            edit.input.clear_selection();
                            edit.input.move_end();
                        }
                        self.dirty = true;
                        return None;
                    }
                }
            }
            let committed = self.commit_numeric();
            let open = self.popup.take();
            self.clear_wardrobe_hover();
            self.dirty = true;
            let Some((r, a)) = hit else {
                self.color_edit = None;
                return committed;
            };
            match a {
                Preview(pa) => {
                    self.color_edit = None;
                    self.preview.trigger(pa, x, y);
                    return committed;
                }
                Record(i) => {
                    self.shortcuts.recording = Some(i);
                    return committed;
                }
                Bind(i, k) => {
                    let next = self.bind(i, k);
                    return self.emit(committed, next);
                }
                Page(i) => {
                    self.page = i;
                    self.scroll = 0;
                    self.scroll_max = None;
                    self.hovered_move = None;
                    self.hover_suppressed = None;
                    if i != PAGE_ACTIONS {
                        self.move_play = None;
                        self.preview.set_action_sync(None);
                    }
                    self.move_anim_start = None;
                    self.color_edit = None;
                    return committed;
                }
                CategoryFilter(cat) => {
                    self.scroll = 0;
                    self.scroll_max = None;
                    self.color_edit = None;
                    let next = self.apply(CategoryFilter(cat), 0.);
                    return self.emit(committed, next);
                }
                SelectIdleMove(idx) => {
                    self.color_edit = None;
                    self.hover_suppressed = None;
                    if let Some(id) = self.moves.items().get(idx).map(|m| m.id().to_owned()) {
                        self.move_play = if self.move_play.as_ref() == Some(&MovePlay::Loop(id.clone())) {
                            None
                        } else {
                            Some(MovePlay::Loop(id))
                        };
                        let mv = self.synced_move();
                        self.preview.set_action_sync(mv);
                    }
                    self.move_anim_start = None;
                    return committed;
                }
                TryIdleMove(idx) => {
                    self.color_edit = None;
                    self.hovered_move = None;
                    if let Some(mv) = self.moves.items().get(idx).cloned() {
                        let id = mv.id().to_owned();
                        self.hover_suppressed = Some(id.clone());
                        self.move_play = Some(MovePlay::Once(id));
                        self.preview.set_action_sync(Some(mv));
                        self.move_anim_start = None;
                        self.seed = self.seed.wrapping_add(1);
                        let next = Some((TryIdleMove(idx), 0., self.seed));
                        return self.emit(committed, next);
                    }
                    return committed;
                }
                Tab(i) => {
                    self.slot = i;
                    self.head_group = 0;
                    self.scroll = 0;
                    self.scroll_max = None;
                    return None;
                }
                HeadGroup(g) => {
                    self.head_group = g;
                    self.scroll = 0;
                    self.scroll_max = None;
                    self.color_edit = None;
                    return committed;
                }
                CoatTab(k) => {
                    self.coat_slot = k;
                    self.color_edit = None;
                    return committed;
                }
                Pick(idx) => {
                    self.coat_slot = 0;
                    self.color_edit = None;
                    let next = self.apply(Pick(idx), 0.);
                    return self.emit(committed, next);
                }
                EditNumber(f) => {
                    self.color_edit = None;
                    self.open_numeric(f);
                    return committed;
                }
                Palette(slot, k) => {
                    // 点在取色框自己的空白处时保持原样
                    if open != Some(a) {
                        let o = outfit_with(&self.settings, &self.all[selected(&self.settings, &self.all)], &self.wardrobe);
                        let now = wardrobe::worn(&self.wardrobe, &o, slot).and_then(|w| w.1.get(k).copied());
                        let color = now?;
                        self.hsv = wardrobe::to_hsv(color);
                        self.color_edit = Some(input::ColorEdit::new(color));
                    } else if let Some(ce) = &mut self.color_edit {
                        ce.focused = false;
                    }
                    self.popup = Some(a);
                    return committed;
                }
                CoatPalette(k) => {
                    if open != Some(a) {
                        let c = &self.all[selected(&self.settings, &self.all)];
                        let slots = c.color_slots();
                        let Some(slot) = slots.get(k) else {
                            self.color_edit = None;
                            return committed;
                        };
                        let color = self.settings.coat_hex(&c.id, slot.key).unwrap_or_else(|| wardrobe::hex(slot.default));
                        self.coat_slot = k;
                        self.hsv = wardrobe::to_hsv(color);
                        self.color_edit = Some(input::ColorEdit::new(color));
                    } else if let Some(ce) = &mut self.color_edit {
                        ce.focused = false;
                    }
                    self.popup = Some(a);
                    return committed;
                }
                OutlinePalette => {
                    if open != Some(a) {
                        let c = &self.all[selected(&self.settings, &self.all)];
                        let base = match &c.look {
                            Look::Quadruped(q) => wardrobe::hex(q.outline),
                            Look::Biped(b) => wardrobe::hex(b.outline),
                            Look::Picture(p) => wardrobe::hex(p.outline),
                        };
                        let color = self.settings.outline_hex().unwrap_or(base);
                        self.hsv = wardrobe::to_hsv(color);
                        self.color_edit = Some(input::ColorEdit::new(color));
                    } else if let Some(ce) = &mut self.color_edit {
                        ce.focused = false;
                    }
                    self.popup = Some(a);
                    return committed;
                }
                FocusColorInput => {
                    self.popup = open;
                    if let Some(ce) = &mut self.color_edit {
                        if !ce.focused {
                            ce.focused = true;
                            ce.input.select_all();
                        } else if ce.input.selected_all {
                            ce.input.clear_selection();
                            ce.input.move_end();
                        } else {
                            ce.input.move_end();
                        }
                    }
                    return committed;
                }
                CopyColor => {
                    self.popup = open;
                    let color = wardrobe::from_hsv(self.hsv);
                    self.clipboard_out = Some(format!("#{color:06X}"));
                    if let Some(ce) = &mut self.color_edit {
                        ce.copied = true;
                    }
                    return committed;
                }
                Save => {
                    self.color_edit = None;
                    self.typing = unused(&self.settings);
                    self.fresh = true;
                    self.popup = Some(a);
                    return committed;
                }
                Delete(_) => {
                    self.color_edit = None;
                    self.popup = Some(a);
                    return committed;
                }
                Hold => {
                    self.popup = open;
                    return committed;
                }
                Cancel => {
                    self.color_edit = None;
                    return committed;
                }
                Slide(_) => {
                    self.color_edit = None;
                    let r = paint::Rect { x: r.x + 9, w: r.w - 18, ..r };
                    self.drag = Some((a, r));
                    let [u, _] = [(x - r.x) as f64 / r.w as f64, 0.].map(|v| v.clamp(0., 1.));
                    let next = self.apply(a, u);
                    return self.emit(committed, next);
                }
                Shade | Hue => {
                    self.popup = open;
                    if let Some(ce) = &mut self.color_edit {
                        ce.focused = false;
                    }
                    self.drag = Some((a, r));
                }
                _ => {
                    self.color_edit = None;
                    let next = self.apply(a, 0.);
                    return self.emit(committed, next);
                }
            }
        }
        if self.drag.is_none() {
            if self.popup.is_none() {
                let hovered_hit = self.canvas.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
                if self.preview.pointer_move(x, y, hovered_hit) {
                    self.dirty = true;
                }
            }
            if self.page == PAGE_WARDROBE && self.popup.is_none() && !self.preview.zoomed() && !self.preview.is_dragging() {
                let hit_card = self
                    .wardrobe_cards
                    .iter()
                    .rev()
                    .find(|(r, _, _)| r.contains(x, y))
                    .map(|(_, a, name)| (*a, name.clone()));
                let next_act = hit_card.as_ref().map(|(a, _)| *a);
                if next_act != self.hovered_wardrobe {
                    self.hovered_wardrobe = next_act;
                    let next_preview = hit_card
                        .and_then(|(a, name)| self.hover_outfit_for(a).map(|o| (name, o)));
                    self.preview.set_hover_outfit(next_preview, &self.wardrobe);
                    self.dirty = true;
                }
            } else if self.hovered_wardrobe.is_some() {
                self.clear_wardrobe_hover();
            }
            if self.page == PAGE_ACTIONS && self.popup.is_none() && !self.preview.zoomed() {
                let raw = self.move_cards.iter().find(|(r, _)| r.contains(x, y)).map(|(_, id)| id.clone());
                if raw != self.hover_suppressed {
                    self.hover_suppressed = None;
                }
                let next = if raw == self.hover_suppressed { None } else { raw };
                if next != self.hovered_move {
                    self.hovered_move = next;
                    self.move_anim_start = None;
                    let mv = self.synced_move();
                    self.preview.set_action_sync(mv);
                    self.dirty = true;
                }
            }
            return None;
        }
        let (a, r) = self.drag?;
        let [u, v] = [(x - r.x) as f64 / r.w as f64, (y - r.y) as f64 / r.h as f64].map(|v| v.clamp(0., 1.));
        match (a, self.popup) {
            (Slide(_), _) => self.apply(a, u),
            (_, Some(Palette(slot, k))) => {
                if a == Hue {
                    self.hsv[0] = u as f32
                } else {
                    (self.hsv[1], self.hsv[2]) = (u as f32, 1. - v as f32)
                }
                let color = wardrobe::from_hsv(self.hsv);
                if let Some(ce) = &mut self.color_edit {
                    ce.sync_from_color(color);
                }
                self.apply(Color(slot, k, color), 0.)
            }
            (_, Some(OutlinePalette)) => {
                if a == Hue {
                    self.hsv[0] = u as f32
                } else {
                    (self.hsv[1], self.hsv[2]) = (u as f32, 1. - v as f32)
                }
                let color = wardrobe::from_hsv(self.hsv);
                if let Some(ce) = &mut self.color_edit {
                    ce.sync_from_color(color);
                }
                self.apply(OutlineColorPick(Some(color)), 0.)
            }
            (_, Some(CoatPalette(k))) => {
                if a == Hue {
                    self.hsv[0] = u as f32
                } else {
                    (self.hsv[1], self.hsv[2]) = (u as f32, 1. - v as f32)
                }
                let color = wardrobe::from_hsv(self.hsv);
                if let Some(ce) = &mut self.color_edit {
                    ce.sync_from_color(color);
                }
                self.apply(CoatColor(k, color), 0.)
            }
            _ => None,
        }
    }
    /// 正在输入文本时，输入法候选窗的位置。
    pub fn caret(&self) -> Option<(i32, i32)> {
        if self.popup == Some(Save) {
            return Some(wardrobe::CARET);
        }
        if self.is_color_popup() && self.color_edit.as_ref().is_some_and(|ce| ce.focused) {
            return Some(wardrobe::COLOR_CARET);
        }
        self.numeric_edit.as_ref().map(|e| (e.rect.x, e.rect.y + e.rect.h))
    }
    /// 处理控制键（回车、Esc、Tab、方向键、Delete、Ctrl+A）。
    pub fn key(&mut self, key: Key) -> Option<Edit> {
        if let Some(edit) = &mut self.numeric_edit {
            self.dirty = true;
            match key {
                Key::Enter => return self.commit_numeric(),
                Key::Escape => {
                    self.numeric_edit = None;
                    return None;
                }
                Key::Tab { shift } => {
                    let current = edit.field;
                    let committed = self.commit_numeric();
                    let c = &self.all[selected(&self.settings, &self.all)];
                    let fields = pages::numeric_fields_for(
                        c,
                        &self.settings,
                        &self.update,
                        &self.footprints,
                        self.macos_layout,
                    );
                    if let Some(pos) = fields.iter().position(|&f| f == current) {
                        let len = fields.len();
                        let next = if shift { (pos + len - 1) % len } else { (pos + 1) % len };
                        self.open_numeric(fields[next]);
                    }
                    return committed;
                }
                Key::Backspace => {
                    edit.input.backspace();
                    return None;
                }
                Key::Delete => {
                    edit.input.delete();
                    return None;
                }
                Key::Left => {
                    edit.input.move_left();
                    return None;
                }
                Key::Right => {
                    edit.input.move_right();
                    return None;
                }
                Key::Home => {
                    edit.input.move_home();
                    return None;
                }
                Key::End => {
                    edit.input.move_end();
                    return None;
                }
                Key::SelectAll => {
                    edit.input.select_all();
                    return None;
                }
            }
        }
        if self.is_color_popup() {
            match key {
                Key::Escape => {
                    self.popup = None;
                    self.color_edit = None;
                    self.drag = None;
                    self.dirty = true;
                    return None;
                }
                Key::Enter => {
                    if self.color_edit.as_ref().is_none_or(|ce| !ce.invalid) {
                        self.popup = None;
                        self.color_edit = None;
                        self.drag = None;
                    }
                    self.dirty = true;
                    return None;
                }
                Key::Tab { .. } => return None,
                Key::SelectAll => {
                    if let Some(ce) = &mut self.color_edit {
                        ce.focused = true;
                        ce.input.select_all();
                        self.dirty = true;
                    }
                    return None;
                }
                Key::Backspace | Key::Delete | Key::Left | Key::Right | Key::Home | Key::End => {
                    let Some(ce) = &mut self.color_edit else { return None };
                    if !ce.focused {
                        return None;
                    }
                    let changed = match key {
                        Key::Backspace => ce.input.backspace(),
                        Key::Delete => ce.input.delete(),
                        Key::Left => {
                            ce.input.move_left();
                            false
                        }
                        Key::Right => {
                            ce.input.move_right();
                            false
                        }
                        Key::Home => {
                            ce.input.move_home();
                            false
                        }
                        Key::End => {
                            ce.input.move_end();
                            false
                        }
                        _ => false,
                    };
                    self.dirty = true;
                    return if changed { self.apply_color_input() } else { None };
                }
            }
        }
        if key == Key::Escape && self.popup.take().is_some() {
            self.drag = None;
            self.dirty = true;
            return None;
        }
        if key == Key::Escape && self.preview.set_zoomed(false) {
            self.dirty = true;
            return None;
        }
        if self.popup == Some(Save) {
            self.dirty = true;
            match key {
                Key::Enter => {
                    self.popup = None;
                    return self.apply(ConfirmSave(label(&self.typing)), 0.);
                }
                Key::Backspace => {
                    if self.fresh {
                        self.typing.clear();
                    } else {
                        self.typing.pop();
                    }
                    self.fresh = false;
                }
                Key::SelectAll => self.fresh = !self.typing.is_empty(),
                _ => (),
            }
        }
        None
    }
    /// 从剪贴板粘贴文本到当前活跃输入框。
    pub fn paste(&mut self, text: &str) -> Option<Edit> {
        if let Some(edit) = &mut self.numeric_edit {
            if edit.input.paste(text.trim()) {
                self.dirty = true;
            }
            return None;
        }
        if self.is_color_popup() {
            if let Some(ce) = &mut self.color_edit {
                if !ce.focused {
                    ce.focused = true;
                    ce.input.select_all();
                }
                if ce.input.paste(text.trim()) {
                    return self.apply_color_input();
                }
            }
            return None;
        }
        if self.popup == Some(Save) {
            let clean: String = text.chars().filter(|c| !c.is_control()).collect();
            if !clean.is_empty() {
                if self.fresh {
                    self.typing.clear();
                }
                let room = label("").len().saturating_sub(self.typing.chars().count());
                self.typing.extend(clean.chars().take(room));
                self.fresh = false;
                self.dirty = true;
            }
        }
        None
    }
    /// 复制当前活跃输入框的文本（取色弹窗打开时也可直接 Ctrl+C 复制颜色）。
    pub fn copy(&mut self) -> Option<String> {
        if let Some(edit) = &self.numeric_edit {
            return Some(edit.input.copy());
        }
        if self.is_color_popup() {
            if let Some(ce) = &mut self.color_edit {
                let text = if ce.focused { ce.input.copy() } else { format!("#{:06X}", wardrobe::from_hsv(self.hsv)) };
                if !ce.invalid {
                    ce.copied = true;
                    self.dirty = true;
                }
                return Some(text);
            }
        }
        if self.popup == Some(Save) {
            return Some(self.typing.clone());
        }
        None
    }
    /// 剪切当前活跃输入框的文本。
    pub fn cut(&mut self) -> (Option<String>, Option<Edit>) {
        if let Some(edit) = &mut self.numeric_edit {
            let taken = edit.input.cut();
            if taken.is_some() {
                self.dirty = true;
            }
            return (taken, None);
        }
        if self.is_color_popup() {
            if let Some(ce) = &mut self.color_edit {
                if ce.focused {
                    let taken = ce.input.cut();
                    let edit = if taken.is_some() { self.apply_color_input() } else { None };
                    return (taken, edit);
                }
            }
        }
        if self.popup == Some(Save) && !self.typing.is_empty() {
            let taken = std::mem::take(&mut self.typing);
            self.fresh = false;
            self.dirty = true;
            return (Some(taken), None);
        }
        (None, None)
    }
    /// 字符输入：支持数值输入、颜色输入与搭配起名。
    pub fn typed(&mut self, ch: char) -> Option<Edit> {
        match ch {
            '\u{1b}' => return self.key(Key::Escape),
            '\r' | '\n' => return self.key(Key::Enter),
            '\t' => return self.key(Key::Tab { shift: false }),
            '\u{8}' => return self.key(Key::Backspace),
            _ if ch.is_control() => return None,
            _ => (),
        }
        if let Some(edit) = &mut self.numeric_edit {
            if edit.input.insert_char(ch) {
                self.dirty = true;
            }
            return None;
        }
        if self.is_color_popup() {
            if let Some(ce) = &mut self.color_edit {
                if ce.focused && ce.input.insert_char(ch) {
                    return self.apply_color_input();
                }
            }
            return None;
        }
        if self.popup != Some(Save) {
            return None;
        }
        self.dirty = true;
        if self.fresh {
            self.typing.clear()
        }
        if self.typing.chars().count() < label("").len() {
            self.typing.push(ch)
        }
        self.fresh = false;
        None
    }
    fn apply(&mut self, a: Action, v: f64) -> Option<Edit> {
        self.seed = self.seed.wrapping_add(1);
        let view = CatalogView {
            characters: &self.all,
            wardrobe: &self.wardrobe,
            sets: &self.sets,
            moves: &self.moves,
            toys: &self.toys,
            footprints: &self.footprints,
        };
        edit(&mut self.settings, view, a, v, self.seed);
        if matches!(a, ConfirmSave(_)) {
            self.scroll = i32::MAX / 2 // 滚到底，让新的搭配露出来
        }
        if matches!(a, Random) {
            self.preview.flash_random();
        }
        self.sync_preview_appearance();
        self.scroll_max = None;
        self.dirty = true;
        Some((a, v, self.seed))
    }
    /// 窗口内容丢失后，下一帧重新给出整个窗口。
    pub fn expose(&mut self) {
        self.full = true;
    }
    // 首帧即使提交成功也可能没有留在窗口上。约 1/4 秒后补送一次当前画面。
    // 按实际输出帧计数，首帧耗时和最小化期间的等待都不计入。
    const REPLAY_DELAY: u8 = 1 + 8;
    pub fn window_patches(&mut self, time: f32) -> Patches<'_> {
        if self.canvas.gpu().renderer().poll_extras_ready() {
            self.canvas.clear_icons();
            let _ = self.preview.on_extras_ready();
            self.dirty = true;
            self.full = true;
        }
        if self.replay_in > 0 {
            self.replay_in -= 1;
            if self.replay_in == 0 {
                self.expose();
            }
        }
        self.frame_patches(time)
    }
    #[cfg(test)]
    pub fn window_frame(&mut self, time: f32) -> (i32, i32, &Pixmap) {
        self.window_patches(time).main
    }
    /// 要更新的局部区域和位置（像素）。平时只更新左侧预览；动作卡片播放时只额外更新该卡片画面区。
    pub fn frame_patches(&mut self, time: f32) -> Patches<'_> {
        if self.page == PAGE_ACTIONS && self.popup.is_none() && self.hovered_move.is_none() {
            if let (Some(MovePlay::Once(id)), Some(start)) = (&self.move_play, self.move_anim_start) {
                let done = self.moves.get(id).is_none_or(|mv| time - start >= mv.duration());
                if done {
                    self.move_play = None;
                    self.move_anim_start = None;
                    self.preview.set_action_sync(None);
                    self.dirty = true;
                }
            }
        }
        let i = selected(&self.settings, &self.all);
        let o = outfit_with(&self.settings, &self.all[i], &self.wardrobe);
        let outline = (self.settings.outline_width as f32, self.settings.outline_rgb());
        let coat_owned: Vec<_> =
            self.settings.coat_colors(&self.all[i].id).into_iter().map(|(k, v)| (k.to_owned(), v)).collect();
        self.preview.sync_appearance(&self.all[i], o.clone(), &self.wardrobe, coat_owned, outline);
        self.preview.step(time);
        if self.preview.take_chrome_dirty() {
            self.dirty = true;
        }
        let mut right_dirty = false;
        if self.dirty {
            self.paint(i, &o);
            self.dirty = false;
            self.scroll_only = false;
            self.full = true;
        } else if self.scroll_only {
            self.paint_scroll_only(i, &o);
            self.scroll_only = false;
            right_dirty = true;
        }
        let full = std::mem::take(&mut self.full);
        let coat = self.settings.coat_colors(&self.all[i].id);
        let active_move = if self.page == PAGE_ACTIONS && self.popup.is_none() && !self.preview.zoomed() {
            self.move_stage.as_ref().and_then(|(id, rect, top_r)| {
                let mv = self.moves.get(id)?;
                let start = *self.move_anim_start.get_or_insert(time);
                let elapsed = (time - start).max(0.0);
                let once = self.hovered_move.is_none()
                    && self.move_play.as_ref() == Some(&MovePlay::Once(id.clone()));
                let mt = if once { elapsed.min(mv.duration()) } else { elapsed.rem_euclid(mv.duration() + 0.35) };
                Some((mv, *rect, *top_r, mt))
            })
        } else {
            None
        };
        self.canvas.animate_preview(
            &mut self.preview,
            &self.all[i],
            &o,
            &self.wardrobe,
            &coat,
            outline,
            active_move,
            full,
            right_dirty,
        )
    }
    /// 要更新的主区域图片和位置（像素）。界面没变时为左侧预览，整窗刷新时为整个窗口。
    #[cfg(test)]
    pub fn frame(&mut self, time: f32) -> (i32, i32, &Pixmap) {
        if self.scroll_only {
            self.full = true;
        }
        self.frame_patches(time).main
    }
}

#[cfg(test)]
pub(crate) use paint::save_pixmap_png;

#[cfg(test)]
mod tests {
    use super::*;
    use cat_settings::Store;
    #[test]
    fn all_settings_values_and_stale_indices_are_safe() {
        let all = cat_core::builtins();
        let cat = CatalogView::builtin(&all);
        let mut s = Settings::default();
        for index in 0..all.len() {
            edit(&mut s, cat, Pick(index), 0., 1);
            for action in [
                Toggle(Hide),
                Toggle(Dot),
                Toggle(Nap),
                Toggle(Keys),
                Toggle(Bat),
                Toggle(IdleMoves),
                Toggle(Startup),
                Toggle(AutoUpdate),
                Toggle(AutoContent),
                Toggle(Audio),
                Toggle(ClickSound),
            ] {
                edit(&mut s, cat, action, 0., 1);
                edit(&mut s, cat, action, 0., 1);
            }
            for i in 0..cat.toys.items().len() + 2 {
                edit(&mut s, cat, ToyPick(i), 0., 1);
            }
            for i in 0..=cat.footprints.surfaces().len() {
                edit(&mut s, cat, TrackPick(i), 0., 1);
                for field in [Size, Opacity, OutlineWidth, Speed, Volume, SleepWait, FallWait, TrackTime] {
                    for value in [0., 0.5, 1.] {
                        edit(&mut s, cat, Slide(field), value, 1);
                        edit(&mut s, cat, SetNumber(field), value * 200., 1);
                    }
                }
            }
            for i in 0..LIMITS.len() {
                edit(&mut s, cat, Limit(i), 0., 1);
                assert_eq!(s.chase_limit, LIMITS[i]);
            }
            let before = s.clone();
            let bad = usize::MAX;
            for action in [
                Limit(bad),
                Pick(bad),
                ToggleIdleMove(bad),
                ToyPick(bad),
                TrackPick(bad),
                Load(bad),
                LoadSet(bad),
                ConfirmDelete(bad),
                CoatColor(bad, 0),
            ] {
                edit(&mut s, cat, action, 0., 1);
            }
            assert_eq!(s, before);
        }
    }

    #[test]
    fn persist_every_control() {
        let all = cat_core::builtins();
        let moves = cat_core::MoveLibrary::builtin();
        let dir = std::env::temp_dir().join(format!("studio-test-{}", std::process::id()));
        let mut store = Store::open(&dir).unwrap();
        // macOS 上 hide_pointer 默认关闭；测试中先开启以覆盖 Dot + Hide 联动切换。
        store.update(|s| s.hide_pointer = true).unwrap();
        let mut live = crate::scene::Scene::new(&all[1], 1, store.settings());
        let mut apply = |a, v| store.update(|s| edit(s, CatalogView::builtin(&all), a, v, 7)).unwrap();
        let spin_idx = moves.items().iter().position(|m| m.id() == "spin").unwrap();
        for a in [
            Pick(1),
            CategoryFilter(Some(cat_core::Category::Dog)),
            ToggleIdleMove(spin_idx),
            Follow(false),
            Toggle(Keys),
            Toggle(Nap),
            ToyPick(3),
            TrackPick(3),
            Toggle(Dot),
            Toggle(Hide),
            Step(Speed, 1),
            Toggle(Bat),
            Toggle(IdleMoves),
            Toggle(Startup),
            Toggle(AutoContent),
            Toggle(AutoUpdate),
            Step(SleepWait, 1),
            Step(FallWait, -1),
            Limit(2),
            Wear(Slot::Head, Some(0)),
            Color(Slot::Head, 0, 0x114422),
            ConfirmSave(label("秋日出游")),
            Random,
            ConfirmSave(label("")),
            Clear,
            Load(0),
            ConfirmDelete(1),
        ] {
            apply(a, 0.)
        }
        apply(Slide(TrackTime), 1.);
        apply(TrackPick(1), 0.);
        apply(Slide(TrackTime), 0.);
        apply(TrackPick(2), 0.);
        apply(Slide(TrackTime), 0.5);
        apply(TrackPick(3), 0.);
        apply(Slide(Size), 2.);
        apply(Slide(Opacity), -1.);
        apply(Slide(OutlineWidth), 0.75);
        apply(OutlineColorPick(Some(0x7ab8e8)), 0.);
        apply(Toggle(Audio), 0.);
        apply(Slide(Volume), 0.);
        apply(Toggle(ClickSound), 0.);
        apply(Toggle(Audio), 0.);
        apply(Slide(Volume), 1.);
        apply(Toggle(ClickSound), 0.);
        let s = store.settings().clone();
        assert_eq!((s.size, s.opacity, s.outline_width, s.sound_volume, s.follow_speed), (150., 0.3, 1.5, 0.05, 25.));
        assert_eq!(s.outline_color.as_deref(), Some("7AB8E8"));
        assert!(!s.naps && !s.follow_cursor && !s.sounds && s.keyboard_interact && !s.hide_pointer && !s.show_dot);
        assert!(s.click_sound); // 音效关闭后不能再改
        assert_eq!(
            (s.sleep_wait, s.fall_wait, s.chase_limit, s.bat_cursor, s.idle_moves),
            (3., 1., 2400., false, false)
        );
        assert!(!s.open_settings_on_start && !s.auto_update);
        assert_eq!(s.toy, Plaything::Mouse);
        assert_eq!(s.track, cat_settings::Track::Mud);
        assert_eq!(s.track_seconds, [2, 16, 30]);
        assert_eq!(s.selected, "marmalade");
        assert_eq!(s.character_category, "dog");
        assert_eq!(s.disabled_idle_moves, vec!["spin".to_string()]);
        assert_eq!(s.presets.len(), 1);
        let (name, look) = preset(&s.presets[0]).unwrap();
        assert_eq!((name.as_str(), &look), ("秋日出游", &outfit(&s, &all[1])));
        assert_eq!(outfit(&s, &all[1]).get(Slot::Head).unwrap().colors[0], [17., 68., 34.].map(|v| v / 255.));
        live.apply(&s, true);
        assert_eq!(live.alpha, 77);
        assert_eq!(live.cat.size, 1.5);
        assert!(live.cat.keyboard_interact && !live.cat.allow_sleep);
        assert_eq!(live.cat.toy, cat_core::Plaything::Mouse);
        let motion = |c: &cat_core::Follower| {
            (
                c.sleep_wait,
                c.fall_wait,
                c.chase_limit,
                c.bat_cursor,
                c.idle_moves,
                c.enabled_idle_moves.clone(),
            )
        };
        let mut expected_moves = cat_core::IdleMoveSet::all();
        expected_moves.set("spin", false);
        assert_eq!(motion(&live.cat), (3., 1., 2400., false, false, expected_moves));
        let scene = crate::scene::Scene::new(&all[1], 1, &s);
        assert_eq!(scene.alpha, 77);
        assert!(scene.cat.keyboard_interact && !scene.cat.allow_sleep);
        assert_eq!(scene.cat.size, 1.5);
        assert_eq!(motion(&scene.cat), motion(&live.cat));
        // 等待时间到头后不再变化
        for _ in 0..12 {
            store.update(|s| edit(s, CatalogView::builtin(&all), Step(SleepWait, 1), 0., 7)).unwrap();
            store.update(|s| edit(s, CatalogView::builtin(&all), Step(FallWait, -1), 0., 7)).unwrap();
        }
        let s = store.settings().clone();
        assert_eq!((s.sleep_wait, s.fall_wait), (5., 0.));
        store.flush().unwrap();
        drop(store);
        assert_eq!(&s, Store::open(&dir).unwrap().settings());
        std::fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn colors_round_trip() {
        for c in [0, 0xffffff, 0x808080, 0x2f8f83, 0xf2c53d, 0xff0000, 0x00ff00, 0x0000ff, 0xee5e90] {
            assert_eq!(wardrobe::from_hsv(wardrobe::to_hsv(c)), c, "{c:06x}");
        }
    }
    #[test]
    fn preset_names() {
        let all = cat_core::builtins();
        let mut s = Settings::default();
        for name in ["", "雨天散步", "", "这个名字实在是太长了"] {
            edit(&mut s, CatalogView::builtin(&all), ConfirmSave(label(name)), 0., 0)
        }
        let names = |s: &Settings| s.presets.iter().map(|v| preset(v).unwrap().0).collect::<Vec<_>>();
        assert_eq!(names(&s), ["搭配 1", "雨天散步", "搭配 2", "这个名字实在是太"]);
        edit(&mut s, CatalogView::builtin(&all), ConfirmDelete(0), 0., 0);
        edit(&mut s, CatalogView::builtin(&all), ConfirmSave(label("")), 0., 0);
        assert_eq!(names(&s), ["雨天散步", "搭配 2", "这个名字实在是太", "搭配 1"]);
    }
    /// 没有中文字体的电脑（例如 CI）画不了界面，跳过。
    fn studio(z: i32, selected: &str) -> Option<Studio> {
        let mut s = Settings::default();
        s.selected = selected.into();
        match Studio::new(s, z as f32 / 100., cat_render::Offscreen::new().unwrap()) {
            Ok(mut ui) => {
                ui.seed = 1011;
                ui.frame(0.6);
                Some(ui)
            }
            Err(e) if e.contains("字体") && std::env::var_os("STUDIO_SHOTS").is_none() => None,
            Err(e) => panic!("{e}"),
        }
    }
    #[cfg(target_os = "linux")]
    #[test]
    #[ignore = "手动测量设置窗口首次绘制、预览耗时及峰值内存"]
    fn update_bench() {
        let _guard = alone();
        let now = std::time::Instant::now();
        let mut ui = studio(100, "marmalade").unwrap();
        let startup = now.elapsed();
        press(&mut ui, Page(PAGE_SETTINGS));
        ui.wheel(100);
        ui.frame(0.6);
        let start = std::time::Instant::now();
        for i in 0..100 {
            ui.frame(1. + i as f32 / 30.);
        }
        println!(
            "startup {startup:?} frame {:?} {}",
            start.elapsed() / 100,
            std::fs::read_to_string("/proc/self/status").unwrap().lines().find(|l| l.starts_with("VmHWM")).unwrap()
        );
    }
    /// 软件显卡驱动同时开几个设备会崩溃，用到画面的测试要排队。
    fn alone() -> std::sync::MutexGuard<'static, ()> {
        static GPU: std::sync::Mutex<()> = std::sync::Mutex::new(());
        GPU.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// 点一下最上层的这个控件，像用户那样按位置点。
    fn press(ui: &mut Studio, want: Action) -> Option<Edit> {
        let (r, _) = *ui.canvas.hits.iter().rfind(|(_, a)| *a == want).unwrap_or_else(|| panic!("没有 {want:?}"));
        let out = ui.input(r.x + r.w / 2, r.y + r.h / 2, true);
        ui.release();
        ui.frame(0.6);
        out
    }
    fn garment(id: &str) -> Option<usize> {
        Some(Wardrobe::builtin().items().iter().position(|g| g.id == id).unwrap())
    }
    fn current(ui: &Studio) -> Outfit {
        outfit_with(&ui.settings, &ui.all[selected(&ui.settings, &ui.all)], &ui.wardrobe)
    }
    fn sample_picture_character() -> Character {
        let mut png = Vec::new();
        let img = image::RgbaImage::from_pixel(32, 32, image::Rgba([90, 180, 95, 255]));
        image::DynamicImage::ImageRgba8(img)
            .write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png)
            .unwrap();
        Character {
            id: "custom-picture".into(),
            name: "自定义图片".into(),
            category: cat_core::Category::Custom,
            word: "POP!".into(),
            voice: None,
            purr: None,
            accent: [0.9, 0.7, 0.2],
            anchor: cat_core::Anchor { reach: 33.0, scale: 1.0 },
            look: Look::Picture(cat_core::PictureSpec {
                file: "custom.png".into(),
                png,
                placement: cat_core::Placement::Centered,
                outline: [0.98, 0.98, 0.97],
                outline_width: 1.0,
            }),
            outfit: Outfit::default(),
        }
    }
    /// 显卡出错后换成软件渲染，页面不变，画面与出错前相同。
    #[test]
    fn survives_a_lost_gpu() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(1));
        ui.expose();
        let before = ui.frame(0.6).2.clone();
        ui.gpu().lose();
        ui.frame(0.6);
        assert!(ui.gpu().fault().is_some());
        // macOS Metal 无软件回退适配器，回退为重建新的 Metal 离屏设备；Windows/Linux 仍走软件渲染。
        let replacement = cat_render::Offscreen::software()
            .or_else(|_| cat_render::Offscreen::new())
            .unwrap();
        ui.replace_gpu(replacement);
        let after = ui.frame(0.6).2;
        assert!(before.data() == after.data());
        assert_eq!((ui.page, ui.gpu().fault()), (1, None));
    }
    #[test]
    fn wardrobe_page() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(1));
        // 穿上、再点一次脱下、换一件、不戴
        press(&mut ui, Wear(Slot::Head, garment("beanie")));
        assert_eq!(current(&ui).get(Slot::Head).unwrap().item, "beanie");
        press(&mut ui, Wear(Slot::Head, None));
        assert_eq!(current(&ui).get(Slot::Head), None);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| matches!(a, Color(..) | Palette(..))), "没穿时不显示颜色");
        press(&mut ui, Wear(Slot::Head, garment("cap")));
        press(&mut ui, Color(Slot::Head, 1, 0xd8392f));
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1, [0x3e8ede, 0xd8392f]);
        // 取色框：拖到右上角是最鲜艳的颜色，点空白处不关闭
        press(&mut ui, Palette(Slot::Head, 0));
        press(&mut ui, Palette(Slot::Head, 0));
        ui.input(900, 263, true);
        ui.input(2000, 0, false);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.popup, Some(Palette(Slot::Head, 0)));
        let [r, g, b] = wardrobe::rgb(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0]);
        assert!(r.max(g).max(b) == 1. && r.min(g).min(b) == 0.);
        press(&mut ui, Cancel);
        assert_eq!(ui.popup, None);
        // 只有一种颜色的服装没有辅色
        press(&mut ui, Tab(1));
        press(&mut ui, Wear(Slot::Eyes, garment("round-glasses")));
        assert!(!ui.canvas.hits.iter().any(|(_, a)| matches!(a, Palette(_, 1))));
        // 起名保存：先整个替换默认名称，退格删一个字
        press(&mut ui, Save);
        assert!(ui.caret().is_some());
        for c in "晚宴会\u{8}".chars() {
            assert_eq!(ui.typed(c), None);
        }
        assert!(matches!(ui.typed('\r'), Some((ConfirmSave(_), ..))));
        ui.frame(0.6);
        assert_eq!(preset(&ui.settings.presets[0]).unwrap(), ("晚宴".into(), current(&ui)));
        press(&mut ui, Save);
        ui.typed('\u{1b}');
        ui.frame(0.6);
        assert_eq!((ui.popup, ui.settings.presets.len()), (None, 1));
        // 脱下全部后再穿回来，然后删除
        press(&mut ui, Clear);
        assert!(current(&ui).is_empty());
        // 头饰分组筛选：切到头套只显示 5 款头套，切回全部恢复显示
        press(&mut ui, Tab(0));
        press(&mut ui, HeadGroup(2));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Wear(Slot::Head, garment("shark-hood"))));
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == Wear(Slot::Head, garment("beanie"))));
        press(&mut ui, HeadGroup(0));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Wear(Slot::Head, garment("beanie"))));
        // 套装标签：一键穿齐女仆套装，随后可单独改裙子与围裙颜色
        press(&mut ui, Tab(wardrobe::SETS_TAB));
        press(&mut ui, LoadSet(0));
        assert_eq!(current(&ui).get(Slot::Head).unwrap().item, "maid-headband");
        assert_eq!(current(&ui).get(Slot::Neck).unwrap().item, "maid-collar");
        assert_eq!(current(&ui).get(Slot::Body).unwrap().item, "maid-dress");
        assert_eq!(current(&ui).get(Slot::Back).unwrap().item, "maid-apron");
        assert_eq!(current(&ui).get(Slot::Feet).unwrap().item, "maid-shoes");
        press(&mut ui, Tab(4));
        press(&mut ui, Color(Slot::Body, 0, 0xee5e90));
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Body).unwrap().1[0], 0xee5e90);
        // 围裙只能套在衣服外面：裸身点围裙自动配女仆连衣裙、换衣服保留围裙、脱衣服连带脱围裙、围裙独立改色
        press(&mut ui, Clear);
        press(&mut ui, Tab(5));
        press(&mut ui, Wear(Slot::Back, garment("maid-apron")));
        assert_eq!(current(&ui).get(Slot::Body).unwrap().item, "maid-dress");
        assert_eq!(current(&ui).get(Slot::Back).unwrap().item, "maid-apron");
        press(&mut ui, Color(Slot::Back, 0, 0x8a5cc2));
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Back).unwrap().1[0], 0x8a5cc2);
        press(&mut ui, Tab(4));
        press(&mut ui, Wear(Slot::Body, garment("sweater")));
        assert_eq!(current(&ui).get(Slot::Body).unwrap().item, "sweater");
        assert_eq!(current(&ui).get(Slot::Back).unwrap().item, "maid-apron");
        press(&mut ui, Wear(Slot::Body, None));
        assert_eq!(current(&ui).get(Slot::Body), None);
        assert_eq!(current(&ui).get(Slot::Back), None);
        // 旧配置与已保存搭配里若存在单穿围裙，读取时自动清理，不出现单穿围裙
        let solo_json = serde_json::json!({ "schema_version": 1, "back": { "item": "maid-apron" } });
        let mut legacy = Settings::default();
        legacy.outfits.insert("marmalade".into(), solo_json.clone());
        let mut legacy_preset = solo_json.clone();
        legacy_preset["name"] = "旧围裙".into();
        legacy.presets.push(legacy_preset);
        let cat = &ui.all[0];
        assert!(outfit(&legacy, cat).is_empty(), "旧配置里的单穿围裙应被清理");
        assert!(preset(&legacy.presets[0]).unwrap().1.is_empty(), "旧保存搭配里的单穿围裙应被清理");
        let sc = crate::scene::Scene::new(cat, 1, &legacy);
        let _ = sc;
        press(&mut ui, Tab(0));
        press(&mut ui, Load(0));
        assert_eq!(current(&ui).get(Slot::Eyes).unwrap().item, "round-glasses");
        press(&mut ui, Delete(0));
        press(&mut ui, ConfirmDelete(0));
        assert!(ui.settings.presets.is_empty());
        // 内容超过一屏时可以滚到底，滚出去的不再响应点击，两个按钮仍在原处
        for _ in 0..7 {
            ui.apply(ConfirmSave(label("")), 0.);
        }
        ui.frame(0.6);
        assert!(ui.scroll > 0);
        press(&mut ui, Delete(6));
        press(&mut ui, Cancel);
        assert!(ui
            .canvas
            .hits
            .iter()
            .all(|(r, a)| r.y >= wardrobe::TOP || matches!(a, Page(_) | Preview(_) | Close | Clear | Random)));
        press(&mut ui, Random);
        ui.wheel(-100);
        ui.frame(0.6);
        assert_eq!(ui.scroll, 0);
        // 角色页超过三行时可以滚动选到底部新狗和柯尔鸭，滚出顶部的卡片不再响应点击
        press(&mut ui, Page(0));
        assert_eq!(ui.all.len(), 21);
        assert!(ui.all.iter().all(|c| c.id != "frog"));
        let poodle = ui.all.iter().position(|c| c.id == "poodle").unwrap();
        let duck = ui.all.iter().position(|c| c.id == "duck").unwrap();
        let sleepy_duck = ui.all.iter().position(|c| c.id == "sleepy-duck").unwrap();
        assert_eq!(name(&ui.all[duck]), "柯尔鸭");
        assert_eq!(name(&ui.all[sleepy_duck]), "困困鸭");
        ui.wheel(5);
        ui.frame(0.6);
        assert!(ui.scroll > 0);
        assert!(ui.canvas.hits.iter().all(|(r, a)| !matches!(a, Pick(_)) || r.y >= pages::CHAR_TOP));
        press(&mut ui, Pick(poodle));
        assert_eq!(ui.settings.selected, "poodle");
        ui.wheel(5);
        ui.frame(0.6);
        press(&mut ui, Pick(duck));
        assert_eq!(ui.settings.selected, "duck");
        // 柯尔鸭支持完整换装（含两只脚鞋子）
        press(&mut ui, Page(1));
        assert!(ui.canvas.hits.iter().any(|(_, a)| matches!(a, Tab(_))));
        press(&mut ui, Page(0));
        ui.wheel(-100);
        ui.frame(0.6);
        assert_eq!(ui.scroll, 0);
        // 图片角色没有任何换装控件
        let pic_idx = ui.all.len();
        ui.all.push(sample_picture_character());
        ui.dirty = true;
        ui.frame(0.6);
        ui.wheel(10);
        ui.frame(0.6);
        press(&mut ui, Pick(pic_idx));
        press(&mut ui, Page(PAGE_WARDROBE));
        assert!(ui.canvas.hits.iter().all(|(_, a)| matches!(a, Page(_) | Preview(_) | Close)));
    }
    #[test]
    fn character_category_filter() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        use cat_core::Category;
        // 没有角色的分类（自定义）不显示；内置柯尔鸭属于“鸭”分类，自动出现
        let shown_cats = |ui: &Studio| -> Vec<Option<Category>> {
            ui.canvas
                .hits
                .iter()
                .filter_map(|(_, a)| match a {
                    CategoryFilter(c) => Some(*c),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(
            shown_cats(&ui),
            vec![None, Some(Category::Cat), Some(Category::Dog), Some(Category::Other), Some(Category::Duck)]
        );

        // 切到“鸭”分类：只显示柯尔鸭，不改变当前选中的橘猫
        press(&mut ui, CategoryFilter(Some(Category::Duck)));
        assert_eq!(ui.settings.character_category, "duck");
        assert_eq!(ui.settings.selected, "marmalade");
        let duck_ids: Vec<&str> = ui
            .canvas
            .hits
            .iter()
            .filter_map(|(_, a)| match a {
                Pick(idx) => Some(ui.all[*idx].id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(duck_ids, vec!["duck", "sleepy-duck"]);

        // 切到“狗”分类：只显示狗，不改变当前选中的橘猫，并记住该分类
        press(&mut ui, CategoryFilter(Some(Category::Dog)));
        assert_eq!(ui.settings.character_category, "dog");
        assert_eq!(ui.settings.selected, "marmalade", "当前角色不在所选分类里时不应改变当前角色");
        let picked_ids: Vec<&str> = ui
            .canvas
            .hits
            .iter()
            .filter_map(|(_, a)| match a {
                Pick(idx) => Some(ui.all[*idx].id.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(picked_ids.len(), 9);
        assert!(picked_ids.iter().all(|id| ui.all.iter().find(|c| c.id == *id).unwrap().category == Category::Dog));

        // 记住的分类在重新打开设置窗口时自动恢复；若保存的分类当前没有角色，回退到全部
        let mut reopened = Studio::new(ui.settings.clone(), 1.0, cat_render::Offscreen::new().unwrap()).unwrap();
        reopened.frame(0.6);
        assert_eq!(pages::active_category(&reopened.settings, &reopened.all), Some(Category::Dog));

        let mut missing_cat = ui.settings.clone();
        missing_cat.character_category = "custom".into();
        let mut fallback = Studio::new(missing_cat, 1.0, cat_render::Offscreen::new().unwrap()).unwrap();
        fallback.frame(0.6);
        assert_eq!(pages::active_category(&fallback.settings, &fallback.all), None);

        // 加入自定义图片角色后，“自定义”分类自动出现
        ui.all.push(sample_picture_character());
        ui.dirty = true;
        ui.frame(0.6);
        assert_eq!(
            shown_cats(&ui),
            vec![
                None,
                Some(Category::Cat),
                Some(Category::Dog),
                Some(Category::Other),
                Some(Category::Duck),
                Some(Category::Custom),
            ]
        );
        press(&mut ui, CategoryFilter(Some(Category::Custom)));
        assert_eq!(ui.settings.selected, "marmalade");
        assert!(ui.canvas.hits.iter().any(|(_, a)| matches!(a, Pick(idx) if ui.all[*idx].id == "custom-picture")));
    }
    #[test]
    fn coat_color_customization_ui() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };

        // 1. 橘猫有 3 个可见部位（主毛色、花纹、耳内），未改过时「恢复默认」不可点
        let coat_tabs = |ui: &Studio| -> Vec<usize> {
            ui.canvas
                .hits
                .iter()
                .filter_map(|(_, a)| match a {
                    CoatTab(k) => Some(*k),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(coat_tabs(&ui), vec![0, 1, 2]);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == CoatReset));
        let preview_default = ui.frame(0.6).2.data().to_vec();

        // 2. 点击快捷毛色立即改变预览，仅保存改过的颜色，且静止时仍只更新左侧预览局部
        press(&mut ui, CoatColor(0, 0x8f99a6));
        assert_eq!(ui.settings.coat_hex("marmalade", "fur"), Some(0x8f99a6));
        assert_eq!(ui.settings.coats["marmalade"].len(), 1);
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == CoatReset));
        let preview_blue = ui.frame(0.6).2.data().to_vec();
        assert_ne!(preview_default, preview_blue, "改毛色应立即更新预览");
        let idle_patch = ui.frame_patches(0.7);
        assert!(idle_patch.main.1 > 0 && idle_patch.main.2.width() < 300 && idle_patch.extra.is_none());

        // 3. 切到「花纹」并用共享取色弹窗直接输入/粘贴十六进制颜色、无效输入保留原色
        press(&mut ui, CoatTab(1));
        press(&mut ui, CoatPalette(1));
        assert!(ui.editing() && ui.caret().is_some());
        assert!(ui.paste("#3F444F").is_some());
        assert_eq!(ui.settings.coat_hex("marmalade", "fur2"), Some(0x3f444f));
        press(&mut ui, CopyColor);
        assert_eq!(ui.take_copy().as_deref(), Some("#3F444F"));
        ui.key(Key::SelectAll);
        assert_eq!(ui.paste("bad-hex"), None);
        assert!(ui.color_edit.as_ref().unwrap().invalid);
        assert_eq!(ui.settings.coat_hex("marmalade", "fur2"), Some(0x3f444f));
        ui.key(Key::Escape);
        ui.frame(0.6);
        assert_eq!(ui.popup, None);

        // 4. 每个角色分别记住自己的毛色，切角色重置部位选中项到主毛色；随机换装不改毛色
        let shiba_idx = ui.all.iter().position(|c| c.id == "shiba").unwrap();
        let marmalade_idx = ui.all.iter().position(|c| c.id == "marmalade").unwrap();
        ui.wheel(5);
        ui.frame(0.6);
        press(&mut ui, Pick(shiba_idx));
        assert_eq!(ui.coat_slot, 0);
        assert_eq!(coat_tabs(&ui), vec![0, 1, 2, 3]);
        assert!(!ui.settings.has_coat_override("shiba"));
        press(&mut ui, CoatColor(0, 0x16171c));
        assert_eq!(ui.settings.coat_hex("shiba", "fur"), Some(0x16171c));
        assert_eq!(ui.settings.coat_hex("marmalade", "fur"), Some(0x8f99a6));

        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, Tab(wardrobe::SETS_TAB));
        let sets_custom = ui.frame(0.6).2.data().to_vec();
        press(&mut ui, Random);
        assert_eq!(ui.settings.coat_hex("shiba", "fur"), Some(0x16171c), "随机换装不能改毛色");

        // 5. 恢复默认只恢复当前角色，回到默认后与原始预览逐像素一致；且换装页套装缩略图随毛色更新
        press(&mut ui, Page(PAGE_CHARACTERS));
        press(&mut ui, CoatReset);
        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, Tab(wardrobe::SETS_TAB));
        let sets_default = ui.frame(0.6).2.data().to_vec();
        assert_ne!(sets_custom, sets_default, "换装页套装缩略图应显示改过的毛色");
        press(&mut ui, Page(PAGE_CHARACTERS));
        press(&mut ui, CoatColor(0, 0x16171c));
        ui.wheel(-10);
        ui.frame(0.6);
        press(&mut ui, Pick(marmalade_idx));
        press(&mut ui, CoatReset);
        assert!(!ui.settings.has_coat_override("marmalade"));
        assert_eq!(ui.settings.coat_hex("shiba", "fur"), Some(0x16171c), "恢复橘猫不应影响柴犬");
        assert_eq!(preview_default, ui.frame(0.6).2.data(), "恢复默认后预览应与原图一致");

        // 6. 鸭分类角色支持改毛色；图片角色不支持且无毛色操作按钮
        let mut duck = ui.all[0].clone();
        duck.id = "call-duck".into();
        duck.name = "柯尔鸭".into();
        duck.category = cat_core::Category::Duck;
        let duck_idx = ui.all.len();
        ui.all.push(duck);
        let pic_idx = ui.all.len();
        ui.all.push(sample_picture_character());
        ui.dirty = true;
        ui.frame(0.6);
        press(&mut ui, CategoryFilter(Some(cat_core::Category::Duck)));
        press(&mut ui, Pick(duck_idx));
        press(&mut ui, CoatColor(0, 0xf2e2c6));
        assert_eq!(ui.settings.coat_hex("call-duck", "fur"), Some(0xf2e2c6));

        press(&mut ui, CategoryFilter(Some(cat_core::Category::Custom)));
        press(&mut ui, Pick(pic_idx));
        assert!(!ui
            .canvas
            .hits
            .iter()
            .any(|(_, a)| matches!(a, CoatTab(_) | CoatColor(..) | CoatPalette(_) | CoatReset)));
    }
    #[test]
    fn actions_page_controls_and_preview() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        let moves = cat_core::MoveLibrary::builtin();
        let idx_of = |id: &str| moves.items().iter().position(|m| m.id() == id).unwrap();
        let hop_idx = idx_of("hop");
        let pounce_idx = idx_of("pounce");
        let loaf_idx = idx_of("loaf");
        let hop = moves.get("hop").unwrap().clone();
        let pounce = moves.get("pounce").unwrap().clone();

        // 动作页包含全部 6 个动作、总开关、扒拉光标与闲置玩具；设置页不重复保留这三项
        press(&mut ui, Page(PAGE_ACTIONS));
        for idx in 0..moves.items().len() {
            assert!(ui.canvas.hits.iter().any(|(_, a)| *a == SelectIdleMove(idx)));
            assert!(ui.canvas.hits.iter().any(|(_, a)| *a == ToggleIdleMove(idx)));
            assert!(ui.canvas.hits.iter().any(|(_, a)| *a == TryIdleMove(idx)));
        }
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(IdleMoves)));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Bat)));

        // 静止时：卡片缩略图全部缓存，下一帧仅更新左侧预览小块，不额外重绘动作卡片
        assert_eq!(ui.canvas.move_thumbs.len(), moves.items().len());
        let still = ui.frame_patches(1.2);
        assert!(still.main.1 > 0 && still.main.2.width() < 300 && still.main.2.height() < 300);
        assert!(still.extra.is_none(), "动作页静止时应只更新左侧预览");

        // 鼠标悬停到卡片时开始播放：只更新左侧预览和该卡片局部画面区，不再返回整窗 960
        let (card_rect, target_move) = ui.move_cards[0].clone();
        ui.input(card_rect.x + 20, card_rect.y + 20, false);
        assert_eq!(ui.hovered_move.as_deref(), Some(target_move.as_str()));
        // 状态切换首帧重画整窗（边框高亮等），后续动画帧只更新局部
        assert_eq!(ui.frame_patches(1.4).main.2.width(), 960);
        let p1 = ui.frame_patches(1.6);
        assert!(p1.main.2.width() < 300 && p1.main.2.height() < 300, "播放时不应返回整窗");
        let (cx, cy, c1) = p1.extra.expect("播放时应返回正在播放的卡片画面区");
        assert!(cx >= 344 && cy >= actions::TOP && c1.width() <= actions::CARD_W as u32 && c1.height() <= actions::STAGE_H as u32);
        let snap1 = c1.data().to_vec();
        let p2 = ui.frame_patches(2.1);
        assert!(p2.main.2.width() < 300);
        let (_, _, c2) = p2.extra.expect("连续播放应持续返回卡片局部补丁");
        assert_ne!(snap1, c2.data(), "悬停时动作卡片应连续播放");
        ui.leave();
        assert_eq!(ui.hovered_move, None);
        ui.frame(2.2);
        let after_leave = ui.frame_patches(2.4);
        assert!(after_leave.main.1 > 0 && after_leave.main.2.width() < 300 && after_leave.extra.is_none(), "移出后应恢复静止，仅更新左侧预览");

        // 点击卡片选中循环播放（只更新局部），超过一遍时长仍继续循环，再次点击取消选中
        press(&mut ui, SelectIdleMove(hop_idx));
        assert_eq!(ui.move_play, Some(MovePlay::Loop("hop".into())));
        let loop1 = ui.frame_patches(2.5);
        assert!(loop1.main.2.width() < 300 && loop1.extra.is_some());
        let loop2 = ui.frame_patches(2.5 + hop.duration() + 1.0);
        assert!(loop2.main.2.width() < 300 && loop2.extra.is_some(), "点选卡片应保持循环且仅更新局部");
        assert_eq!(ui.move_play, Some(MovePlay::Loop("hop".into())));
        press(&mut ui, SelectIdleMove(hop_idx));
        assert_eq!(ui.move_play, None);
        let after_unselect = ui.frame_patches(6.0);
        assert!(after_unselect.main.1 > 0 && after_unselect.main.2.width() < 300 && after_unselect.extra.is_none());

        // 点击「试一下」发回 TryIdleMove 事件给桌面宠物，不改写开关设置，且卡片只播放一遍后自动回到静止
        let before_settings = ui.settings.clone();
        let emitted = press(&mut ui, TryIdleMove(pounce_idx));
        assert!(matches!(emitted, Some((TryIdleMove(idx), ..)) if idx == pounce_idx));
        assert_eq!(ui.settings, before_settings);
        assert_eq!(ui.move_play, Some(MovePlay::Once("pounce".into())));
        // 即使光标停留在「试一下」所在的卡片上，也不应重新进入无限悬停循环
        let pounce_rect = ui.move_cards.iter().find(|(_, id)| id == "pounce").unwrap().0;
        ui.input(pounce_rect.x + 120, pounce_rect.y + 145, false);
        assert_eq!(ui.hovered_move, None);
        let mid = ui.frame_patches(0.6 + 0.5);
        assert!(mid.main.2.width() < 300 && mid.extra.is_some(), "试一下播放中途只更新局部");
        // 播完一遍后自动切回静止（首帧整窗恢复静态边框/状态，下一帧仅更新左侧预览）
        let end = ui.frame_patches(0.6 + pounce.duration() + 0.05);
        assert_eq!(end.main.2.width(), 960);
        assert_eq!(ui.move_play, None, "试一下播完一遍后应自动回到静止");
        let settled = ui.frame_patches(0.6 + pounce.duration() + 0.2);
        assert!(settled.main.2.width() < 300 && settled.extra.is_none(), "回到静止后不应再更新动作卡片");
        let ch = ui.all[1].clone();
        let mut scene = crate::scene::Scene::new(&ch, 1, &ui.settings);
        scene.cat.try_idle_move(pounce.clone());
        assert_eq!(scene.cat.state.idle_move.as_ref().map(|m| m.id()), Some("pounce"));

        // 单个开关与全部关掉
        for (idx, mv) in moves.items().iter().enumerate() {
            press(&mut ui, ToggleIdleMove(idx));
            assert!(!ui.settings.idle_move_enabled(mv.id()));
        }
        scene.apply(&ui.settings, false);
        assert!(!scene.cat.has_idle_moves(), "全部动作关闭时应等同关闭闲置小动作");
        press(&mut ui, ToggleIdleMove(loaf_idx));
        assert!(ui.settings.idle_move_enabled("loaf"));
        press(&mut ui, Toggle(Bat));
        press(&mut ui, Toggle(IdleMoves));
        assert!(!ui.settings.bat_cursor && !ui.settings.idle_moves);

        // 滚到底部选择闲置玩具
        ui.wheel(10);
        ui.frame(0.6);
        for (i, toy) in Plaything::ALL.into_iter().enumerate() {
            press(&mut ui, ToyPick(i));
            assert_eq!((&ui.settings.toy, ui.popup), (&toy, None));
        }

        // 设置页确认不重复保留闲置小动作、闲时扒拉光标和闲置玩具
        press(&mut ui, Page(PAGE_SETTINGS));
        for step in 0..=pages::overflow(&ui.footprints) {
            ui.scroll = step;
            ui.dirty = true;
            ui.frame(0.6);
            assert!(!ui.canvas.hits.iter().any(|(_, a)| matches!(a, Toggle(Bat | IdleMoves) | ToyPick(_))));
        }
    }
    #[test]
    fn check_update_button() {
        use crate::update::{ContentStatus, Status, UpdateInfo};
        let _alone = alone();
        for z in [100, 150] {
            let Some(mut ui) = studio(z, "marmalade") else { return };
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.wheel(100);
            let mut center = None;
            for (name, software, content) in [
                ("enabled", Status::UpToDate, ContentStatus::UpToDate),
                ("disabled", Status::Checking, ContentStatus::Checking),
                ("software", Status::Downloading(cat_update::Version(1, 1, 0)), ContentStatus::Idle),
                ("content", Status::UpToDate, ContentStatus::Downloading(50)),
            ] {
                ui.update_info(UpdateInfo { software, content, content_version: cat_update::content::BUILTIN });
                let (_, _, frame) = ui.frame(0.6);
                if let Some(dir) = std::env::var_os("BUTTON_SHOTS") {
                    save_pixmap_png(frame, std::path::PathBuf::from(dir).join(format!("{name}-{z}.png")));
                }
                let hits = &ui.canvas.hits;
                if name == "enabled" {
                    let (r, _) = hits.iter().find(|(_, a)| *a == CheckUpdate).unwrap();
                    assert_eq!((r.x, r.w, r.h), (804, 112, 34));
                    center = Some(r.y + 17);
                    assert!(r.y >= 150 && r.y + r.h <= 610);
                }
                let y = center.unwrap();
                let (folder, _) = hits.iter().find(|(_, a)| *a == OpenFolder).unwrap();
                assert_eq!((folder.y, folder.h), (y - 17, 34));
                assert!(folder.x + folder.w < 804);
                assert!(matches!(ui.canvas.hits.iter().rev().find(|(r, _)| r.contains(720, y)), Some((_, OpenFolder))));
                for (x, dy) in [(803, 0), (804, 0), (915, 0), (916, 0), (860, -18), (860, -17), (860, 16), (860, 17)] {
                    let inside = (804..916).contains(&x) && (-17..17).contains(&dy);
                    let hit = hits.iter().any(|(r, a)| *a == CheckUpdate && r.contains(x, y + dy));
                    assert_eq!(hit, inside && name == "enabled");
                }
                assert!(matches!(press(&mut ui, OpenFolder), Some((OpenFolder, _, _))));
            }
        }
    }

    #[test]
    fn activity_controls() {
        let _alone = alone();
        for z in [100, 150] {
            let Some(mut ui) = studio(z, "marmalade") else { return };
            // 显式以 Windows 排版验证「打字时让到一边」与「全屏时自动隐藏」开关
            ui.set_macos_layout(false);
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.wheel(9);
            let (_, _, frame) = ui.frame(0.6);
            if let Some(dir) = std::env::var_os("ACTIVITY_SHOTS") {
                save_pixmap_png(frame, std::path::PathBuf::from(dir).join(format!("activity-{z}.png")));
            }
            press(&mut ui, Toggle(Aside));
            press(&mut ui, Toggle(Fullscreen));
            assert!(ui.settings.step_aside && !ui.settings.hide_fullscreen);
            press(&mut ui, Toggle(Keys));
            assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Aside)));
        }
    }

    /// 验证 macOS 设置页隐藏仅 Windows 生效的两项开关后，排版、滚动范围、点击命中、音效默认关闭与更新区按钮均正确。
    #[test]
    fn macos_settings_hides_windows_only_toggles_and_keeps_layout_aligned() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        ui.set_macos_layout(true);
        assert!(!ui.settings.sounds, "音效默认应为关闭");
        assert_eq!(
            pages::overflow_for(&ui.footprints, true),
            pages::overflow_for(&ui.footprints, false) - 2,
            "macOS 隐藏两行设置后滚动上限应精确减少 2 行"
        );
        assert!(pages::field_row_for(Aside, &ui.footprints, true).is_none());
        assert!(pages::field_row_for(Fullscreen, &ui.footprints, true).is_none());
        let keys_row = pages::field_row_for(Keys, &ui.footprints, true).unwrap();
        let sleep_row = pages::field_row_for(SleepWait, &ui.footprints, true).unwrap();
        assert_eq!(sleep_row, keys_row + 1, "隐藏后「睡醒后多久追光标」应紧接「键盘互动」，无空行");

        press(&mut ui, Page(PAGE_SETTINGS));
        ui.update_info(crate::update::UpdateInfo {
            software: crate::update::Status::UpToDate,
            content: crate::update::ContentStatus::UpToDate,
            content_version: cat_update::content::BUILTIN,
        });

        let max = pages::overflow_for(&ui.footprints, true);
        for step in 0..=max {
            ui.scroll = step;
            ui.dirty = true;
            let _ = ui.frame(0.6);
            assert!(
                !ui.canvas.hits.iter().any(|(_, a)| matches!(a, Toggle(Aside | Fullscreen))),
                "scroll={step} macOS 设置页不得出现未实现的开关命中区"
            );
            for (r, _) in &ui.canvas.hits {
                assert!(r.x >= 0 && r.y >= 0 && r.x + r.w <= 960 && r.y + r.h <= 640);
            }
        }

        // 滚动到行为/声音区域：验证紧邻排版、音效默认关与点击命中，并在指定环境变量时保存截图
        let behavior_scroll = (keys_row - 1).clamp(0, max);
        ui.scroll = behavior_scroll;
        ui.dirty = true;
        let (_, _, behavior_frame) = ui.frame(0.6);
        if let Some(dir) = std::env::var_os("MACOS_SETTINGS_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            save_pixmap_png(behavior_frame, dir.join("macos-settings-behavior.png"));
        }
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Keys)));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == EditNumber(SleepWait)));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Audio)));
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == Slide(Volume)));
        press(&mut ui, Toggle(Audio));
        assert!(ui.settings.sounds);
        press(&mut ui, Toggle(Audio));
        assert!(!ui.settings.sounds);

        // 滚动到底部「启动 / 更新」区域：验证「打开所在文件夹」与新版「检查更新」按钮位置、点击响应及截图
        ui.wheel(100);
        assert_eq!(ui.scroll, max);
        let (_, _, update_frame) = ui.frame(0.6);
        if let Some(dir) = std::env::var_os("MACOS_SETTINGS_SHOTS") {
            let dir = std::path::PathBuf::from(dir);
            let _ = std::fs::create_dir_all(&dir);
            save_pixmap_png(update_frame, dir.join("macos-settings-update.png"));
        }
        let (folder_rect, _) = ui.canvas.hits.iter().find(|(_, a)| *a == OpenFolder).unwrap();
        let (check_rect, _) = ui.canvas.hits.iter().find(|(_, a)| *a == CheckUpdate).unwrap();
        assert_eq!((folder_rect.x, folder_rect.w, folder_rect.h), (648, 144, 34));
        assert_eq!((check_rect.x, check_rect.w, check_rect.h), (804, 112, 34));
        assert_eq!(folder_rect.y, check_rect.y);
        assert!(matches!(press(&mut ui, OpenFolder), Some((OpenFolder, _, _))));
        assert!(matches!(press(&mut ui, CheckUpdate), Some((CheckUpdate, _, _))));
    }
    /// 脚印与设置项单击生效，更新状态决定按钮能否点击。
    #[test]
    fn settings_page() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(PAGE_SETTINGS));
        use crate::update::Status;
        ui.wheel(3);
        ui.frame(0.6);
        for (idx, mode) in [
            (3, cat_settings::Track::Mud),
            (2, cat_settings::Track::Wet),
            (1, cat_settings::Track::Snow),
            (0, cat_settings::Track::Off),
        ] {
            press(&mut ui, TrackPick(idx));
            assert_eq!(ui.settings.track, mode);
            assert_eq!(ui.canvas.hits.iter().any(|(_, a)| *a == Slide(TrackTime)), mode != cat_settings::Track::Off);
        }
        ui.wheel(100);
        use crate::update::{ContentStatus, UpdateInfo};
        let v_builtin = cat_update::content::BUILTIN;
        for (info, action, enabled) in [
            (UpdateInfo::off(), CheckUpdate, false),
            (
                UpdateInfo { software: Status::Checking, content: ContentStatus::Idle, content_version: v_builtin },
                CheckUpdate,
                false,
            ),
            (
                UpdateInfo { software: Status::UpToDate, content: ContentStatus::Checking, content_version: v_builtin },
                CheckUpdate,
                false,
            ),
            (
                UpdateInfo { software: Status::UpToDate, content: ContentStatus::NoRelease, content_version: v_builtin },
                CheckUpdate,
                true,
            ),
            (
                UpdateInfo { software: Status::NoRelease, content: ContentStatus::NoRelease, content_version: v_builtin },
                CheckUpdate,
                true,
            ),
            (
                UpdateInfo {
                    software: Status::Failed("无法连接更新服务器".into()),
                    content: ContentStatus::NotWritable,
                    content_version: v_builtin,
                },
                CheckUpdate,
                true,
            ),
            (
                UpdateInfo {
                    software: Status::Ready("0.2.0".parse().unwrap()),
                    content: ContentStatus::RequiresSoftware("0.2.0".parse().unwrap()),
                    content_version: v_builtin,
                },
                InstallUpdate,
                true,
            ),
        ] {
            ui.update_info(info);
            ui.frame(0.6);
            assert_eq!(ui.canvas.hits.iter().any(|(_, a)| *a == action), enabled);
        }
        // 运行中收到新内容包，不重启即可按新分类筛选、选中新角色并穿上新服装；移除后仍不崩溃。
        let mut new_cat = ui.all[0].clone();
        new_cat.id = "pack-cat".into();
        new_cat.name = "云朵猫".into();
        new_cat.category = cat_core::Category::Custom;
        let mut new_hat = Wardrobe::builtin().in_slot(Slot::Head).next().unwrap().clone();
        new_hat.id = "pack-hat".into();
        new_hat.name = "星光帽".into();
        let mut extra_chars = cat_core::builtins();
        extra_chars.push(new_cat);
        let mut extra_wardrobe = Wardrobe::builtin().clone();
        extra_wardrobe.overlay(new_hat, true);
        let extra_idx = extra_chars.len() - 1;
        let extra_hat_idx = extra_wardrobe.items().iter().position(|g| g.id == "pack-hat").unwrap();
        let catalog = cat_update::content::Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: extra_chars,
            wardrobe: extra_wardrobe,
            ..cat_update::content::Catalog::builtin()
        };
        ui.set_catalog(&catalog);
        press(&mut ui, Page(PAGE_CHARACTERS));
        // 新角色携带的分类应立刻出现在筛选栏里，筛选后可直接选中。
        assert!(pages::visible_categories(&ui.all).contains(&Some(cat_core::Category::Custom)));
        press(&mut ui, CategoryFilter(Some(cat_core::Category::Custom)));
        press(&mut ui, Pick(extra_idx));
        assert_eq!(ui.settings.selected, "pack-cat");
        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, Wear(Slot::Head, Some(extra_hat_idx)));
        assert_eq!(current(&ui).get(Slot::Head).unwrap().item, "pack-hat");
        // 内容包去掉扩展项后刷新页面不崩溃，且保留原存档选择；空分类自动回退到全部。
        let builtin_catalog = cat_update::content::Catalog {
            version: v_builtin,
            ..cat_update::content::Catalog::builtin()
        };
        ui.set_catalog(&builtin_catalog);
        press(&mut ui, Page(PAGE_CHARACTERS));
        assert_eq!(pages::active_category(&ui.settings, &ui.all), None);
        assert_eq!(ui.settings.selected, "pack-cat");
        press(&mut ui, CategoryFilter(None));
        press(&mut ui, Page(PAGE_SETTINGS));
        ui.wheel(100);
        ui.frame(0.6);
        assert!(!ui.settings.auto_content);
        press(&mut ui, Toggle(AutoContent));
        assert!(ui.settings.auto_content);
        let auto = ui.settings.auto_update;
        press(&mut ui, Toggle(AutoUpdate));
        assert_ne!(auto, ui.settings.auto_update);
        ui.wheel(pages::field_row(SleepWait, &ui.footprints).unwrap() - ui.scroll);
        ui.frame(0.6);
        press(&mut ui, Step(SleepWait, 1));
        press(&mut ui, Step(FallWait, 1));
        press(&mut ui, Limit(0));
        let s = &ui.settings;
        assert_eq!((s.sleep_wait, s.fall_wait, s.chase_limit), (3., 2., 1200.));
        let mut tray = ui.settings.clone();
        tray.sleep_wait = 5.;
        ui.sync(tray);
        ui.frame(0.6);
        press(&mut ui, Step(SleepWait, -1));
        assert_eq!(ui.settings.sleep_wait, 4.5);
        // 描边粗细与颜色：滚回顶部可调，归零时描边颜色置灰不可点，自定义取色可实时改预览；图片角色两项均置灰。
        ui.wheel(-pages::overflow(&ui.footprints));
        ui.frame(0.6);
        let preview_default = ui.frame(0.6).2.data().to_vec();
        press(&mut ui, OutlineColorPick(Some(0x7ab8e8)));
        assert_eq!(ui.settings.outline_color.as_deref(), Some("7AB8E8"));
        assert_ne!(preview_default, ui.frame(0.6).2.data(), "改描边颜色应实时更新预览");
        press(&mut ui, OutlinePalette);
        ui.input(900, 263, true);
        ui.input(2000, 0, false);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.popup, Some(OutlinePalette));
        assert!(ui.settings.outline_hex().is_some());
        press(&mut ui, Cancel);
        press(&mut ui, OutlineColorPick(None));
        assert_eq!(ui.settings.outline_color, None);
        // 描边粗细调到 0 后，描边颜色不可点击
        let (r, _) = *ui.canvas.hits.iter().rfind(|(_, a)| *a == Slide(OutlineWidth)).unwrap();
        ui.input(r.x, r.y + r.h / 2, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.settings.outline_width, 0.);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| matches!(a, OutlineColorPick(_) | OutlinePalette)));
        // 图片角色下两行描边设置全部置灰不可点
        let pic_idx = ui.all.len();
        ui.all.push(sample_picture_character());
        press(&mut ui, Page(PAGE_CHARACTERS));
        ui.wheel(10);
        ui.frame(0.6);
        press(&mut ui, Pick(pic_idx));
        press(&mut ui, Page(PAGE_SETTINGS));
        assert!(!ui
            .canvas
            .hits
            .iter()
            .any(|(_, a)| matches!(a, Slide(OutlineWidth) | EditNumber(OutlineWidth) | OutlineColorPick(_) | OutlinePalette)));
    }
    #[test]
    fn parse_hex_and_numeric_inputs() {
        // 颜色解析：#RRGGBB、RRGGBB、三位简写、不分大小写、首尾空白
        for (raw, want) in [
            ("#3E8EDE", Some(0x3e8ede)),
            ("3e8ede", Some(0x3e8ede)),
            ("  #AbCdEf  ", Some(0xabcdef)),
            ("#f0a", Some(0xff00aa)),
            ("abc", Some(0xaabbcc)),
            ("#000", Some(0x000000)),
            ("000000", Some(0x000000)),
            ("FFF", Some(0xffffff)),
            ("＃369", Some(0x336699)),
            ("", None),
            ("#", None),
            ("#12", None),
            ("#1234", None),
            ("#12345", None),
            ("#1234567", None),
            ("#GGGGGG", None),
            ("not-a-color", None),
            ("##fff", None),
            ("12 3456", None),
        ] {
            assert_eq!(input::parse_hex_color(raw), want, "{raw:?}");
        }
        // 数值解析：带单位、全角字符、超范围夹紧、乱填返回 None
        let check = |f: Field, raw: &str, want: Option<f64>| {
            assert_eq!(input::numeric_spec(f).unwrap().parse(raw), want, "{f:?} {raw:?}");
        };
        check(Size, "100", Some(100.));
        check(Size, "100px", Some(100.));
        check(Size, "10", Some(36.));
        check(Size, "999", Some(150.));
        check(Size, "abc", None);
        check(Opacity, "80%", Some(80.));
        check(Opacity, "80 %", Some(80.));
        check(Opacity, "８０％", Some(80.));
        check(Opacity, "10%", Some(30.));
        check(Opacity, "200%", Some(100.));
        check(Opacity, "80 秒", None);
        check(OutlineWidth, "150%", Some(150.));
        check(OutlineWidth, "-5%", Some(0.));
        check(OutlineWidth, "500%", Some(200.));
        check(Speed, "45", Some(45.));
        check(Speed, "0", Some(1.));
        check(Speed, "999", Some(120.));
        check(SleepWait, "3 秒", Some(3.));
        check(SleepWait, "2.5秒", Some(2.5));
        check(SleepWait, "1.5s", Some(1.5));
        check(SleepWait, "2.3 秒", Some(2.5));
        check(SleepWait, "-2 秒", Some(0.));
        check(SleepWait, "9 秒", Some(5.));
        check(SleepWait, "3%", None);
        check(FallWait, "３ 秒", Some(3.));
        check(FallWait, "NaN", None);
        check(Volume, "0%", Some(5.));
        check(Volume, "120%", Some(100.));
        check(Volume, "", None);
    }
    #[test]
    fn numeric_input_controls() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        ui.settings.sounds = true;
        press(&mut ui, Page(PAGE_SETTINGS));
        assert!(!ui.settings.keyboard_interact);
        let type_str = |ui: &mut Studio, s: &str| {
            for ch in s.chars() {
                ui.typed(ch);
            }
        };
        // 点开大小直接输入，进入编辑时默认全选，回车生效
        press(&mut ui, EditNumber(Size));
        assert!(ui.editing() && ui.caret().is_some());
        assert!(ui.numeric_edit.as_ref().is_some_and(|e| e.field == Size && e.input.selected_all));
        type_str(&mut ui, "110");
        assert!(matches!(ui.key(Key::Enter), Some((SetNumber(Size), v, _)) if (v - 110.).abs() < 1e-6));
        assert_eq!(ui.settings.size, 110.);
        assert!(!ui.editing());
        ui.frame(0.6);

        // Esc 取消恢复原值
        press(&mut ui, EditNumber(Size));
        type_str(&mut ui, "40");
        assert_eq!(ui.key(Key::Escape), None);
        assert_eq!(ui.settings.size, 110.);
        ui.frame(0.6);

        // 带单位输入 + 点别处失焦生效
        press(&mut ui, EditNumber(Opacity));
        type_str(&mut ui, "80%");
        let blur_edit = ui.input(100, 300, true);
        ui.release();
        assert!(matches!(blur_edit, Some((SetNumber(Opacity), v, _)) if (v - 80.).abs() < 1e-6));
        assert_eq!(ui.settings.opacity, 0.8);
        ui.frame(0.6);

        // 超出范围取最近允许值；乱填恢复原值
        press(&mut ui, EditNumber(OutlineWidth));
        type_str(&mut ui, "500%");
        ui.key(Key::Enter);
        assert_eq!(ui.settings.outline_width, 2.0);
        ui.frame(0.6);
        press(&mut ui, EditNumber(OutlineWidth));
        type_str(&mut ui, "乱填");
        assert_eq!(ui.key(Key::Enter), None);
        assert_eq!(ui.settings.outline_width, 2.0);
        ui.frame(0.6);

        // Tab 顺次跳遍所有可用数值项（自动滚入视口）并提交每一项，Shift+Tab 回退
        press(&mut ui, EditNumber(Size));
        type_str(&mut ui, "96");
        assert!(matches!(ui.key(Key::Tab { shift: false }), Some((SetNumber(Size), _, _))));
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(Opacity));
        type_str(&mut ui, "75%");
        ui.key(Key::Tab { shift: false });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(OutlineWidth));
        ui.key(Key::Tab { shift: false });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(Speed));
        type_str(&mut ui, "42");
        ui.key(Key::Tab { shift: false });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(SleepWait));
        type_str(&mut ui, "3 秒");
        ui.key(Key::Tab { shift: false });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(FallWait));
        type_str(&mut ui, "1.5 秒");
        ui.key(Key::Tab { shift: false });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(Volume));
        type_str(&mut ui, "65%");
        ui.key(Key::Tab { shift: true });
        assert_eq!(ui.numeric_edit.as_ref().map(|e| e.field), Some(FallWait));
        // 窗口失焦同样提交
        type_str(&mut ui, "2 秒");
        assert!(matches!(ui.blur(), Some((SetNumber(FallWait), _, _))));
        assert_eq!(
            (
                ui.settings.size,
                ui.settings.opacity,
                ui.settings.follow_speed,
                ui.settings.sleep_wait,
                ui.settings.fall_wait,
                ui.settings.sound_volume,
            ),
            (96., 0.75, 42., 3., 2., 0.65)
        );
        assert!(!ui.settings.keyboard_interact, "设置窗口输入与键盘互动无关");

        // 关闭音效后，音量数值不可编辑
        ui.frame(0.6);
        press(&mut ui, Toggle(Audio));
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == EditNumber(Volume)));

        // 新增的脚印保留时间滑动条自动具备同样数值输入能力
        ui.wheel(-100);
        ui.frame(0.6);
        ui.wheel(3);
        ui.frame(0.6);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == EditNumber(TrackTime)));
        press(&mut ui, TrackPick(1));
        press(&mut ui, EditNumber(TrackTime));
        type_str(&mut ui, "15 秒");
        assert!(matches!(ui.key(Key::Enter), Some((SetNumber(TrackTime), v, _)) if (v - 15.).abs() < 1e-6));
        assert_eq!(ui.settings.track_seconds(), Some(15));
        ui.frame(0.6);
        press(&mut ui, EditNumber(TrackTime));
        type_str(&mut ui, "99");
        ui.key(Key::Enter);
        assert_eq!(ui.settings.track_seconds(), Some(30));
    }
    #[test]
    fn color_hex_input_controls() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        // 服装颜色：直接输入三位简写、六位、粘贴、复制、实时预览、无效不黑屏
        press(&mut ui, Page(1));
        press(&mut ui, Wear(Slot::Head, garment("cap")));
        press(&mut ui, Palette(Slot::Head, 0));
        assert!(ui.editing() && ui.color_edit.as_ref().is_some_and(|ce| ce.focused && !ce.invalid));
        let before_preview = ui.frame(0.6).2.data().to_vec();
        for ch in "f0a".chars() {
            ui.typed(ch);
        }
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0], 0xff00aa);
        assert!(!ui.color_edit.as_ref().unwrap().invalid);
        assert_ne!(before_preview, ui.frame(0.6).2.data(), "有效颜色应立即更新预览");
        // 粘贴带空白和大小写的 6 位颜色
        ui.key(Key::SelectAll);
        assert!(ui.paste("  #1a2B3c \n").is_some());
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0], 0x1a2b3c);
        // 复制按钮与 Ctrl+C
        press(&mut ui, CopyColor);
        assert_eq!(ui.take_copy().as_deref(), Some("#1A2B3C"));
        assert_eq!(ui.copy().as_deref(), Some("#1a2B3c"));
        // 无效输入：给出明显提示，保留原色，绝不变成黑色
        ui.key(Key::SelectAll);
        assert_eq!(ui.paste("#ZZZZZZ"), None);
        assert!(ui.color_edit.as_ref().unwrap().invalid);
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0], 0x1a2b3c);
        assert_eq!(wardrobe::from_hsv(ui.hsv), 0x1a2b3c);
        // 清空也不变成黑色
        ui.key(Key::SelectAll);
        assert_eq!(ui.key(Key::Backspace), None);
        assert!(ui.color_edit.as_ref().unwrap().invalid);
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0], 0x1a2b3c);
        // 无效时按回车不关闭弹窗，按 Esc 关闭并保留原色
        ui.key(Key::Enter);
        assert_eq!(ui.popup, Some(Palette(Slot::Head, 0)));
        ui.key(Key::Escape);
        ui.frame(0.6);
        assert_eq!(ui.popup, None);
        assert_eq!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Head).unwrap().1[0], 0x1a2b3c);

        // 描边颜色：共用同一套颜色输入逻辑
        press(&mut ui, Page(PAGE_SETTINGS));
        press(&mut ui, OutlinePalette);
        assert!(ui.paste("369").is_some());
        assert_eq!(ui.settings.outline_color.as_deref(), Some("336699"));
        ui.key(Key::SelectAll);
        assert_eq!(ui.paste("bad-hex"), None);
        assert!(ui.color_edit.as_ref().unwrap().invalid);
        assert_eq!(ui.settings.outline_color.as_deref(), Some("336699"));
        // 拖动色相后恢复有效显示
        ui.input(800, 394, true);
        ui.release();
        ui.frame(0.6);
        assert!(!ui.color_edit.as_ref().unwrap().invalid);
    }
    /// 服装图片只画一次；界面没变时只更新预览那一小块。
    #[test]
    fn cached() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(1));
        let n = ui.canvas.garments.len();
        assert_eq!(n, Wardrobe::builtin().in_slot(Slot::Head).count());
        let (_, y, part) = ui.frame(1.7);
        assert!(y > 0 && part.width() < 300 && part.height() < 300);
        press(&mut ui, Page(0));
        press(&mut ui, Page(1));
        assert_eq!(ui.canvas.garments.len(), n);
        ui.expose();
        assert_eq!(ui.frame(1.7).2.width(), 960);
    }
    #[test]
    fn lost_first_window_frame() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        ui.expose();
        // 模拟整帧已提交却没留在窗口上。此后没有输入，也没有 WM_PAINT。
        let expected = ui.window_frame(0.6).2.data().to_vec();
        assert_eq!(expected.len(), 960 * 640 * 4);
        let mut recovered = 0;
        for _ in 0..15 {
            // 固定动画时间，整张图（包括预览）应该逐像素相同。
            let (x, y, frame) = ui.window_frame(0.6);
            if frame.width() == 960 {
                assert_eq!((x, y), (0, 0));
                assert!(frame.data() == expected);
                recovered += 1;
            } else {
                assert!(frame.width() < 300 && frame.height() < 300);
            }
        }
        assert_eq!(recovered, 1);
    }
    #[test]
    fn update_screenshots() {
        let Some(dir) = std::env::var_os("UPDATE_SHOTS") else { return };
        let _guard = alone();
        let dir = std::path::PathBuf::from(dir);
        let painter = crate::notice::Painter::new().unwrap();
        use crate::update::{ContentStatus as C, Status, UpdateInfo};
        use cat_update::{content::Offer, Version};
        let items: Vec<cat_update::content::Item> =
            serde_json::from_slice(&std::fs::read(dir.join("items.json")).unwrap()).unwrap();
        let images = items
            .iter()
            .filter(|i| !i.icon.is_empty())
            .map(|i| i.pixels().unwrap())
            .collect();
        let v = Version(1, 1, 0);
        let o = std::sync::Arc::new(Offer {
            summary: "新增 2 个动物、5 件衣服".into(),
            total: 7,
            version: v,
            size: 307200,
            images,
            first_kind: "animal".into(),
        });
        for z in [100, 150] {
            let mut ui = studio(z, "marmalade").unwrap();
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.wheel(100);
            let available = C::Available(o.clone());
            ui.update_info(UpdateInfo {
                software: Status::Ready(v),
                content: available.clone(),
                content_version: Version(1, 0, 0),
            });
            ui.expose();
            save_pixmap_png(ui.frame(0.6).2, dir.join(format!("settings-{z}.png")));
            for (name, c) in [
                ("notice", available),
                ("progress", C::Downloading(62)),
                ("cancelled", C::Cancelled),
                ("retry", C::Failed("无法连接更新服务器".into())),
                ("done", C::Updated(v)),
            ] {
                save_pixmap_png(&painter.draw(z as f32 / 100., &c, Some(&o)), dir.join(format!("{name}-{z}.png")));
            }
        }
    }
    #[test]
    fn desktop_settings_click_targets() {
        use crate::update::{ContentStatus, Status, UpdateInfo};
        let _alone = alone();
        for z in [100, 150] {
            let Some(mut ui) = studio(z, "marmalade") else { return };
            // 对齐 Windows `tests/desktop.rs` 的固定点击坐标校验
            ui.set_macos_layout(false);
            let hit = |ui: &Studio, x, y| {
                ui.canvas.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a)
            };
            assert_eq!(hit(&ui, 704, 34), Some(Page(PAGE_SETTINGS)));
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.update_info(UpdateInfo {
                software: Status::UpToDate,
                content: ContentStatus::UpToDate,
                content_version: cat_update::content::BUILTIN,
            });
            ui.frame(0.6);
            for x in [565, 807] {
                assert_eq!(hit(&ui, x, 218), Some(Slide(Size)));
            }
            // 与 desktop.rs 的 custom_hotkeys 一致，第一次组合键冲突后再录制 F8。
            let conflict = cat_settings::Hotkey { mods: 7, vk: b'2' };
            let f8 = cat_settings::Hotkey { mods: 0, vk: 119 };
            ui.settings.hotkeys[2] = Some(conflict);
            ui.wheel(23);
            for key in [conflict, f8] {
                ui.frame(0.6);
                assert_eq!(hit(&ui, 620, 218), Some(Record(0)));
                ui.input(620, 218, true);
                ui.release();
                assert_eq!(ui.shortcuts.recording, Some(0));
                let action = ui.record_key(key).map(|edit| edit.0);
                assert_eq!(action, (key == f8).then_some(Bind(0, Some(f8))));
            }
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.wheel(40);
            ui.frame(0.6);
            assert_eq!(hit(&ui, 890, 218), Some(Toggle(Autostart)));
            assert_eq!(hit(&ui, 890, 264), Some(Toggle(Startup)));
            assert_eq!(hit(&ui, 888, 310), Some(CheckUpdate));
            assert_eq!(hit(&ui, 922, 34), Some(Close));
        }
    }

    #[test]
    fn shortcut_recording() {
        use cat_settings::{DEFAULT_KEYS, Hotkey};
        let _alone = alone();
        for z in [100, 150] {
            let Some(mut ui) = studio(z, "marmalade") else { return };
            let shot = |ui: &mut Studio, name: &str| {
                if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
                    let dir = std::path::PathBuf::from(dir);
                    std::fs::create_dir_all(&dir).unwrap();
                    ui.expose();
                    save_pixmap_png(ui.frame(0.6).2, dir.join(format!("shortcut-{name}-{z}.png")));
                }
            };
            ui.frame(0.6);
            press(&mut ui, Page(PAGE_SETTINGS));
            ui.wheel(pages::field_row(Shortcut(0), &ui.footprints).unwrap() - 1);
            ui.frame(0.6);
            // 逐行检查实际点击区。后五行原来的两个按钮都发出 Bind(i, None)，须区分位置。
            let check_rows = |ui: &mut Studio, keys: cat_settings::Hotkeys| {
                ui.frame(0.6);
                for (i, key) in keys.iter().enumerate() {
                    let y = 218 + 46 * i as i32;
                    let hit = |x| ui.canvas.hits.iter().rev().find(|(r, _)| r.contains(x, y)).map(|(_, a)| *a);
                    assert_eq!(hit(502), Some(Record(i)));
                    assert_eq!(hit(767), Some(Record(i)));
                    assert_eq!(hit(808), key.map(|_| Bind(i, None)));
                    assert_eq!(hit(885), (i == 0).then_some(Bind(0, DEFAULT_KEYS[0])));
                    let count = ui.canvas.hits.iter().filter(|(_, a)| matches!(a, Bind(j, _) if *j == i)).count();
                    assert_eq!(count, usize::from(key.is_some()) + usize::from(i == 0));
                }
            };
            check_rows(&mut ui, DEFAULT_KEYS);
            press(&mut ui, Record(1));
            assert!(ui.record_key(Hotkey { mods: 2, vk: 17 }).is_none());
            assert_eq!(ui.shortcuts.recording, Some(1));
            shot(&mut ui, "record");
            assert!(ui.record_key(DEFAULT_KEYS[0].unwrap()).is_none());
            assert!(ui.shortcuts.error.as_ref().unwrap().1.contains(pages::LABELS[0]));
            shot(&mut ui, "duplicate");
            press(&mut ui, Record(1));
            assert!(ui.record_key(Hotkey { mods: 0, vk: 27 }).is_none());
            assert_eq!(ui.shortcuts.recording, None);
            press(&mut ui, Record(1));
            ui.blur();
            assert_eq!(ui.shortcuts.recording, None);
            for vk in [b'B', b'1'] {
                press(&mut ui, Record(1));
                assert!(ui.record_key(Hotkey { mods: 0, vk }).is_none());
                assert!(ui.shortcuts.error.is_some());
            }
            press(&mut ui, Record(0));
            let k = Hotkey { mods: 0, vk: 116 };
            assert_eq!(ui.record_key(k).unwrap().0, Bind(0, Some(k)));
            ui.key_result(DEFAULT_KEYS, [false; 6], Some(0));
            assert_eq!(ui.settings.hotkeys, DEFAULT_KEYS);
            assert!(ui.shortcuts.error.as_ref().unwrap().1.contains("占用"));
            assert_eq!(press(&mut ui, Bind(0, None)).unwrap().0, Bind(0, None));
            ui.key_result([None; 6], [false; 6], None);
            check_rows(&mut ui, [None; 6]);
            let reset = Bind(0, DEFAULT_KEYS[0]);
            assert_eq!(press(&mut ui, reset).unwrap().0, reset);
            ui.key_result(DEFAULT_KEYS, [false; 6], None);
            check_rows(&mut ui, DEFAULT_KEYS);
            let mut keys = DEFAULT_KEYS;
            for i in 1..6 {
                press(&mut ui, Record(i));
                let key = Hotkey { mods: 2, vk: b'0' + i as u8 };
                keys[i] = Some(key);
                assert_eq!(ui.record_key(key).unwrap().0, Bind(i, Some(key)));
                ui.key_result(keys, [false; 6], None);
                check_rows(&mut ui, keys);
                if i == 1 {
                    shot(&mut ui, "mixed");
                }
            }
            ui.key_result(keys, [true; 6], None);
            check_rows(&mut ui, keys);
            shot(&mut ui, "busy");
            for i in 1..6 {
                assert_eq!(press(&mut ui, Bind(i, None)).unwrap().0, Bind(i, None));
                keys[i] = None;
                ui.key_result(keys, keys.map(|k| k.is_some()), None);
                check_rows(&mut ui, keys);
            }
        }
    }

    #[test]
    fn screenshots() {
        let _alone = alone();
        let Some(dir) = std::env::var_os("STUDIO_SHOTS") else { return };
        let dir = std::path::PathBuf::from(dir);
        std::fs::create_dir_all(&dir).unwrap();
        for z in [100, 150, 200] {
            let mut ui = studio(z, "marmalade").unwrap();
            let shot = |ui: &mut Studio, label: &str| {
                ui.expose();
                let (_, _, frame) = ui.frame(0.6);
                assert_eq!((frame.width(), frame.height()), (960 * z as u32 / 100, 640 * z as u32 / 100));
                save_pixmap_png(frame, dir.join(format!("{label}-{z}.png")));
            };
            shot(&mut ui, "01-characters");
            press(&mut ui, CoatColor(0, 0x8f99a6));
            press(&mut ui, CoatTab(1));
            press(&mut ui, CoatColor(1, 0x3f444f));
            shot(&mut ui, "01d-characters-coat-edited");
            press(&mut ui, CoatPalette(1));
            shot(&mut ui, "01e-characters-coat-picker");
            press(&mut ui, Cancel);
            press(&mut ui, CoatReset);
            let hamster_idx = ui.all.iter().position(|c| c.id == "hamster").unwrap();
            let marmalade_idx = ui.all.iter().position(|c| c.id == "marmalade").unwrap();
            ui.wheel(5);
            ui.frame(0.6);
            press(&mut ui, Pick(hamster_idx));
            press(&mut ui, CoatColor(0, 0xf2e2c6));
            shot(&mut ui, "01g-characters-coat-5slots");
            press(&mut ui, CoatReset);
            ui.wheel(-10);
            ui.frame(0.6);
            press(&mut ui, Pick(marmalade_idx));
            press(&mut ui, CategoryFilter(Some(cat_core::Category::Dog)));
            shot(&mut ui, "01c-characters-dogs");
            press(&mut ui, CategoryFilter(None));
            ui.wheel(5);
            shot(&mut ui, "01b-characters-bottom");
            ui.wheel(-10);
            let first = ui.frame(0.7).2.data().to_vec();
            assert_ne!(first, ui.frame(1.7).2.data());
            let before = std::time::Instant::now();
            for n in 0..10 {
                ui.frame(2. + n as f32 / 30.);
            }
            let time = before.elapsed() / 10;
            press(&mut ui, Page(1));
            shot(&mut ui, "02-empty");
            let looks = [
                ("秋日出游", ["beanie", "round-glasses", "bow", "striped-shirt", "backpack", "sneakers"]),
                ("雨天散步", ["cap", "", "", "overalls", "", "rain-boots"]),
                ("晚宴", ["top-hat", "sunglasses", "", "", "cape", "ankle-boots"]),
            ];
            for (name, ids) in looks {
                for (slot, id) in ["head", "eyes", "neck", "body", "back", "feet"].into_iter().zip(ids) {
                    let slot = Slot::ALL.into_iter().find(|s| s.key() == slot).unwrap();
                    ui.apply(Wear(slot, if id.is_empty() { None } else { garment(id) }), 0.);
                }
                ui.apply(ConfirmSave(label(name)), 0.);
            }
            ui.apply(Load(0), 0.);
            let before = std::time::Instant::now();
            ui.frame(0.6);
            std::fs::write(
                dir.join(format!("time-{z}.txt")),
                format!("preview {time:.2?}, page {:.2?}", before.elapsed()),
            )
            .unwrap();
            ui.wheel(-100);
            ui.frame(0.6);
            for (i, slot) in Slot::ALL.into_iter().enumerate() {
                press(&mut ui, Tab(i));
                shot(&mut ui, &format!("03-{}", slot.key()));
            }
            press(&mut ui, Tab(0));
            press(&mut ui, HeadGroup(2));
            shot(&mut ui, "03-head-hoods");
            press(&mut ui, HeadGroup(0));
            press(&mut ui, Tab(wardrobe::SETS_TAB));
            shot(&mut ui, "03-sets");
            press(&mut ui, Tab(0));
            ui.wheel(14);
            ui.frame(0.6);
            press(&mut ui, Color(Slot::Head, 0, 0xfbfaf5));
            shot(&mut ui, "04-recolored");
            press(&mut ui, Palette(Slot::Head, 1));
            ui.input(800, 394, true);
            ui.release();
            shot(&mut ui, "05-picker");
            press(&mut ui, FocusColorInput);
            ui.paste("#3E8EDE");
            shot(&mut ui, "18-color-hex-valid");
            press(&mut ui, Cancel);
            shot(&mut ui, "06-custom");
            press(&mut ui, Save);
            shot(&mut ui, "07-save");
            press(&mut ui, ConfirmSave(label("搭配 1")));
            shot(&mut ui, "08-bottom");
            press(&mut ui, Delete(3));
            shot(&mut ui, "09-delete");
            press(&mut ui, ConfirmDelete(3));
            press(&mut ui, Page(PAGE_ACTIONS));
            shot(&mut ui, "22-actions");
            let spin_idx = ui.moves.items().iter().position(|m| m.id() == "spin").unwrap();
            let hop_idx = ui.moves.items().iter().position(|m| m.id() == "hop").unwrap();
            press(&mut ui, ToggleIdleMove(spin_idx));
            press(&mut ui, SelectIdleMove(hop_idx));
            ui.expose();
            let (_, _, frame) = ui.frame(1.55);
            assert_eq!((frame.width(), frame.height()), (960 * z as u32 / 100, 640 * z as u32 / 100));
            save_pixmap_png(frame, dir.join(format!("23-actions-selected-{z}.png")));
            press(&mut ui, SelectIdleMove(hop_idx));
            press(&mut ui, ToggleIdleMove(spin_idx));
            ui.wheel(10);
            ui.frame(0.6);
            press(&mut ui, ToyPick(3));
            shot(&mut ui, "24-actions-toys");
            press(&mut ui, Page(PAGE_SETTINGS));
            shot(&mut ui, "10-settings");
            press(&mut ui, EditNumber(Opacity));
            shot(&mut ui, "17-numeric-input");
            ui.key(Key::Escape);
            press(&mut ui, OutlinePalette);
            shot(&mut ui, "15-outline-picker");
            ui.paste("#ZZZZ");
            shot(&mut ui, "19-color-hex-invalid");
            press(&mut ui, Cancel);
            ui.wheel(3);
            ui.frame(0.6);
            press(&mut ui, TrackPick(1));
            shot(&mut ui, "16-tracks");
            ui.update_info(crate::update::UpdateInfo {
                software: crate::update::Status::UpToDate,
                content: crate::update::ContentStatus::Updated(cat_update::Version(1, 0, 0)),
                content_version: cat_update::Version(1, 0, 0),
            });
            ui.wheel(100);
            shot(&mut ui, "14-update");
            ui.set_autostart(crate::autostart::AutostartState::on());
            shot(&mut ui, "25-autostart-on");
            ui.set_autostart(
                crate::autostart::AutostartState::off().with_error("无法开启：系统拒绝写入启动项"),
            );
            shot(&mut ui, "26-autostart-error");
            ui.set_autostart(crate::autostart::AutostartState::off());
            ui.update_info(crate::update::UpdateInfo {
                software: crate::update::Status::NoRelease,
                content: crate::update::ContentStatus::NoRelease,
                content_version: cat_update::content::BUILTIN,
            });
            shot(&mut ui, "20-update-norelease");
            ui.update_info(crate::update::UpdateInfo {
                software: crate::update::Status::Failed("无法连接更新服务器".into()),
                content: crate::update::ContentStatus::NotWritable,
                content_version: cat_update::content::BUILTIN,
            });
            shot(&mut ui, "21-update-failed");
            ui.update_info(crate::update::UpdateInfo {
                software: crate::update::Status::Ready(cat_update::Version(0, 2, 0)),
                content: crate::update::ContentStatus::RequiresSoftware(cat_update::Version(0, 2, 0)),
                content_version: cat_update::content::BUILTIN,
            });
            shot(&mut ui, "22-update-requires-software");
            ui.update_info(crate::update::UpdateInfo {
                software: crate::update::Status::UpToDate,
                content: crate::update::ContentStatus::UpToDate,
                content_version: cat_update::content::BUILTIN,
            });
            ui.wheel(-100);
            ui.frame(0.6);
            if !ui.settings.hide_pointer {
                press(&mut ui, Toggle(Hide));
                assert!(ui.settings.hide_pointer);
            }
            press(&mut ui, Toggle(Hide));
            assert!(!ui.settings.hide_pointer);
            let click = |ui: &mut Studio, x, y| {
                ui.input(x, y, true);
                ui.release();
                ui.frame(0.6);
            };
            click(&mut ui, 890, 448);
            assert!(ui.settings.show_dot);
            ui.wheel(pages::field_row_for(Audio, &ui.footprints, ui.macos_layout).unwrap() - 5 - ui.scroll);
            shot(&mut ui, "11-sound");
            press(&mut ui, Toggle(Audio));
            click(&mut ui, 890, 402);
            assert!(!ui.settings.sounds);
            click(&mut ui, 790, 448);
            assert_eq!(ui.settings.sound_volume, 0.5);
            click(&mut ui, 890, 494);
            assert!(!ui.settings.click_sound);
            click(&mut ui, 890, 402);
            click(&mut ui, 813, 448);
            assert_eq!(ui.settings.sound_volume, 1.);
            click(&mut ui, 890, 494);
            assert!(ui.settings.click_sound);
            ui.wheel(pages::field_row(Startup, &ui.footprints).unwrap() - 9 - ui.scroll);
            ui.frame(0.6);
            click(&mut ui, 890, 586);
            assert!(!ui.settings.open_settings_on_start);
            let mut ui = studio(z, "midnight").unwrap();
            ui.all.push(sample_picture_character());
            ui.settings.selected = "custom-picture".into();
            ui.dirty = true;
            ui.frame(0.6);
            shot(&mut ui, "01f-characters-picture-coat");
            press(&mut ui, Page(PAGE_WARDROBE));
            shot(&mut ui, "12-picture");
            press(&mut ui, Page(PAGE_SETTINGS));
            shot(&mut ui, "16-picture-settings");
        }
    }
    /// 确认动作卡片的固定取景框对六个动作与最大体型/高帽角色都完整保留身体和地面影子，不被底边或顶边切断。
    #[test]
    fn move_card_crop_fits_every_move_and_largest_characters() {
        let _alone = alone();
        let Some(ui) = studio(100, "marmalade") else { return };
        let gpu = ui.gpu();
        let mut dressed = Outfit::default();
        for (slot, id) in [(Slot::Head, "top-hat"), (Slot::Back, "cape"), (Slot::Feet, "rain-boots")] {
            dressed.set(slot, Some(Worn::new(id)));
        }
        let mut wizard_hat = Outfit::default();
        wizard_hat.set(Slot::Head, Some(Worn::new("wizard-hat")));
        let mut bunny_hood = Outfit::default();
        bunny_hood.set(Slot::Head, Some(Worn::new("bunny-hood")));
        let mut grand_cloak = Outfit::default();
        grand_cloak.set(Slot::Back, Some(Worn::new("grand-cloak")));
        let [cl, cu, cw, ch] = paint::MOVE_CROP;
        let (x_min, x_max) = (cl as u32, (cl + cw) as u32);
        let (y_min, y_max) = (cu as u32, (cu + ch) as u32);
        for ch_def in ui.all.iter().filter(|c| {
            matches!(c.id.as_str(), "marmalade" | "bunny" | "bear" | "golden" | "samoyed" | "husky" | "corgi" | "duck")
        }) {
            for o in [
                Outfit::default(),
                dressed.clone(),
                wizard_hat.clone(),
                bunny_hood.clone(),
                grand_cloak.clone(),
            ] {
                for mv in cat_core::MoveLibrary::builtin().items() {
                    for frac in [0.0, 0.25, 0.5, 0.75, 1.0] {
                        let t = if frac == 1.0 { mv.preview_at() } else { mv.duration() * frac };
                        let st = cat_core::State::still_idle_move(mv.clone(), t, -0.85);
                        let (img, _) = gpu.dressed(ch_def, &o, Wardrobe::builtin(), &st, 1.0).unwrap();
                        for (x, y, p) in img.enumerate_pixels() {
                            if p[3] > 4 {
                                assert!(
                                    x >= x_min && x < x_max && y >= y_min && y < y_max,
                                    "{} {}@{t:.2} 像素 ({x},{y}) 超出取景框 x:{x_min}..{x_max} y:{y_min}..{y_max}",
                                    ch_def.id,
                                    mv.id()
                                );
                            }
                        }
                    }
                }
            }
        }
        // 两足角色（柯尔鸭）在动作卡片中修改描边粗细与颜色也应生效
        let mut ui_duck = studio(100, "duck").unwrap();
        press(&mut ui_duck, Page(PAGE_ACTIONS));
        let base_thumb = ui_duck
            .canvas
            .move_thumbs
            .iter()
            .find(|(k, _)| k.0 == "duck" && k.4 == "sway")
            .expect("动作页应生成柯尔鸭动作缩略图")
            .1
            .1
            .data()
            .to_vec();
        ui_duck.settings.outline_width = 1.8;
        ui_duck.settings.outline_color = Some("00E5FF".into());
        ui_duck.dirty = true;
        ui_duck.frame(0.6);
        let colored_thumb = ui_duck
            .canvas
            .move_thumbs
            .iter()
            .find(|(k, _)| k.0 == "duck" && k.3 == Some(0x00E5FF) && k.4 == "sway")
            .expect("修改描边后应重新生成柯尔鸭动作缩略图")
            .1
            .1
            .data();
        assert_ne!(base_thumb.as_slice(), colored_thumb, "动作页中柯尔鸭的描边粗细与颜色应生效");
    }

    #[test]
    fn content_pack_wardrobe_supports_head_filter_requires_and_removal() {
        let _alone = alone();
        use cat_update::content::Catalog;
        let gpu = cat_render::Offscreen::new().expect("无可用显卡或软件渲染");
        let mut ui = Studio::new(Settings::default(), 1., gpu).unwrap();
        let builtins = cat_core::builtins();
        let mut pack_hat = Wardrobe::builtin().get("santa-hat").unwrap().clone();
        pack_hat.id = "pack-hat".into();
        let mut pack_dress = Wardrobe::builtin().get("maid-dress").unwrap().clone();
        pack_dress.id = "pack-dress".into();
        let mut pack_apron = Wardrobe::builtin().get("maid-apron").unwrap().clone();
        pack_apron.id = "pack-apron".into();
        pack_apron.requires = Some(cat_core::Requires { slot: Slot::Body, default: Some("pack-dress".into()) });
        let mut w_v1 = Wardrobe::builtin().clone();
        w_v1.overlay(pack_hat, true);
        w_v1.overlay(pack_dress, true);
        w_v1.overlay(pack_apron, true);
        let v1 = Catalog {
            version: cat_update::Version(1, 0, 0),
            characters: builtins.clone(),
            wardrobe: w_v1,
            ..Catalog::builtin()
        };
        ui.set_catalog(&v1);
        ui.frame(0.6);

        // 切到换装页，用桌面端到端测试同样的坐标点「帽饰」分组 (514, 272) 再点 pack-hat (761, 514)
        press(&mut ui, Page(PAGE_WARDROBE));
        ui.input(514, 272, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.head_group, 1);
        ui.input(761, 514, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(current(&ui).get(Slot::Head).map(|w| w.item.as_str()), Some("pack-hat"));

        // 裸身点内容包里的 pack-apron，自动穿齐 pack-dress
        press(&mut ui, Clear);
        let apron_idx = ui.wardrobe.items().iter().position(|g| g.id == "pack-apron").unwrap();
        press(&mut ui, Tab(5));
        press(&mut ui, Wear(Slot::Back, Some(apron_idx)));
        assert_eq!(current(&ui).get(Slot::Body).map(|w| w.item.as_str()), Some("pack-dress"));
        assert_eq!(current(&ui).get(Slot::Back).map(|w| w.item.as_str()), Some("pack-apron"));

        // 情况 A：内容包移除被依赖的 pack-dress，保留 pack-apron（改为默认依赖内置连衣裙）-> 悬空 pack-apron 被清理，渲染不崩溃
        let mut pack_apron_v2 = Wardrobe::builtin().get("maid-apron").unwrap().clone();
        pack_apron_v2.id = "pack-apron".into();
        let mut w_v2 = Wardrobe::builtin().clone();
        w_v2.overlay(pack_apron_v2, true);
        let v2 = Catalog {
            version: cat_update::Version(2, 0, 0),
            characters: builtins.clone(),
            wardrobe: w_v2,
            ..Catalog::builtin()
        };
        ui.set_catalog(&v2);
        ui.frame(0.6);
        assert!(current(&ui).get(Slot::Back).is_none(), "被依赖的 pack-dress 移除后，悬空的 pack-apron 应被清理");

        // 情况 B：内容包同时移除 pack-dress 和 pack-apron -> 存档不崩溃，界面视为未穿戴
        let v3 = Catalog {
            version: cat_update::Version(3, 0, 0),
            characters: builtins,
            wardrobe: Wardrobe::builtin().clone(),
            ..Catalog::builtin()
        };
        ui.set_catalog(&v3);
        ui.frame(0.6);
        assert!(wardrobe::worn(&ui.wardrobe, &current(&ui), Slot::Back).is_none());
    }

    #[test]
    fn autostart_setting_ui_does_not_persist_to_settings_json() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(PAGE_SETTINGS));
        ui.wheel(100);
        ui.frame(0.6);

        // 「开机自动启动」和「启动时打开设置」并列出现在「启动」一栏
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Autostart)));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Startup)));
        let before_settings = ui.settings.clone();
        let emitted = press(&mut ui, Toggle(Autostart));
        assert!(matches!(emitted, Some((Toggle(Autostart), _, _))));
        assert_eq!(ui.settings, before_settings, "开机自动启动不写入 settings.json");
        let serialized = serde_json::to_string(&ui.settings).unwrap();
        assert!(!serialized.contains("autostart") && !serialized.contains("autoStart"));

        // 外部状态（开启 / 任务管理器禁用 / 写入失败 / 不支持）会实时刷新界面
        let off_pixels = ui.frame(0.6).2.data().to_vec();
        ui.set_autostart(crate::autostart::AutostartState::on());
        let on_pixels = ui.frame(0.6).2.data().to_vec();
        assert_ne!(off_pixels, on_pixels, "开启后开关外观应更新");

        ui.set_autostart(
            crate::autostart::AutostartState::off().with_error("无法开启：系统拒绝写入启动项"),
        );
        let err_pixels = ui.frame(0.6).2.data().to_vec();
        assert_ne!(off_pixels, err_pixels, "写入失败时应显示简短原因");

        ui.set_autostart(crate::autostart::AutostartState::disabled_by_system());
        let tm_pixels = ui.frame(0.6).2.data().to_vec();
        assert_ne!(on_pixels, tm_pixels, "任务管理器禁用时开关应显示关闭");
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Autostart)));

        ui.set_autostart(crate::autostart::AutostartState::unsupported());
        ui.frame(0.6);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == Toggle(Autostart)));
    }

    #[test]
    fn content_jump_clears_try_on_even_on_the_same_page() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, HeadGroup(3));
        let saved = ui.settings.clone();
        let hat = garment("wizard-hat").unwrap();
        let (r, _) = *ui.canvas.hits.iter().find(|(_, a)| *a == Wear(Slot::Head, Some(hat))).unwrap();
        ui.input(r.x + 54, r.y + 64, false);
        assert!(ui.preview.has_hover_outfit());
        assert!(ui.frame_interval().as_millis() < 17);
        assert!(ui.jump_to(PAGE_WARDROBE).is_none());
        ui.frame(0.7);
        assert!(ui.hovered_wardrobe.is_none() && !ui.preview.has_hover_outfit());
        assert_eq!(ui.preview.effective_outfit(), &current(&ui));
        assert_eq!(ui.settings, saved);
        assert!(ui.take_edit().is_none());
    }

    #[test]
    fn content_jump_closes_zoom_and_stops_action_preview() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(PAGE_ACTIONS));
        press(&mut ui, SelectIdleMove(0));
        assert!(ui.synced_move().is_some());
        assert!(ui.preview.set_zoomed(true));
        let draw = |ui: &mut Studio, time, name: &str| {
            let frame = ui.frame(time).2;
            assert_eq!(frame.width(), 960);
            if let Some(dir) = std::env::var_os("STUDIO_SHOTS") {
                std::fs::create_dir_all(&dir).unwrap();
                save_pixmap_png(frame, std::path::Path::new(&dir).join(name));
            }
        };
        ui.layout_changed();
        draw(&mut ui, 0.7, "content-before-jump.png");
        assert!(ui.jump_to(PAGE_CHARACTERS).is_none());
        draw(&mut ui, 0.8, "content-jump.png");
        assert!(!ui.preview_zoomed());
        assert!(ui.synced_move().is_none());
        assert!(ui.canvas.hits.iter().any(|(_, a)| matches!(a, Pick(_))));
        assert!(ui.take_edit().is_none());

        press(&mut ui, Page(PAGE_SETTINGS));
        press(&mut ui, EditNumber(Size));
        ui.typed('9');
        ui.typed('3');
        assert!(matches!(ui.jump_to(PAGE_ACTIONS), Some((SetNumber(Size), 93., _))));
        assert!(!ui.editing() && ui.take_edit().is_none());
    }

    #[test]
    fn interactive_preview_hover_try_on_and_never_saves_accidentally() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, HeadGroup(3)); // 主题帽饰：巫师帽、海盗帽等
        let baseline_settings = ui.settings.outfits.clone();
        let before_pixels = ui.frame(0.6).2.data().to_vec();

        let wiz_idx = ui.wardrobe.items().iter().position(|g| g.id == "wizard-hat").unwrap();
        let wiz_rect = ui
            .canvas
            .hits
            .iter()
            .rev()
            .find(|(_, a)| *a == Wear(Slot::Head, Some(wiz_idx)))
            .map(|(r, _)| *r)
            .expect("wizard hat card visible");

        // 1. 悬停试穿：预览立即变样，但不修改 Settings、不向桌面发送 Edit
        assert_eq!(ui.input(wiz_rect.x + 54, wiz_rect.y + 64, false), None);
        assert!(ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, baseline_settings);
        let hover_pixels = ui.frame(0.6).2.data().to_vec();
        assert_ne!(before_pixels, hover_pixels, "悬停服饰卡片时左侧预览应立即试穿");

        // 2. 移开鼠标：立刻恢复原装
        assert_eq!(ui.input(680, 110, false), None);
        assert!(!ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, baseline_settings);

        // 3. 悬停途中切页：清除试穿且绝不误保存
        assert_eq!(ui.input(wiz_rect.x + 54, wiz_rect.y + 64, false), None);
        assert!(ui.preview.has_hover_outfit());
        press(&mut ui, Page(PAGE_CHARACTERS));
        assert!(!ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, baseline_settings);

        // 4. 悬停途中 leave / blur / 关闭窗口：均绝不误保存
        press(&mut ui, Page(PAGE_WARDROBE));
        press(&mut ui, HeadGroup(3));
        assert_eq!(ui.input(wiz_rect.x + 54, wiz_rect.y + 64, false), None);
        assert!(ui.preview.has_hover_outfit());
        ui.leave();
        assert!(!ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, baseline_settings);

        assert_eq!(ui.input(wiz_rect.x + 54, wiz_rect.y + 64, false), None);
        assert!(ui.preview.has_hover_outfit());
        assert_eq!(ui.blur(), None);
        assert!(!ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, baseline_settings);

        // 5. 点击才真正换上并保存
        let edit = ui.input(wiz_rect.x + 54, wiz_rect.y + 64, true);
        ui.release();
        assert!(matches!(edit, Some((Wear(Slot::Head, Some(i)), _, _)) if i == wiz_idx));
        assert_ne!(ui.settings.outfits, baseline_settings);
        assert!(!ui.preview.has_hover_outfit());

        // 6. 悬停套装期间直接丢弃窗口（模拟关闭）：Settings 保持已保存状态，不被悬停覆盖
        press(&mut ui, Tab(wardrobe::SETS_TAB));
        let after_wiz = ui.settings.outfits.clone();
        let set_rect = ui
            .canvas
            .hits
            .iter()
            .rev()
            .find(|(_, a)| matches!(a, LoadSet(_)))
            .map(|(r, _)| *r)
            .expect("theme set card visible");
        assert_eq!(ui.input(set_rect.x + 50, set_rect.y + 40, false), None);
        assert!(ui.preview.has_hover_outfit());
        assert_eq!(ui.settings.outfits, after_wiz);
        drop(ui);
    }

    #[test]
    fn interactive_preview_drag_orbit_click_reset_and_close_mid_drag() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        let baseline = ui.settings.clone();
        ui.frame(0.0);

        // 1. 按住拖动预览旋转 360°：平滑转身且不影响桌面（不产生 Edit）
        let h0 = ui.preview.follower.state.heading;
        assert_eq!(ui.input(120, 320, true), None);
        assert!(ui.preview.is_dragging());
        for step in 1..=12 {
            assert_eq!(ui.input(120 + step * 12, 320, false), None);
            ui.frame(step as f32 * 0.033);
        }
        let h_turned = ui.preview.follower.state.heading;
        assert!((h_turned - h0).abs() > 1.0, "拖拽预览应明显转身：{h0} -> {h_turned}");
        assert_eq!(ui.settings.selected, baseline.selected);
        assert_eq!(ui.settings.outfits, baseline.outfits);

        // 2. 拖动途中直接关闭窗口（blur / leave / drop）：无 panic、无误保存
        assert_eq!(ui.blur(), None);
        ui.leave();
        assert!(!ui.preview.is_dragging());
        drop(ui);

        // 3. 新窗口内短按点击触发开心反应，点「回到正面」平滑复位，且均不向桌面发 Edit
        let Some(mut ui) = studio(100, "marmalade") else { return };
        ui.frame(0.0);
        assert_eq!(ui.input(168, 340, true), None);
        ui.release();
        ui.frame(0.05);
        assert_eq!(ui.preview.follower.state.act, cat_core::Act::Purr);

        // 喂食、毛线球、放大与回到正面全部只在预览内生效
        for act in [
            Preview(PreviewAction::Feed),
            Preview(PreviewAction::Yarn),
            Preview(PreviewAction::Zoom),
            Preview(PreviewAction::ZoomLevel(2)),
            Preview(PreviewAction::Reset),
            Preview(PreviewAction::CloseZoom),
        ] {
            let r = ui.canvas.hits.iter().rev().find(|(_, a)| *a == act).map(|(r, _)| *r);
            if let Some(r) = r {
                assert_eq!(ui.input(r.x + r.w / 2, r.y + r.h / 2, true), None);
                ui.release();
                ui.frame(0.12);
            }
        }
        assert_eq!(ui.take_edit(), None);
        assert!(!ui.preview_zoomed());
    }

    #[test]
    fn orbit_updates_angle_and_stage_without_repainting_settings() {
        let _alone = alone();
        let Some(mut ui) = studio(150, "marmalade") else { return };
        let fast = std::time::Duration::from_secs_f64(1. / 60.);
        for zoom in [false, true] {
            ui.preview.set_zoomed(zoom);
            ui.frame(1.);
            if zoom {
                assert_eq!(ui.frame_interval(), fast);
            }
            ui.input(120, 320, true);
            ui.input(136, 320, false);
            ui.frame(1.02);
            assert_eq!(ui.frame_interval(), fast);
            let mut last = None;
            for x in [160, 190, 220] {
                ui.input(x, 320, false);
                let (_, y, buf) = ui.frame(1. + x as f32 / 1000.);
                assert_eq!(y, if zoom { 132 } else { 153 });
                assert!(buf.width() * buf.height() <= if zoom { 1249 * 667 } else { 433 * 508 });
                let label = &buf.data()[..buf.width() as usize * 58 * 4];
                assert_ne!(last.as_deref(), Some(label));
                last = Some(label.to_vec());
            }
            ui.release();
            assert_eq!(ui.frame(1.25).2.width(), 1440);
        }
    }

    #[test]
    fn steady_preview_only_updates_the_stage() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        for (zoomed, start, budget) in [(false, 0., 288 * 298), (true, 1., 833 * 405)] {
            ui.preview.set_zoomed(zoomed);
            ui.frame_patches(start);
            for i in 1..=4 {
                let patches = ui.frame_patches(start + i as f32 / 30.);
                let stage = patches.main.2;
                assert!(stage.width() * stage.height() <= budget);
                assert!(patches.extra.is_none());
            }
        }
    }

    #[test]
    fn interactive_preview_bounds_keep_pet_and_cloak_inside_stage_at_all_zooms() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        let w = Wardrobe::builtin();
        let mut heavy = Outfit::default();
        heavy.wear_slot(Slot::Head, Some(Worn::new("wizard-hat")), w);
        heavy.wear_slot(Slot::Back, Some(Worn::new("grand-cloak")), w);

        for cid in ["marmalade", "bunny", "corgi", "duck", "sleepy-duck"] {
            let idx = ui.all.iter().position(|c| c.id == cid).unwrap();
            ui.settings.selected = cid.into();
            ui.settings.outfits.insert(cid.into(), heavy.to_json());
            ui.dirty = true;
            ui.frame(0.0);

            // 检查标准舞台与放大舞台 1× / 1.5× / 2×：左右追光标、抛球、跳跃全部不越界
            for &(zoomed, z_idx) in &[(false, 1u8), (true, 0), (true, 1), (true, 2)] {
                ui.preview.set_zoomed(zoomed);
                ui.preview.set_zoom_index(z_idx);
                let layout = ui.preview.layout();
                let st = layout.stage;
                let s = layout.pet_scale;
                let ext = ui.preview.extents();
                let stage_w = st[2];
                let stage_h = st[3];
                assert!(
                    (ext.left + ext.right) * s <= stage_w,
                    "{cid} zoomed={zoomed} z={z_idx}: width {} > stage_w {stage_w}",
                    (ext.left + ext.right) * s
                );
                assert!(
                    (ext.jump_top + ext.bottom) * s <= stage_h,
                    "{cid} zoomed={zoomed} z={z_idx}: jump height {} > stage_h {stage_h}",
                    (ext.jump_top + ext.bottom) * s
                );
                assert!(layout.walk.left >= f64::from(st[0]) && layout.walk.right <= f64::from(st[0] + st[2]));
                assert!(layout.walk.top >= f64::from(st[1]) && layout.walk.bottom <= f64::from(st[1] + st[3]));

                // 模拟鼠标移到最右侧与最左侧，推进 15 帧并检查实际位置不越过安全区
                for &(tx, ty) in &[(st[0] + st[2] - 2.0, st[1] + st[3] - 40.0), (st[0] + 2.0, st[1] + st[3] - 40.0)] {
                    ui.input(tx as i32, ty as i32, false);
                    for k in 1..=15 {
                        ui.frame(k as f32 * 0.033);
                    }
                    let px = ui.preview.follower.pos.x;
                    let py = -ui.preview.follower.pos.y;
                    assert!(
                        px >= layout.walk.left - 0.5 && px <= layout.walk.right + 0.5,
                        "{cid} zoomed={zoomed} z={z_idx} px={px:.1} outside [{:.1}, {:.1}]",
                        layout.walk.left,
                        layout.walk.right
                    );
                    assert!(
                        py >= layout.walk.top - 0.5 && py <= layout.walk.bottom + 0.5,
                        "{cid} zoomed={zoomed} z={z_idx} py={py:.1} outside [{:.1}, {:.1}]",
                        layout.walk.top,
                        layout.walk.bottom
                    );
                }
            }
            ui.preview.set_zoomed(false);
            let _ = idx;
        }
    }

    #[test]
    fn interactive_preview_rapid_switching_and_async_extras_never_blank() {
        let _alone = alone();
        let mut gpu = match cat_render::Offscreen::new() {
            Ok(g) => g,
            Err(_) => return,
        };
        gpu.set_sync_extras(false);
        let mut s = Settings::default();
        s.selected = "marmalade".into();
        let mut ui = match Studio::new(s, 1.0, gpu) {
            Ok(u) => u,
            Err(e) if e.contains("字体") => return,
            Err(e) => panic!("{e}"),
        };
        ui.frame(0.0);
        // 无互动时状态冷静且保持原 33ms 刷新间隔
        assert!(!ui.is_interacting());
        assert_eq!(ui.frame_interval(), std::time::Duration::from_millis(33));

        // 1. 首次穿扩展服饰（大披风）时，即使扩展着色器尚未就绪，预览也不能空白或卡死
        let cloak_idx = ui.wardrobe.items().iter().position(|g| g.id == "grand-cloak").unwrap();
        let mut cloak_o = Outfit::default();
        cloak_o.wear_slot(Slot::Back, Some(Worn::new("grand-cloak")), &ui.wardrobe);
        ui.preview.set_hover_outfit(Some(("大披风".into(), cloak_o)), &ui.wardrobe);
        let patch = ui.window_patches(0.1).main.2;
        // 舞台内不能退化成单一纯色空白（必须包含角色不同颜色的像素）
        let first_px = &patch.data()[..4];
        let varied = patch.data().chunks_exact(4).filter(|p| *p != first_px).count();
        assert!(varied > 800, "首次穿扩展服饰时预览不应空白（varied={varied}）");
        ui.preview.clear_hover_outfit(&ui.wardrobe);

        // 2. 连续快速切换角色、服装、动作与预览操作压力测试（不依赖圣诞猫）
        let chars: Vec<usize> = ui
            .all
            .iter()
            .enumerate()
            .filter(|(_, c)| c.id != "santa")
            .take(8)
            .map(|(i, _)| i)
            .collect();
        let mut t = 0.2f32;
        for round in 0..24 {
            let cid = chars[round % chars.len()];
            ui.apply(Pick(cid), 0.0);
            if round % 2 == 0 {
                ui.apply(Wear(Slot::Back, Some(cloak_idx)), 0.0);
            } else {
                ui.apply(Random, 0.0);
            }
            let mv = ui.moves.items()[round % ui.moves.items().len()].clone();
            ui.preview.set_action_sync(Some(mv));
            t += 0.033;
            let _ = ui.window_patches(t);
            ui.preview.set_action_sync(None);
            ui.preview.trigger(PreviewAction::Feed, 100, 520);
            t += 0.033;
            let _ = ui.window_patches(t);
            ui.preview.trigger(PreviewAction::Yarn, 220, 520);
            t += 0.033;
            let _ = ui.window_patches(t);
            ui.preview.trigger(PreviewAction::Reset, 220, 570);
        }
        // 确认动作页点卡片同步左侧大预览
        press(&mut ui, Page(PAGE_ACTIONS));
        let hop_idx = ui.moves.items().iter().position(|m| m.id() == "hop").unwrap();
        press(&mut ui, SelectIdleMove(hop_idx));
        t += 0.033;
        let _ = ui.window_patches(t);
        assert!(ui.is_interacting(), "动作页播放卡片时左侧预览应同步互动");
    }

    #[test]
    fn content_pack_moves_hot_reload_toggle_try_and_remove() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        use cat_update::content::Catalog;

        let pack_look_json = r#"{
          "schema_version": 1,
          "id": "pack-look",
          "name": "左右张望",
          "name_en": "Look Around",
          "group": "calm",
          "duration": 2.2,
          "weight": 1.5,
          "after_fall": true,
          "preview_at": 0.65,
          "signals": {
            "look": {
              "type": "keys",
              "points": [
                { "t": 0.0, "v": 0.0, "ease": "smooth" },
                { "t": 0.45, "v": 1.0, "ease": "hold" },
                { "t": 0.85, "v": 1.0, "ease": "smooth" },
                { "t": 1.35, "v": -1.0, "ease": "hold" },
                { "t": 1.75, "v": -1.0, "ease": "smooth" },
                { "t": 2.2, "v": 0.0 }
              ]
            }
          },
          "quadruped": [
            { "target": "head_yaw", "signal": "look", "scale": 0.52 },
            { "target": "head_roll", "signal": "look", "scale": 0.14 }
          ],
          "biped": [
            { "target": "head_yaw", "signal": "look", "scale": 0.52 }
          ],
          "picture": [
            { "target": "rotation", "signal": "look", "scale": 0.16 }
          ]
        }"#;
        let pack_look = cat_core::IdleMove::parse("pack-look.json", pack_look_json.as_bytes()).unwrap();
        let mut moves_v1 = cat_core::MoveLibrary::builtin().clone();
        moves_v1.overlay(pack_look, true);
        let pack_idx = moves_v1.items().iter().position(|m| m.id() == "pack-look").unwrap();

        let catalog_v1 = Catalog {
            version: cat_update::Version(1, 0, 0),
            moves: moves_v1,
            ..Catalog::builtin()
        };

        press(&mut ui, Page(PAGE_ACTIONS));
        ui.set_catalog(&catalog_v1);
        ui.frame(0.6);

        // 新动作立即出现在动作页，并验证桌面端到端测试使用的精确点击坐标 (501, 532) 开关与 (485, 564) 试一下
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == ToggleIdleMove(pack_idx)));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == TryIdleMove(pack_idx)));
        ui.input(501, 532, true);
        ui.release();
        ui.frame(0.6);
        assert!(!ui.settings.idle_move_enabled("pack-look"), "(501, 532) 应命中 pack-look 开关");
        ui.input(501, 532, true);
        ui.release();
        ui.frame(0.6);
        assert!(ui.settings.idle_move_enabled("pack-look"));

        let emitted = ui.input(485, 564, true);
        ui.release();
        assert!(matches!(emitted, Some((TryIdleMove(idx), ..)) if idx == pack_idx), "(485, 564) 应命中试一下");
        ui.frame(0.6);
        let playing = ui.frame_patches(1.1);
        assert!(playing.extra.is_some(), "新动作播放中应渲染卡片局部预览");
        assert_eq!(
            ui.preview.status_badge(),
            preview::StatusBadge::ActionSync("左右张望".into()),
            "内容包热更新新增小动作在「试一下」时应同步到左侧实时预览"
        );
        assert_eq!(
            ui.preview.follower.state.idle_move.as_ref().map(cat_core::IdleMove::id),
            Some("pack-look"),
            "左侧实时预览的 Follower 应正在播放热更新小动作"
        );

        // 点击新动作卡片选中循环播放，左侧大预览同样同步播放
        press(&mut ui, SelectIdleMove(pack_idx));
        ui.frame_patches(1.15);
        assert_eq!(ui.preview.status_badge(), preview::StatusBadge::ActionSync("左右张望".into()));
        assert!(ui.is_interacting());

        // 正在播放新动作时，内容包移除该动作：界面不崩溃，左侧预览与卡片自动回到静止并保留其他设置
        press(&mut ui, ToggleIdleMove(pack_idx));
        assert!(!ui.settings.idle_move_enabled("pack-look"));
        let catalog_v2 = Catalog {
            version: cat_update::Version(2, 0, 0),
            ..Catalog::builtin()
        };
        ui.set_catalog(&catalog_v2);
        let after = ui.frame_patches(1.3);
        assert!(after.extra.is_none());
        assert_eq!(ui.move_play, None);
        assert_eq!(ui.preview.status_badge(), preview::StatusBadge::Live);
        assert!(!ui.settings.idle_move_enabled("pack-look"), "已保存的开关 id 应保留");
    }

    #[test]
    fn content_pack_sets_toys_and_footprints_hot_reload_and_verify_desktop_coords() {
        let _alone = alone();
        let Some(mut ui) = studio(100, "marmalade") else { return };
        use cat_update::content::Catalog;

        let mut pack_hat = Wardrobe::builtin().get("santa-hat").unwrap().clone();
        pack_hat.id = "pack-hat".into();
        let mut wardrobe_v1 = Wardrobe::builtin().clone();
        wardrobe_v1.overlay(pack_hat, true);

        let pack_set = cat_core::OutfitSet::parse(
            "pack-set.json",
            r#"{"schema_version":1,"id":"pack-set","name":"星光装","outfit":{"head":{"item":"pack-hat"},"back":{"item":"cape","colors":["3E8EDE"]}}}"#.as_bytes(),
        )
        .unwrap();
        let missing_set = cat_core::OutfitSet::parse(
            "missing-set.json",
            r#"{"schema_version":1,"id":"missing-set","name":"缺件套装","outfit":{"head":{"item":"no-such-hat"}}}"#.as_bytes(),
        )
        .unwrap();
        let mut sets_v1 = cat_core::SetLibrary::builtin().clone();
        sets_v1.overlay(pack_set, true);
        sets_v1.overlay(missing_set, true);

        let pack_look = cat_core::IdleMove::parse(
            "pack-look.json",
            include_str!("../../../core/moves/01-sway.json").replace("\"sway\"", "\"pack-look\"").as_bytes(),
        )
        .unwrap();
        let mut moves_v1 = cat_core::MoveLibrary::builtin().clone();
        moves_v1.overlay(pack_look, true);

        let pack_bell = cat_core::ToySpec::parse(
            "pack-bell.json",
            r#"{"schema_version":1,"id":"pack-bell","name":"小铃铛","behavior":"bat","parts":[{"type":"oval","center":[0,0],"radii":[8,8],"halo":true,"fill":"F2C53D","outline":true}]}"#.as_bytes(),
        )
        .unwrap();
        let mut toys_v1 = cat_core::ToyLibrary::builtin().clone();
        toys_v1.overlay(pack_bell, true);

        let pack_sand = cat_core::FootprintItem::parse(
            "surface-pack-sand.json",
            r#"{"schema_version":1,"kind":"surface","id":"pack-sand","name":"沙地","default_seconds":9,"dry_steps":1,"layers":[{"scale":1.12,"dy":0.0,"color":"B8925A","alpha":210},{"scale":0.92,"dy":-0.25,"color":"DEC08A","alpha":235}]}"#.as_bytes(),
        )
        .unwrap();
        let mut fp_v1 = cat_core::FootprintLibrary::builtin().clone();
        fp_v1.overlay(pack_sand, true);

        let v1 = Catalog {
            version: cat_update::Version(1, 0, 0),
            wardrobe: wardrobe_v1,
            sets: sets_v1,
            moves: moves_v1,
            toys: toys_v1,
            footprints: fp_v1,
            ..Catalog::builtin()
        };
        ui.set_catalog(&v1);

        // 1. 套装页：缺少衣服的 missing-set 不显示，完整 pack-set 在 (439, 545) 支持悬停试穿并可一键穿齐
        assert_eq!(ui.sets.available(&ui.wardrobe).len(), 7);
        press(&mut ui, Page(PAGE_WARDROBE));
        ui.input(856, 218, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.slot, wardrobe::SETS_TAB);
        // 悬停内容包新套装：左侧预览试穿，不误保存
        assert_eq!(ui.input(439, 545, false), None);
        assert!(ui.preview.has_hover_outfit());
        assert_eq!(ui.preview.status_badge(), preview::StatusBadge::HoverTryOn("星光装".into()));
        assert_eq!(current(&ui).get(Slot::Head), None);
        // 点击才真正穿齐并保存
        ui.input(439, 545, true);
        ui.release();
        ui.frame(0.6);
        assert!(!ui.preview.has_hover_outfit());
        let worn = current(&ui);
        assert_eq!(worn.get(Slot::Head).map(|w| w.item.as_str()), Some("pack-hat"));
        assert_eq!(worn.get(Slot::Back).map(|w| w.item.as_str()), Some("cape"));

        // 2. 动作页底部：滚到底后 (400, 578) 命中新玩具 pack-bell
        press(&mut ui, Page(PAGE_ACTIONS));
        ui.wheel(20);
        ui.frame(0.6);
        ui.input(400, 578, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.settings.toy, Plaything::Custom("pack-bell".into()));

        // 3. 设置页脚印一行：滚 3 行后 (802, 517) 命中新地面 pack-sand，且保留时间默认 9 秒
        press(&mut ui, Page(PAGE_SETTINGS));
        ui.wheel(3);
        ui.frame(0.6);
        ui.input(802, 517, true);
        ui.release();
        ui.frame(0.6);
        assert_eq!(ui.settings.track, cat_settings::Track::Custom("pack-sand".into()));
        assert!(ui.canvas.hits.iter().any(|(_, a)| *a == Slide(TrackTime)));
        assert_eq!(
            input::numeric_spec(TrackTime).unwrap().read_with(&ui.settings, &ui.footprints),
            9.0
        );

        // 4. 内容包移除上述全部扩展项后热更新：界面不崩溃、保留存档、缺失地面自动禁用保留时间滑动条
        let v2 = Catalog { version: cat_update::Version(2, 0, 0), ..Catalog::builtin() };
        ui.set_catalog(&v2);
        ui.frame(0.6);
        assert!(!ui.canvas.hits.iter().any(|(_, a)| *a == Slide(TrackTime)));
        assert_eq!(ui.settings.toy, Plaything::Custom("pack-bell".into()));
        assert_eq!(ui.settings.track, cat_settings::Track::Custom("pack-sand".into()));
        press(&mut ui, Page(PAGE_WARDROBE));
        ui.frame(0.6);
        press(&mut ui, Page(PAGE_ACTIONS));
        ui.frame(0.6);
    }

    /// 回归测试：设置窗口连续滚动（触控板含惯性 + 普通鼠标滚轮）时，左侧预览不抽动、不移位、不被覆盖且不触发整窗重画。
    ///
    /// 在旧代码上会在以下全部维度失败：
    /// 1. `next_draw = (next_draw + interval).max(now)` 导致惯性减速后预览停顿高达 583ms；
    /// 2. 动作页单 `patch_layer` 被右侧动作卡片覆盖导致左侧预览回退旧帧；
    /// 3. `fit_logical_size` 非精确 3:2 导致 `base_layer` 与局部层交替产生 0.222px 竖向跳动；
    /// 4. 每次滚动触发整窗重画且触底惯性继续空转。
    #[test]
    fn scroll_keeps_preview_steady_and_isolated_across_all_pages() {
        use host_plan::{fit_logical_size, FrameScheduler, LayerSlot, PatchDesc, ScrollBatch, ScrollController, ScrollPhase, ScrollSample};
        use std::time::Duration;

        let _alone = alone();
        let Ok(gpu) = cat_render::Offscreen::new().or_else(|_| cat_render::Offscreen::software()) else {
            return;
        };

        let backing = 2.0f64;
        let size_pt = fit_logical_size(1280.0, 651.0);
        let render_scale = ((size_pt.0 * backing) / 960.0) as f32;
        let mut ui = Studio::new(Settings::default(), render_scale, gpu).unwrap();
        // 消耗首帧与 REPLAY_DELAY，进入稳态
        for k in 0..12 {
            let _ = ui.window_patches(k as f32 * 0.03);
        }

        // 1. 验证四页的 paint_scroll_only 与完整 paint 逐像素一致（顶部导航栏与左侧预览壳零污染）
        for page in [PAGE_CHARACTERS, PAGE_WARDROBE, PAGE_ACTIONS, PAGE_SETTINGS] {
            ui.jump_to(page);
            let _ = ui.window_patches(1.0);
            let moved = if page == PAGE_SETTINGS { ui.scroll_steps(2) } else { ui.scroll_pixels(96) };
            assert!(moved, "page {page} 应支持向下滚动");
            assert!(ui.scroll_only && !ui.dirty, "page {page} 正常滚动只应标记 scroll_only 而非整窗 dirty");
            let patches = ui.window_patches(1.05);
            assert!(patches.main.0 > 0 && patches.main.0 < 320, "page {page} main 应为左侧预览局部块");
            assert!(patches.extra.is_some(), "page {page} extra 应为右侧滚动内容局部块");
            let fast_base = ui.canvas.base_mut().data().to_vec();

            // 同状态下执行一次完整 paint，比对整窗 base 像素必须逐字节一致
            ui.dirty = true;
            let _ = ui.window_patches(1.08);
            assert_eq!(fast_base, ui.canvas.base_mut().data(), "page {page} 局部滚动重画与整窗重画像素不一致");
        }

        // 2. 验证连续触控板 + 惯性滚动与鼠标滚轮在四页上的帧节拍、图层隔离、零移位与边界剪枝
        let trackpad_deltas: Vec<f64> = (0..90)
            .map(|t| {
                if (5..35).contains(&t) {
                    -28.0
                } else if (35..65).contains(&t) {
                    -28.0 * (0.90f64).powf((t - 35) as f64)
                } else {
                    0.0
                }
            })
            .collect();
        let mouse_deltas: Vec<f64> = (0..90)
            .map(|t| if (5..65).contains(&t) && (t - 5) % 4 == 0 { -1.0 } else { 0.0 })
            .collect();

        for (precise, deltas) in [(true, &trackpad_deltas), (false, &mouse_deltas)] {
            for page in [PAGE_CHARACTERS, PAGE_WARDROBE, PAGE_ACTIONS, PAGE_SETTINGS] {
                ui.jump_to(page);
                let _ = ui.window_patches(2.0);
                if page == PAGE_ACTIONS {
                    let _ = ui.input(420, 240, false);
                    let _ = ui.window_patches(2.05);
                }
                let mut sched = FrameScheduler::new();
                let mut ctrl = ScrollController::new();
                let mut preview_times_ms = Vec::new();
                let mut stage_ys = Vec::new();
                let mut full_frames = 0usize;

                for (tick, &raw_dy) in deltas.iter().enumerate() {
                    let now = Duration::from_secs_f64(tick as f64 / 60.0);
                    let mut batch = ScrollBatch::default();
                    if raw_dy != 0.0 {
                        let (phase, momentum) = if !precise {
                            (ScrollPhase::None, ScrollPhase::None)
                        } else if tick == 5 {
                            (ScrollPhase::Began, ScrollPhase::None)
                        } else if tick < 35 {
                            (ScrollPhase::Changed, ScrollPhase::None)
                        } else {
                            (ScrollPhase::None, ScrollPhase::Changed)
                        };
                        ctrl.push(
                            ScrollSample { delta_y: raw_dy, precise, phase, momentum },
                            ui.is_pixel_scroll_page(),
                            size_pt.1,
                            now,
                            &mut batch,
                        );
                    }
                    let mut dirty = false;
                    if batch.pixels != 0 && ui.scroll_pixels(batch.pixels) {
                        dirty = true;
                    }
                    if batch.steps != 0 && ui.scroll_steps(batch.steps) {
                        dirty = true;
                    }
                    if !sched.should_draw(now, dirty, ui.is_interacting(), ui.frame_interval()) {
                        continue;
                    }
                    let patches = ui.window_patches(3.0 + now.as_secs_f32());
                    let descs: Vec<PatchDesc> =
                        patches.iter().map(|(x, y, f)| PatchDesc { x, y, w: f.width(), h: f.height() }).collect();
                    let plan = host_plan::plan_commit(&descs, size_pt, backing);
                    let has_base = plan.updates.iter().any(|u| u.slot == LayerSlot::Base);
                    if has_base {
                        full_frames += 1;
                    }
                    let stage_upd = plan.updates.iter().find(|u| u.slot == LayerSlot::Stage);
                    assert!(
                        stage_upd.is_some() && !plan.hide_stage,
                        "page {page} precise={precise} tick={tick} 左侧预览必须每帧独立提交且不可被覆盖"
                    );
                    preview_times_ms.push(now.as_secs_f64() * 1000.0);
                    stage_ys.push(stage_upd.unwrap().rect.y * backing);
                }

                let max_gap = preview_times_ms.windows(2).map(|w| w[1] - w[0]).fold(0.0f64, f64::max);
                let pos_min = stage_ys.iter().copied().fold(f64::INFINITY, f64::min);
                let pos_max = stage_ys.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                assert_eq!(full_frames, 0, "page {page} precise={precise} 滚动期间不得退化为整窗重画");
                assert!(max_gap <= 35.0, "page {page} precise={precise} 预览帧间隔异常：{max_gap:.1}ms");
                assert!(
                    (pos_max - pos_min) < 1e-6,
                    "page {page} precise={precise} 左侧预览位置发生漂移：{:.4}px",
                    pos_max - pos_min
                );

                // 3. 验证触底继续收到惯性事件时零重绘（边界剪枝）
                let extra_bottom = if page == PAGE_SETTINGS { ui.scroll_steps(50) } else { ui.scroll_pixels(5000) };
                if extra_bottom {
                    let _ = ui.window_patches(6.0);
                }
                let boundary_noop = if page == PAGE_SETTINGS { ui.scroll_steps(1) } else { ui.scroll_pixels(12) };
                assert!(!boundary_noop, "page {page} 滚到底后继续收到惯性不应再触发重画");
            }
        }
    }

    #[test]
    #[ignore = "滚动性能基准测量（约 20–40 秒，与修改前基线同口径对比）"]
    fn bench_studio_scroll() {
        use host_plan::{fit_logical_size, FrameScheduler, LayerSlot, PatchDesc, ScrollBatch, ScrollController, ScrollPhase, ScrollSample};
        use std::time::Duration;

        let gpu = cat_render::Offscreen::new().or_else(|_| cat_render::Offscreen::software()).unwrap();
        let backing = 2.0f64;
        let size_pt = fit_logical_size(1280.0, 651.0);
        let render_scale = ((size_pt.0 * backing) / 960.0) as f32;
        let mut ui = Studio::new(Settings::default(), render_scale, gpu).unwrap();
        for k in 0..12 {
            let _ = ui.window_patches(k as f32 * 0.03);
        }
        for page in [PAGE_CHARACTERS, PAGE_WARDROBE, PAGE_ACTIONS, PAGE_SETTINGS] {
            ui.jump_to(page);
            let _ = ui.window_patches(0.5);
        }

        let pages = [
            (PAGE_CHARACTERS, "角色页"),
            (PAGE_WARDROBE, "换装页"),
            (PAGE_ACTIONS, "动作页"),
            (PAGE_SETTINGS, "设置页"),
        ];
        // 与修改前基线完全相同的 60Hz tick 序列（2.5 秒 = 150 ticks）
        let trackpad_deltas: Vec<f64> = (0..150)
            .map(|t| {
                if (10..60).contains(&t) {
                    -28.0
                } else if (60..105).contains(&t) {
                    -28.0 * (0.91f64).powf((t - 60) as f64)
                } else {
                    0.0
                }
            })
            .collect();
        let mouse_deltas: Vec<f64> = (0..150)
            .map(|t| if (10..110).contains(&t) && (t - 10) % 4 == 0 { -1.0 } else { 0.0 })
            .collect();

        for (mode, deltas, precise) in [
            ("trackpad+momentum", &trackpad_deltas, true),
            ("mouse_wheel", &mouse_deltas, false),
        ] {
            println!("=== AFTER [{mode}] size_pt=({:.0}x{:.0}) backing={backing}x ===", size_pt.0, size_pt.1);
            for (page, label) in pages {
                ui.jump_to(page);
                let _ = ui.window_patches(1.0);
                if page == PAGE_ACTIONS {
                    let _ = ui.input(420, 240, false);
                    let _ = ui.window_patches(1.1);
                }
                let mut sched = FrameScheduler::new();
                let mut ctrl = ScrollController::new();
                let mut preview_times_ms: Vec<f64> = Vec::new();
                let mut render_cost_ms: Vec<f64> = Vec::new();
                let mut preview_y_positions: Vec<f64> = Vec::new();
                let mut full_frames = 0usize;
                let mut stage_overwritten = 0usize;
                let mut total_upload_bytes = 0usize;

                for (tick, &raw_dy) in deltas.iter().enumerate() {
                    let now = Duration::from_secs_f64(tick as f64 / 60.0);
                    let mut batch = ScrollBatch::default();
                    if raw_dy != 0.0 {
                        let (phase, momentum) = if !precise {
                            (ScrollPhase::None, ScrollPhase::None)
                        } else if tick == 10 {
                            (ScrollPhase::Began, ScrollPhase::None)
                        } else if tick < 60 {
                            (ScrollPhase::Changed, ScrollPhase::None)
                        } else {
                            (ScrollPhase::None, ScrollPhase::Changed)
                        };
                        ctrl.push(
                            ScrollSample { delta_y: raw_dy, precise, phase, momentum },
                            ui.is_pixel_scroll_page(),
                            size_pt.1,
                            now,
                            &mut batch,
                        );
                    }
                    let mut dirty = false;
                    if batch.pixels != 0 && ui.scroll_pixels(batch.pixels) {
                        dirty = true;
                    }
                    if batch.steps != 0 && ui.scroll_steps(batch.steps) {
                        dirty = true;
                    }
                    if !sched.should_draw(now, dirty, ui.is_interacting(), ui.frame_interval()) {
                        continue;
                    }
                    let t0 = std::time::Instant::now();
                    let patches = ui.window_patches(2.0 + now.as_secs_f32());
                    let items: Vec<(i32, i32, &Pixmap)> = patches.iter().collect();
                    let descs: Vec<PatchDesc> =
                        items.iter().map(|&(x, y, f)| PatchDesc { x, y, w: f.width(), h: f.height() }).collect();
                    let plan = host_plan::plan_commit(&descs, size_pt, backing);
                    let mut upload_bytes = 0usize;
                    let mut stage_y = None;
                    for upd in &plan.updates {
                        let (_, _, frame) = items[upd.patch_index];
                        upload_bytes += frame.data().len();
                        match upd.slot {
                            LayerSlot::Base => {
                                full_frames += 1;
                                let y_stage_px = (142.0 * render_scale).round() as f64;
                                stage_y = Some((y_stage_px / f64::from(frame.height())) * size_pt.1 * backing);
                            }
                            LayerSlot::Stage => {
                                stage_y = Some(upd.rect.y * backing);
                            }
                            LayerSlot::Right | LayerSlot::Move => {}
                        }
                    }
                    if stage_y.is_none() {
                        stage_overwritten += 1;
                    } else {
                        preview_times_ms.push(now.as_secs_f64() * 1000.0);
                        preview_y_positions.push(stage_y.unwrap());
                    }
                    render_cost_ms.push(t0.elapsed().as_secs_f64() * 1000.0);
                    total_upload_bytes += upload_bytes;
                }

                let mut intervals: Vec<f64> = preview_times_ms.windows(2).map(|w| w[1] - w[0]).collect();
                intervals.sort_by(|a, b| a.total_cmp(b));
                let p50 = intervals.get(intervals.len() / 2).copied().unwrap_or(0.0);
                let p99 = intervals
                    .get(((intervals.len() as f64) * 0.99).min((intervals.len().saturating_sub(1)) as f64) as usize)
                    .copied()
                    .unwrap_or(0.0);
                let max_iv = intervals.last().copied().unwrap_or(0.0);
                let avg_render = render_cost_ms.iter().sum::<f64>() / render_cost_ms.len().max(1) as f64;
                let max_render = render_cost_ms.iter().copied().fold(0.0f64, f64::max);
                let pos_min = preview_y_positions.iter().copied().fold(f64::INFINITY, f64::min);
                let pos_max = preview_y_positions.iter().copied().fold(f64::NEG_INFINITY, f64::max);
                let pos_drift = if preview_y_positions.is_empty() { 0.0 } else { pos_max - pos_min };
                println!(
                    "  {label}: preview_frames={} p50={p50:.1}ms p99={p99:.1}ms max={max_iv:.1}ms | render_avg={avg_render:.2}ms render_max={max_render:.2}ms | full_frames={full_frames} overwritten={stage_overwritten} pos_drift={pos_drift:.3}px upload={:.1}MB",
                    preview_times_ms.len(),
                    total_upload_bytes as f64 / (1024.0 * 1024.0)
                );
            }
        }
    }
}
