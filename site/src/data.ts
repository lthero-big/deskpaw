import { GENERATED_COUNTS } from './pkg/catalog-counts';
import { RELEASE_TAG } from './release';

export type Lang = 'zh' | 'en';
export type StageSection = 'animals' | 'outfits' | 'actions';

export interface WornSpec {
  item: string;
  colors?: string[];
}

export type OutfitMap = Record<string, WornSpec>;
export type CoatMap = Record<string, string>;

export interface StageBeat {
  id: string;
  section: StageSection;
  /** Index within its section (01..07 / 01..05 / 01..05). */
  indexLabel: string;
  /** Built-in character ID from `crates/core/characters/`. */
  characterId: string;
  /** Real outfit map (undefined = character's own default outfit). */
  outfit?: OutfitMap;
  /** Real coat color overrides keyed by `ColorSlot.key`. */
  coat?: CoatMap;
  /** Optional smooth coat-color interpolation from previous beat's coat. */
  coatLerpFrom?: CoatMap;
  /** Showcase 3/4 facing angle in radians (-PI/2 is straight front). */
  heading: number;
  /** Signature idle move played while resting on this beat. */
  idleMove: '' | 'sway' | 'hop' | 'nod' | 'pounce' | 'spin' | 'loaf';
  /** Patrol walking loop across the stage with real paw prints (Actions Beat 1). */
  patrol?: boolean;
  /** Saturated poster field background color. */
  bg: string;
  /** High-contrast giant display headline color (WCAG AA+ on bg). */
  display: string;
  /** High-contrast body/label ink on bg (WCAG AA+ on bg). */
  ink: string;
  /** Muted secondary ink on bg (still WCAG AA >= 4.5:1). */
  inkSoft: string;
  /** Active pill / button fill and label colors. */
  pillBg: string;
  pillFg: string;
  /** Hard tactile shadow color for pill controls. */
  shadow: string;
  /** Whether background is dark (helps tune subtle borders). */
  darkBg: boolean;
  zh: {
    poster: string;
    name: string;
    chip1: string;
    chip2: string;
    blurb: string;
  };
  en: {
    poster: string;
    name: string;
    chip1: string;
    chip2: string;
    blurb: string;
  };
}

/**
 * Corgi's real built-in colors (`crates/core/characters/15-corgi.json`) and a
 * real custom Sakura Milk coat palette from DeskPaw's studio swatches.
 */
const CORGI_BASE_COAT: CoatMap = {
  fur: '#E0923A',
  fur2: '#FFF9F0',
};

const CORGI_CUSTOM_COAT: CoatMap = {
  fur: '#F4B8C8',
  fur2: '#FFF7F9',
};

/**
 * 16 continuous beats sharing ONE fixed stage across 3 seamless chapters:
 * - Beats 00..05: 6 curated distinct animals from `site/demo-manifest.json`
 * - Beats 06..10: 5 dress-up steps on Corgi (Hat -> +Glasses -> +Outfit -> +Shoes -> Coat Color)
 * - Beats 11..15: 5 action beats (Footprints Walk -> Sway -> Pounce -> Spin -> Loaf)
 * Every background/ink pair is verified >= 5.1:1 WCAG AA contrast.
 */
export const STAGE_BEATS: StageBeat[] = [
  // ─── CHAPTER 2: CURATED ANIMALS (0..5) ───────────────────────────────────
  {
    id: 'marmalade',
    section: 'animals',
    indexLabel: '01',
    characterId: 'marmalade',
    heading: -1.12,
    idleMove: 'sway',
    bg: '#3AA8FF',
    display: '#07203D',
    ink: '#07203D',
    inkSoft: '#0D2F57',
    pillBg: '#FFFFFF',
    pillFg: '#07203D',
    shadow: '#07203D',
    darkBg: false,
    zh: {
      poster: '橘猫',
      name: '橘猫',
      chip1: '猫 · 虎斑',
      chip2: '左右扭动',
      blurb: '圆润虎斑纹加一双圆眼，追光标、拍爪子、停下来揣手趴着都顺手。',
    },
    en: {
      poster: 'MARMALADE',
      name: 'Marmalade',
      chip1: 'Cat · Tabby',
      chip2: 'Gentle Sway',
      blurb: 'Classic striped tabby running live—chases, swats, and loafs on cue.',
    },
  },
  {
    id: 'bunny',
    section: 'animals',
    indexLabel: '02',
    characterId: 'bunny',
    heading: -2.02,
    idleMove: 'hop',
    bg: '#FF6B4A',
    display: '#2B0C05',
    ink: '#2B0C05',
    inkSoft: '#4A170B',
    pillBg: '#FFFFFF',
    pillFg: '#2B0C05',
    shadow: '#2B0C05',
    darkBg: false,
    zh: {
      poster: '小兔',
      name: '小兔',
      chip1: '兔 · 长耳毛球尾',
      chip2: '开心蹦跳',
      blurb: '长耳朵和圆绒尾巴，在屏幕边缘蹦跳起来格外轻快。',
    },
    en: {
      poster: 'BUNNY',
      name: 'Bunny',
      chip1: 'Rabbit · Long Ears',
      chip2: 'Happy Hop',
      blurb: 'Tall ears and a round puff tail that bounce along every scroll and sprint.',
    },
  },
  {
    id: 'fox',
    section: 'animals',
    indexLabel: '03',
    characterId: 'fox',
    heading: -1.08,
    idleMove: 'pounce',
    bg: '#18A974',
    display: '#042A1B',
    ink: '#042A1B',
    inkSoft: '#093D28',
    pillBg: '#FFFFFF',
    pillFg: '#042A1B',
    shadow: '#042A1B',
    darkBg: false,
    zh: {
      poster: '狐狸',
      name: '狐狸',
      chip1: '狐 · 蓬松大尾',
      chip2: '扭屁股再扑',
      blurb: '尖耳白腹配一条蓬松长尾巴，压低身子扭屁股再扑过去。',
    },
    en: {
      poster: 'FOX',
      name: 'Fox',
      chip1: 'Fox · Fluffy Tail',
      chip2: 'Wiggle Pounce',
      blurb: 'Pointed ears and a sweeping tail, coiled low for a playful pounce.',
    },
  },
  {
    id: 'shiba',
    section: 'animals',
    indexLabel: '04',
    characterId: 'shiba',
    heading: -2.02,
    idleMove: 'nod',
    bg: '#F4D03F',
    display: '#161B24',
    ink: '#161B24',
    inkSoft: '#2E3645',
    pillBg: '#161B24',
    pillFg: '#FFFBE6',
    shadow: '#090C12',
    darkBg: false,
    zh: {
      poster: '柴犬',
      name: '柴犬',
      chip1: '狗 · 豆眉卷尾',
      chip2: '跟节奏点头',
      blurb: '赤柴圆脸配标志性白豆眉与卷尾，精力充沛，追起光标来格外神气。',
    },
    en: {
      poster: 'SHIBA',
      name: 'Shiba Inu',
      chip1: 'Dog · Curled Tail',
      chip2: 'Rhythm Nod',
      blurb: 'Warm ginger coat, bright brow dots, and a curled tail bobbing to the beat.',
    },
  },
  {
    id: 'duck',
    section: 'animals',
    indexLabel: '05',
    characterId: 'duck',
    heading: -1.10,
    idleMove: 'hop',
    bg: '#215AE3',
    display: '#DCEBFF',
    ink: '#F8FBFF',
    inkSoft: '#DDEAFF',
    pillBg: '#FFFFFF',
    pillFg: '#0D2259',
    shadow: '#08173D',
    darkBg: true,
    zh: {
      poster: '柯尔鸭',
      name: '柯尔鸭',
      chip1: '鸭 · 双足小摇摆',
      chip2: '鸭蹼脚印',
      blurb: '圆嘟嘟的雪白羽毛配橙黄扁嘴，走过会印出小鸭蹼，同样支持换装和改毛色。',
    },
    en: {
      poster: 'CALL DUCK',
      name: 'Call Duck',
      chip1: 'Duck · Waddle',
      chip2: 'Webbed Prints',
      blurb: 'Plump white feathers and an orange bill—leaves webbed footprints and wears hats, outfits, and boots too.',
    },
  },
  {
    id: 'corgi',
    section: 'animals',
    indexLabel: '06',
    characterId: 'corgi',
    heading: -1.14,
    idleMove: 'sway',
    bg: '#9BE33D',
    display: '#102408',
    ink: '#102408',
    inkSoft: '#1E3E11',
    pillBg: '#102408',
    pillFg: '#F5FFE8',
    shadow: '#081404',
    darkBg: false,
    zh: {
      poster: '柯基',
      name: '柯基',
      chip1: '狗 · 短腿大耳',
      chip2: '准备换装',
      blurb: `短腿长身配一对大立耳，往下滑继续看它逐层换装；软件内共收录 ${GENERATED_COUNTS.characters} 只动物与 ${GENERATED_COUNTS.outfits} 件服饰。`,
    },
    en: {
      poster: 'CORGI',
      name: 'Corgi',
      chip1: 'Dog · Short Legs',
      chip2: 'Ready to Dress',
      blurb: `Long back, quick short legs, and big ears—keep scrolling to layer outfits; the Windows app includes ${GENERATED_COUNTS.characters} pets and ${GENERATED_COUNTS.outfits} garments.`,
    },
  },

  // ─── CHAPTER 3: DRESS-UP (6..10) — SEAMLESS ON CORGI ─────────────────────
  {
    id: 'dress-hat',
    section: 'outfits',
    indexLabel: '01',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
    },
    heading: -1.20,
    idleMove: 'nod',
    bg: '#FF9F1C',
    display: '#2B1400',
    ink: '#2B1400',
    inkSoft: '#4A2400',
    pillBg: '#FFFFFF',
    pillFg: '#2B1400',
    shadow: '#2B1400',
    darkBg: false,
    zh: {
      poster: '戴上帽子',
      name: '帽子',
      chip1: '头饰 · 贝雷帽',
      chip2: '随滑动叠穿',
      blurb: '先扣一顶正红贝雷帽。帽饰、动物头套与主题帽盔都能按部位自由叠搭，光标宠物同步戴上。',
    },
    en: {
      poster: 'ADD A HAT',
      name: 'Hat',
      chip1: 'Head · Beret',
      chip2: 'Layered on Scroll',
      blurb: 'Start with a crimson beret from the real wardrobe—caps, animal hoods, and theme hats all swap cleanly and sync to your cursor.',
    },
  },
  {
    id: 'dress-glasses',
    section: 'outfits',
    indexLabel: '02',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
    },
    heading: -1.88,
    idleMove: 'sway',
    bg: '#6C3CE9',
    display: '#F2ECFF',
    ink: '#FFFFFF',
    inkSoft: '#E3D7FF',
    pillBg: '#FFFFFF',
    pillFg: '#220E5A',
    shadow: '#1A0A47',
    darkBg: true,
    zh: {
      poster: '加上眼镜',
      name: '眼镜',
      chip1: '眼镜 · 爱心眼镜',
      chip2: '保留帽子',
      blurb: '接着架上粉色爱心眼镜。圆框、墨镜、海盗眼罩都能和帽子一起戴，互不顶掉。',
    },
    en: {
      poster: 'ADD GLASSES',
      name: 'Glasses',
      chip1: 'Eyes · Heart Glasses',
      chip2: 'Hat Stays On',
      blurb: 'Next, pink heart glasses go right on—round frames, shades, and eye patches stack cleanly without replacing your hat.',
    },
  },
  {
    id: 'dress-body',
    section: 'outfits',
    indexLabel: '03',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    heading: -1.04,
    idleMove: 'hop',
    bg: '#13A89A',
    display: '#032622',
    ink: '#032622',
    inkSoft: '#073B35',
    pillBg: '#FFFFFF',
    pillFg: '#032622',
    shadow: '#032622',
    darkBg: false,
    zh: {
      poster: '穿上衣服',
      name: '衣服',
      chip1: '衣服 · 条纹衫',
      chip2: '随动作贴合',
      blurb: '换上清爽的蓝白条纹衫，跑动和蹦跳时衣服跟着身形自然起伏，体验区里还能试穿巫师斗篷与背带裤。',
    },
    en: {
      poster: 'ADD OUTFIT',
      name: 'Outfit',
      chip1: 'Body · Striped Shirt',
      chip2: 'Moves Naturally',
      blurb: 'Slip on a crisp striped shirt that flexes naturally with every hop and sprint—try the wizard cloak and overalls in the playground too.',
    },
  },
  {
    id: 'dress-feet',
    section: 'outfits',
    indexLabel: '04',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
      feet: { item: 'rain-boots' },
    },
    heading: -1.96,
    idleMove: 'nod',
    bg: '#284BE0',
    display: '#E3ECFF',
    ink: '#FFFFFF',
    inkSoft: '#D5E2FF',
    pillBg: '#FFFFFF',
    pillFg: '#10226B',
    shadow: '#0B184F',
    darkBg: true,
    zh: {
      poster: '踩上鞋子',
      name: '鞋子',
      chip1: '鞋子 · 亮黄雨靴',
      chip2: '四爪同步穿戴',
      blurb: '四只小爪一起换上明黄雨靴。运动鞋、短靴、女仆小皮鞋都能直接点图穿脱，还能各自改色。',
    },
    en: {
      poster: 'ADD SHOES',
      name: 'Shoes',
      chip1: 'Feet · Rain Boots',
      chip2: 'All Four Paws',
      blurb: 'Slip bright yellow rain boots onto all four paws—sneakers, ankle boots, and Mary Janes are all mix-and-match and tintable.',
    },
  },
  {
    id: 'dress-coat',
    section: 'outfits',
    indexLabel: '05',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
      feet: { item: 'rain-boots' },
    },
    coat: CORGI_CUSTOM_COAT,
    coatLerpFrom: CORGI_BASE_COAT,
    heading: -1.16,
    idleMove: 'sway',
    bg: '#C82660',
    display: '#FFE4EE',
    ink: '#FFFFFF',
    inkSoft: '#FFD8E6',
    pillBg: '#FFFFFF',
    pillFg: '#4A0820',
    shadow: '#360617',
    darkBg: true,
    zh: {
      poster: '自定义毛色',
      name: '换毛色',
      chip1: '毛色 · 樱花奶白',
      chip2: '各部位分别调色',
      blurb: '衣服穿好还能直接改毛色：主毛色、浅色毛、脚爪、耳内与鼻子都能分别调成喜欢的颜色，往回滑立刻还原原版毛色。',
    },
    en: {
      poster: 'CUSTOM COAT',
      name: 'Coat Color',
      chip1: 'Coat · Sakura Milk',
      chip2: 'Tint Each Fur Area',
      blurb: 'Recolor main fur, markings, paws, inner ears, and nose individually—and scroll back anytime to return to the original coat.',
    },
  },

  // ─── CHAPTER 4: ACTIONS & FOOTPRINTS (11..15) ────────────────────────────
  {
    id: 'act-prints',
    section: 'actions',
    indexLabel: '01',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    coat: CORGI_CUSTOM_COAT,
    heading: -1.12,
    idleMove: '',
    patrol: true,
    bg: '#53C4FF',
    display: '#062138',
    ink: '#062138',
    inkSoft: '#0D3354',
    pillBg: '#FFFFFF',
    pillFg: '#062138',
    shadow: '#062138',
    darkBg: false,
    zh: {
      poster: '走过留脚印',
      name: '脚印漫步',
      chip1: '雪地 / 湿印 / 泥印',
      chip2: '踩到哪儿印在哪儿',
      blurb: '脱掉雨靴迈开脚步，小爪子每踩一步都会按动物脚型印下脚印——下方可切换雪地、湿印与泥印，光标宠物走动也会一起留痕。',
    },
    en: {
      poster: 'PAW PRINTS',
      name: 'Footprints',
      chip1: 'Snow · Wet · Mud',
      chip2: 'Stamps Every Step',
      blurb: 'Every step stamps species-matched footprints right where the paws land—switch snow, wet, or mud below as your cursor pet leaves tracks too.',
    },
  },
  {
    id: 'act-sway',
    section: 'actions',
    indexLabel: '02',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    coat: CORGI_CUSTOM_COAT,
    heading: -1.14,
    idleMove: 'sway',
    bg: '#6AE068',
    display: '#082908',
    ink: '#082908',
    inkSoft: '#134213',
    pillBg: '#082908',
    pillFg: '#F0FFF0',
    shadow: '#041A04',
    darkBg: false,
    zh: {
      poster: '左右扭动',
      name: '左右扭动',
      chip1: '闲置小动作 · 安静',
      chip2: '动作衔接自然',
      blurb: '光标停下歇一会儿，它会跟着节拍轻轻左右摇晃身体和尾巴，随时移动鼠标都能平滑衔接跑动，不硬切。',
    },
    en: {
      poster: 'GENTLE SWAY',
      name: 'Sway',
      chip1: 'Idle Move · Calm',
      chip2: 'Smooth Blending',
      blurb: 'When your pointer rests, it sways side to side with its tail—and smoothly blends right back into a run the instant you move.',
    },
  },
  {
    id: 'act-pounce',
    section: 'actions',
    indexLabel: '03',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    coat: CORGI_CUSTOM_COAT,
    heading: -1.94,
    idleMove: 'pounce',
    bg: '#FF8A34',
    display: '#2B1000',
    ink: '#2B1000',
    inkSoft: '#4A1F03',
    pillBg: '#FFFFFF',
    pillFg: '#2B1000',
    shadow: '#2B1000',
    darkBg: false,
    zh: {
      poster: '扭屁股再扑',
      name: '扭屁股再扑',
      chip1: '闲置小动作 · 活泼',
      chip2: '蓄力起跳回步',
      blurb: '压低前身、左右扭屁股蓄力，再向前扑出一小步并用小碎步退回原位；每项闲置动作都能在设置里单独开关。',
    },
    en: {
      poster: 'WIGGLE POUNCE',
      name: 'Pounce',
      chip1: 'Idle Move · Lively',
      chip2: 'Crouch, Leap & Step Back',
      blurb: 'Crouches low, wiggles its hips, pounces forward, and tip-toes back—every idle move can be toggled individually in settings.',
    },
  },
  {
    id: 'act-spin',
    section: 'actions',
    indexLabel: '04',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    coat: CORGI_CUSTOM_COAT,
    heading: -1.16,
    idleMove: 'spin',
    bg: '#2A5BF0',
    display: '#E4EDFF',
    ink: '#FFFFFF',
    inkSoft: '#D6E4FF',
    pillBg: '#FFFFFF',
    pillFg: '#0F256B',
    shadow: '#09184A',
    darkBg: true,
    zh: {
      poster: '原地转圈',
      name: '原地转圈',
      chip1: '闲置小动作 · 活泼',
      chip2: '360° 轻快踏步',
      blurb: '四条腿交替小步转完一整圈，帽子与上衣跟着头身一起自然摆动。',
    },
    en: {
      poster: 'SPOT SPIN',
      name: 'Spin',
      chip1: 'Idle Move · Lively',
      chip2: 'Full 360° Twirl',
      blurb: 'Quick alternating paw steps spin a full 360° on the spot while hats, collars, and outfits sway along naturally.',
    },
  },
  {
    id: 'act-loaf',
    section: 'actions',
    indexLabel: '05',
    characterId: 'corgi',
    outfit: {
      head: { item: 'beret' },
      eyes: { item: 'heart-glasses' },
      body: { item: 'striped-shirt' },
    },
    coat: CORGI_CUSTOM_COAT,
    heading: -1.88,
    idleMove: 'loaf',
    bg: '#F7D147',
    display: '#1C1604',
    ink: '#1C1604',
    inkSoft: '#3B2F0B',
    pillBg: '#1C1604',
    pillFg: '#FFFBEB',
    shadow: '#0D0A02',
    darkBg: false,
    zh: {
      poster: '揣手趴着',
      name: '揣手趴着',
      chip1: '闲置小动作 · 安静',
      chip2: '收爪半闭眼',
      blurb: '把前爪拢进胸前、尾巴贴地卷好、半闭着眼小憩一会儿——继续往下滑，直接进体验区亲手给它换装喂食。',
    },
    en: {
      poster: 'COZY LOAF',
      name: 'Loaf',
      chip1: 'Idle Move · Calm',
      chip2: 'Tucked Paws & Soft Eyes',
      blurb: 'Folds both front paws neatly underneath with half-closed eyes—keep scrolling into the live playground to dress, feed, and play.',
    },
  },
];

export const SECTION_RANGES: Record<StageSection, { start: number; end: number }> = {
  animals: { start: 0, end: 5 },
  outfits: { start: 6, end: 10 },
  actions: { start: 11, end: 15 },
};

export interface CatalogCounts {
  characters: number;
  outfits: number;
  sets: number;
  idleMoves: number;
  acts: number;
}

export const DEFAULT_COUNTS: CatalogCounts = { ...GENERATED_COUNTS };

/** Quick coat swatches matching `crates/app/src/studio/pages.rs`. */
export const COAT_SWATCHES: string[] = [
  '#FBF8F2',
  '#F2E2C6',
  '#EDB861',
  '#E2742B',
  '#A86438',
  '#5C3C2E',
  '#8F99A6',
  '#3F444F',
  '#16171C',
  '#F4B6C2',
];

export const DETAIL_SWATCHES: string[] = [
  '#F6B8BE',
  '#ED808C',
  '#D96B78',
  '#F2CCB8',
  '#D9B48C',
  '#9C5A3C',
  '#5C3D2E',
  '#3A3840',
  '#161418',
  '#FBF8F2',
];

export const GARMENT_SWATCHES: string[] = [
  '#2F8F83',
  '#D8392F',
  '#F2C53D',
  '#2F4B8F',
  '#4FA751',
  '#8A5CC2',
  '#EE5E90',
  '#6D4B2F',
  '#2B2833',
  '#FBFAF5',
];

export const SLOT_LABELS: Record<string, { zh: string; en: string }> = {
  head: { zh: '头饰', en: 'Head' },
  eyes: { zh: '眼镜', en: 'Eyes' },
  ears: { zh: '耳机', en: 'Ears' },
  neck: { zh: '颈饰', en: 'Neck' },
  body: { zh: '衣服', en: 'Body' },
  back: { zh: '背饰', en: 'Back' },
  feet: { zh: '鞋子', en: 'Feet' },
  sets: { zh: '套装', en: 'Sets' },
};

export const CATEGORY_LABELS: Record<string, { zh: string; en: string }> = {
  all: { zh: '全部', en: 'All' },
  cat: { zh: '猫', en: 'Cats' },
  dog: { zh: '狗', en: 'Dogs' },
  other: { zh: '兔和其他', en: 'Others' },
  duck: { zh: '鸭', en: 'Ducks' },
  custom: { zh: '自定义', en: 'Custom' },
};

export const HEAD_GROUP_LABELS: Record<string, { zh: string; en: string }> = {
  all: { zh: '全部', en: 'All' },
  hat: { zh: '帽饰', en: 'Hats' },
  hood: { zh: '头套', en: 'Hoods' },
  theme: { zh: '主题', en: 'Theme' },
};

export const COLOR_SLOT_EN: Record<string, string> = {
  fur: 'Main Fur',
  fur2: 'Markings',
  bill: 'Bill',
  socks: 'Paws',
  muzzle: 'Muzzle',
  inner: 'Inner Ear',
  nose: 'Nose',
};

export const COLOR_SLOT_LABEL_EN: Record<string, string> = {
  主毛色: 'Main Fur',
  羽毛: 'Feathers',
  花纹: 'Markings',
  浅色毛: 'Light Fur',
  肚子: 'Belly',
  嘴: 'Bill',
  脚爪: 'Paws',
  脚: 'Feet',
  口鼻: 'Muzzle',
  耳内: 'Inner Ear',
  耳朵: 'Ears',
  鼻子: 'Nose',
};

/** Optional English names for known built-in garments; future items gracefully show their catalog name. */
export const GARMENT_NAME_EN: Record<string, string> = {
  'santa-hat': 'Santa Hat',
  cap: 'Cap',
  'top-hat': 'Top Hat',
  beanie: 'Beanie',
  beret: 'Beret',
  'pearl-turban': 'Pearl Turban',
  'maid-headband': 'Maid Headband',
  'bear-hood': 'Bear Hood',
  'bunny-hood': 'Bunny Hood',
  'shark-hood': 'Shark Hood',
  'dino-hood': 'Dino Hood',
  'frog-hood': 'Frog Hood',
  'wizard-hat': 'Wizard Hat',
  'pirate-hat': 'Pirate Hat',
  'musketeer-hat': 'Musketeer Hat',
  'knight-helm': 'Knight Helm',
  'merchant-cap': 'Merchant Cap',
  'round-glasses': 'Round Glasses',
  sunglasses: 'Sunglasses',
  'heart-glasses': 'Heart Glasses',
  eyepatch: 'Eyepatch',
  collar: 'Bell Collar',
  bow: 'Bow Tie',
  scarf: 'Scarf',
  'maid-collar': 'Maid Collar',
  sweater: 'Sweater',
  'striped-shirt': 'Striped Shirt',
  overalls: 'Overalls',
  'maid-dress': 'Maid Dress',
  'pirate-coat': 'Pirate Coat',
  'musketeer-tabard': 'Musketeer Tabard',
  'knight-armor': 'Knight Armor',
  'merchant-vest': 'Merchant Vest',
  cape: 'Cape',
  backpack: 'Backpack',
  'grand-cloak': 'Grand Cloak',
  'wizard-cloak': 'Wizard Cloak',
  'maid-apron': 'Maid Apron',
  'merchant-pack': 'Merchant Pack',
  sneakers: 'Sneakers',
  'rain-boots': 'Rain Boots',
  'ankle-boots': 'Ankle Boots',
  'maid-shoes': 'Maid Shoes',
  headphones: 'Headphones',
  earbuds: 'Earbuds',
  earmuffs: 'Earmuffs',
};

export const SET_NAME_EN: Record<string, string> = {
  maid: 'Maid',
  wizard: 'Wizard',
  pirate: 'Pirate',
  musketeer: 'Musketeer',
  knight: 'Knight',
  merchant: 'Merchant',
};

export const IDLE_MOVE_EN: Record<string, string> = {
  sway: 'Sway',
  pounce: 'Pounce',
  nod: 'Nod',
  hop: 'Hop',
  spin: 'Spin',
  loaf: 'Loaf',
};

export interface FeatureItem {
  tag: string;
  title: string;
  body: string;
}

export interface FaqItem {
  q: string;
  a: string;
}

export interface CopyBundle {
  pageTitle: string;
  brand: string;
  navAnimals: string;
  navOutfits: string;
  navActions: string;
  navPlayground: string;
  navDetails: string;
  headerDownload: string;
  headerDownloadLabel: string;
  headerGithub: string;
  headerGithubLabel: string;
  cursorOn: string;
  cursorOff: string;
  cursorLabel: string;
  touchHint: string;
  langSwitch: string;
  heroEyebrow: string;
  heroLines: [string, string, string];
  heroLead: (counts: CatalogCounts) => string;
  downloadCta: string;
  downloadNote: string;
  exploreBtn: string;
  playgroundJumpBtn: string;
  fallbackNotice: string;
  reducedNotice: string;
  sectionEyebrows: Record<StageSection, string>;
  sectionHints: Record<StageSection, string>;
  sectionHintReduced: string;
  sectionCounters: {
    animals: (cur: number, total: number, allCount: number) => string;
    outfits: (cur: number, total: number, outfitCount: number) => string;
    actions: (cur: number, total: number, moveCount: number) => string;
  };
  hopBtn: string;
  trackLabels: { snow: string; wet: string; mud: string };
  playground: {
    eyebrow: string;
    title: string;
    lead: (counts: CatalogCounts) => string;
    arenaHint: string;
    arenaFallbackHint: string;
    deckFallbackHint: string;
    syncBadge: string;
    feedBtn: string;
    tossBallBtn: string;
    stowBallBtn: string;
    randomBtn: string;
    clearOutfitBtn: string;
    tabAnimals: string;
    tabWardrobe: string;
    tabCoat: string;
    garmentColorTitle: string;
    primaryColor: string;
    secondaryColor: string;
    coatResetBtn: string;
    coatUnsupported: string;
    hexLabel: string;
    emptySlotHint: string;
    moreInAppNote: (counts: CatalogCounts) => string;
    quickMovesLabel: string;
  };
  ending: {
    featuresEyebrow: string;
    featuresTitle: string;
    features: (counts: CatalogCounts) => FeatureItem[];
    privacyEyebrow: string;
    privacyTitle: string;
    privacyCards: Array<{ title: string; body: string }>;
    sysEyebrow: string;
    sysTitle: string;
    sysList: string[];
    downloadCardTitle: string;
    downloadCardBody: string;
    faqEyebrow: string;
    faqTitle: string;
    faq: (counts: CatalogCounts) => FaqItem[];
  };
  footerTitle: string;
  footerStats: (counts: CatalogCounts) => string;
  footerPrivacy: string;
  footerNoticeHeading: string;
  footerNoticeBody: string;
  footerLicenseHeading: string;
  footerLicenseBody: string;
  footerAudioHeading: string;
  footerAudioBody: string;
  footerFontsHeading: string;
  footerFontsBody: string;
  footerRepoLink: string;
}

export const COPY: Record<Lang, CopyBundle> = {
  zh: {
    pageTitle: 'DeskPaw 桌爪 — 跟着光标跑的桌面宠物',
    brand: '桌爪 DESKPAW',
    navAnimals: '动物',
    navOutfits: '换装',
    navActions: '动作',
    navPlayground: '体验区',
    navDetails: '详情',
    headerDownload: '下载',
    headerDownloadLabel: '前往 GitHub Releases 下载 DeskPaw',
    headerGithub: 'GitHub',
    headerGithubLabel: '查看 DeskPaw GitHub 仓库',
    cursorOn: '宠物光标：开',
    cursorOff: '宠物光标：关',
    cursorLabel: '切换整页宠物光标开关',
    touchHint: '轻点页面任意位置，小宠会跑过去找你',
    langSwitch: 'EN',
    heroEyebrow: '正在此页实时运行 · 不是录播视频',
    heroLines: ['一只小宠', '跟着光标', '住进桌面'],
    heroLead: (c) =>
      `这只追着你鼠标跑的小家伙不是视频，而是正在网页里实时运行的 DeskPaw 桌宠。内置 ${c.characters} 只动物、${c.outfits} 件服饰与 ${c.idleMoves} 种闲置小动作，现已发布 Windows 10/11 正式版。`,
    downloadCta: `下载 Windows 版 ${RELEASE_TAG}`,
    downloadNote: `${RELEASE_TAG} 正式版已发布 · Windows 10/11 x64，解压即用`,
    exploreBtn: '往下滑看展示',
    playgroundJumpBtn: '直接去体验区',
    fallbackNotice: '当前浏览器未启用 WebGL，无法运行实时宠物光标与互动体验区；页面已切换为静态预览图，文字介绍、切换展示与链接均可正常浏览。',
    reducedNotice: '已检测到“减少动态效果”，已关闭滚动动画；点击下方按钮可直接切换各阶段与动物。',
    sectionEyebrows: {
      animals: '01 换动物 · 向下滚动连续切换',
      outfits: '02 换装与毛色 · 同舞台逐层穿戴',
      actions: '03 动作与脚印 · 动作衔接自然流畅',
    },
    sectionHints: {
      animals: '往下滑转身换下一只，往回滑原路倒回；光标旁的小宠同步变身',
      outfits: '随滑动依次穿上帽子、眼镜、衣服、鞋子再换毛色，往回滑逐层脱下还原',
      actions: '走动时按爪形留下雪地/湿/泥脚印，并依次展示已有闲置动作',
    },
    sectionHintReduced: '点击下方按钮直接切换角色、换装阶段或动作，光标宠物同步变化',
    sectionCounters: {
      animals: (cur, total, all) => `动物 ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · 共内置 ${all} 只`,
      outfits: (cur, total, outfits) => `换装 ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · 共 ${outfits} 件单品`,
      actions: (cur, total, moves) => `动作 ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · ${moves} 种闲置动作`,
    },
    hopBtn: '蹦一下',
    trackLabels: { snow: '雪地脚印', wet: '湿脚印', mud: '泥脚印' },
    playground: {
      eyebrow: '04 实时互动体验区 · 现做现玩',
      title: '亲手搭配，直接玩起来',
      lead: (c) =>
        `网页精选部分宠物与常用单品供直接试玩，可自由混搭、改毛色、喂小鱼干、扔毛线球并实时同步到光标宠物——更多宠物、套装与衣服都在完整版软件里（内置 ${c.characters} 只动物、${c.outfits} 件服饰与 ${c.sets} 套主题搭配）。`,
      arenaHint: '点击小宠可互动，扔出毛线球后可拖动甩出或看它自己追着拍打',
      arenaFallbackHint: '当前浏览器未启用 WebGL，互动体验区暂不可用；请在支持 WebGL 的浏览器中打开以体验换装、喂食与毛线球。',
      deckFallbackHint: '当前浏览器未启用 WebGL，无法实时预览换装、改毛色与互动按钮；开启 WebGL 后即可直接体验。',
      syncBadge: '已同步至光标宠物',
      feedBtn: '喂小鱼干',
      tossBallBtn: '丢毛线球',
      stowBallBtn: '收起毛线球',
      randomBtn: '随机搭配',
      clearOutfitBtn: '脱下全部',
      tabAnimals: '选动物',
      tabWardrobe: '点图换装',
      tabCoat: '改毛色',
      garmentColorTitle: '当前单品配色',
      primaryColor: '主色',
      secondaryColor: '辅色',
      coatResetBtn: '恢复默认毛色',
      coatUnsupported: '当前角色没有可单独修改的毛色部位。',
      hexLabel: '十六进制色值',
      emptySlotHint: '点击任意服装图片即可穿上，再点一次脱下；更多宠物和衣服在软件里。',
      moreInAppNote: (c) =>
        `网页仅保留少量代表宠物与衣服用于演示；完整 Windows 软件内置 ${c.characters} 只动物、${c.outfits} 件服饰与 ${c.sets} 套主题搭配。`,
      quickMovesLabel: '试个动作',
    },
    ending: {
      featuresEyebrow: '主要特色',
      featuresTitle: '轻巧顺手，每一处都为长期挂在桌面设计',
      features: (c) => [
        {
          tag: '流畅轻量',
          title: '动作衔接自然，不硬切',
          body: '跑动、转身、打滚、伸懒腰与闲置小动作之间自然过渡，光标停下也能流畅活动；画面只重绘宠物所在的一小块区域，长期开着也轻巧省电。',
        },
        {
          tag: `${c.characters} 只动物 · ${c.outfits} 件服饰`,
          title: '看图换装、改毛色与主题搭配',
          body: `内置 ${c.characters} 只猫、狗、鸭、狐狸、兔子、小熊与仓鼠，${c.outfits} 件跨 7 个部位的服饰与 ${c.sets} 套主题搭配；点图片就能穿脱，还能保存命名搭配、自定义毛色与描边。`,
        },
        {
          tag: '跟随 / 桌宠双模式',
          title: '喂食、丢球、脚印与闲置小动作',
          body: `默认跟随光标，也能随时放到桌面任意角落陪着你；右键宠物打开自绘快捷菜单，支持喂小鱼干、扔毛线球、雪地/湿/泥脚印、4 种闲置玩具（毛线球、发条老鼠、羽毛、毛绒小鱼）与 ${c.idleMoves} 种闲置小动作。`,
        },
        {
          tag: '独立内容更新',
          title: '新动物与新衣服可单独更新',
          body: '以后新增的动物与服饰会以经过数字签名校验的内容包单独推送，不用重新安装整个软件；在后台检查和加载，不耽误打开使用。',
        },
        {
          tag: '可控且克制',
          title: '不挡点击、开机自启与快捷键',
          body: '宠物画面点击穿透，隐藏系统箭头时可选保留点击位置小圆点；设置页支持可选的开机自动启动（默认关闭，开机后台出现不弹窗口、无需管理员权限），随时可用托盘或 Ctrl+Alt+Shift+C 开关，颜色与滑块数值都能直接输入。',
        },
        {
          tag: '透明合规',
          title: '来源清晰，无统计零上传',
          body: '自编代码采用 MITNC-1.1 公开；动物叫声与呼噜均逐条核对自 CC0 / 公有领域真实录音或自合成，隐私边界写明在程序与文档里。',
        },
      ],
      privacyEyebrow: '隐私承诺',
      privacyTitle: '只在更新时联网，从不偷看你的键盘与数据',
      privacyCards: [
        {
          title: '只在检查与下载更新时联网',
          body: '程序不收集任何使用统计，不上传设备信息、设置或本地文件。设置页“更新”一栏可随时关闭自动更新；关闭后只有你手动点击“检查更新”时才联网。',
        },
        {
          title: '键盘互动默认关闭，不记录按键',
          body: '键盘互动默认关闭，关闭时不注册任何键盘监听设备。手动开启后，只把物理键位换算成约 15 个粗略区域来决定小爪踩哪一块；具体按了什么键立即丢弃，不保存、不写日志、不上传。',
        },
        {
          title: '官网零第三方请求与跟踪',
          body: '本页面不接入任何统计脚本、广告像素或第三方字体网址。互动程序与字体都随网站一起提供，打开后就在你的浏览器本地运行。',
        },
      ],
      sysEyebrow: '系统要求与下载',
      sysTitle: '先做好 Windows 10/11，再走向更多平台',
      sysList: [
        '操作系统：Windows 10 / Windows 11（64 位）',
        '图形显示：默认 DirectX 12 硬件加速（无显卡时自动降级，亦提供 --display layered 兼容模式）',
        '配置文件：保存在 %LOCALAPPDATA%\\DeskPaw，解压即用、免安装运行',
        '后续计划：共用部分已与系统层分离，macOS 版正在开发中',
      ],
      downloadCardTitle: `下载 Windows 正式版 ${RELEASE_TAG}`,
      downloadCardBody: `DeskPaw Windows ${RELEASE_TAG} 正式版已发布，支持 Windows 10/11（64 位），解压即用、免安装运行；支持软件自动更新与 7 类独立内容包，也可先在上方体验区试玩。首个内容包新增海狸、鲨鱼、鳄鱼、熊猫、白菜狗，需要 v1.0.1，在软件里点「更新」安装。`,
      faqEyebrow: '常见问题',
      faqTitle: '你可能关心的几件事',
      faq: (c) => [
        {
          q: '开着 DeskPaw 会挡住按钮或影响选中文字吗？',
          a: '不会。桌面宠物窗口默认点击穿透，不影响点击按钮或选中文字；隐藏系统箭头时也可开启点击位置小圆点。需要暂时收起时，按 Ctrl+Alt+Shift+C 或在托盘一键关闭。',
        },
        {
          q: '键盘互动会记录我输入的密码或聊天内容吗？',
          a: '绝对不会。键盘互动默认关闭，关闭时根本不监听键盘；开启后只按物理位置区分约 15 个小键盘区域，具体按键立刻丢弃，既不写入日志也不会离开本机。',
        },
        {
          q: '以后新增动物或衣服，需要重新下载整个软件吗？',
          a: '不需要重装整个程序。DeskPaw 已支持经过数字签名校验的独立内容包，新动物和新服饰可以单独更新；只有涉及新功能或全新动作形态时才需要更新软件。',
        },
        {
          q: '现在有多少动物和衣服？之后还会加吗？',
          a: `当前程序已内置 ${c.characters} 只动物、${c.outfits} 件可单独混搭的服饰、${c.sets} 套主题搭配和 ${c.idleMoves} 种闲置小动作；后续新角色与服饰会通过更新或内容包持续补充。`,
        },
        {
          q: '下载后需要安装吗？怎么移除？',
          a: `无需安装。下载 Windows ${RELEASE_TAG} 压缩包并解压到任意目录，双击 deskpaw.exe 即可运行；配置文件保存在 %LOCALAPPDATA%\\DeskPaw。需要移除时，若开启过开机自启请先在设置页关闭，退出程序后直接清除程序目录即可。`,
        },
      ],
    },
    footerTitle: '轻巧留在桌面，不打扰手头的事。',
    footerStats: (c) =>
      `当前内置：${c.characters} 只动物 · ${c.outfits} 件可搭配服饰 · ${c.sets} 套主题搭配 · ${c.idleMoves} 种闲置小动作 · ${c.acts} 种动作状态。`,
    footerPrivacy: '只在检查和下载更新时联网，不上传任何数据；键盘互动默认关闭，不记录按了什么键；本页不加载第三方脚本或统计跟踪。',
    footerNoticeHeading: '参考与移植来源（NOTICE.md）',
    footerNoticeBody:
      '本项目参考并移植自 brocketdesign/cat-cursor（v1.4，提交 f4417f81）。上游未声明许可证，相关权利归原作者所有，对应关系见仓库 docs/porting.md 与 NOTICE.md。',
    footerLicenseHeading: '许可',
    footerLicenseBody:
      'DeskPaw 自己编写的部分采用 MITNC-1.1 许可公开，不包括上述上游移植内容。',
    footerAudioHeading: '声音来源',
    footerAudioBody:
      '程序不含上游音频；动物叫声与呼噜剪辑自逐条核对过的 CC0 / 公有领域真实录音，点击与滚动音效为自合成，详见 crates/audio/sounds/README.md。',
    footerFontsHeading: '随站字体',
    footerFontsBody:
      'Rubik、JetBrains Mono、Noto Sans CJK SC 与基于思源黑体 Heavy 裁剪改名的 DeskPaw Display SC，均按 SIL OFL 1.1 随站分发。',
    footerRepoLink: '查看 GitHub 仓库',
  },
  en: {
    pageTitle: 'DeskPaw — A Tiny Pet That Chases Your Cursor',
    brand: 'DESKPAW',
    navAnimals: 'Pets',
    navOutfits: 'Outfits',
    navActions: 'Moves',
    navPlayground: 'Try Live',
    navDetails: 'Details',
    headerDownload: 'Download',
    headerDownloadLabel: 'Download DeskPaw from GitHub Releases',
    headerGithub: 'GitHub',
    headerGithubLabel: 'View DeskPaw on GitHub',
    cursorOn: 'Pet Cursor: ON',
    cursorOff: 'Pet Cursor: OFF',
    cursorLabel: 'Toggle full-page pet cursor',
    touchHint: 'Tap anywhere on the page and the pet will run over',
    langSwitch: '中文',
    heroEyebrow: 'RUNNING LIVE RIGHT IN THIS PAGE · NOT A VIDEO',
    heroLines: ['A TINY PET', 'THAT CHASES', 'YOUR CURSOR'],
    heroLead: (c) =>
      `The pet chasing your pointer right now isn't a video—it's a live DeskPaw pet running right in this tab. ${c.characters} built-in animals, ${c.outfits} outfit pieces, and ${c.idleMoves} idle moves—available now for Windows 10/11.`,
    downloadCta: `Download Windows ${RELEASE_TAG}`,
    downloadNote: `${RELEASE_TAG} out now · Windows 10/11 x64, unzip and run`,
    exploreBtn: 'Scroll the Showcase',
    playgroundJumpBtn: 'Jump to Playground',
    fallbackNotice: 'WebGL is unavailable in this browser, so the live pet cursor and interactive playground cannot run. Showing static previews instead; all text, showcase switching, and links remain readable.',
    reducedNotice: 'Reduced motion is enabled. Scroll animations are paused; pick any beat or animal below.',
    sectionEyebrows: {
      animals: '01 ANIMALS · SCROLL TO SWAP CONTINUOUSLY',
      outfits: '02 OUTFITS & COAT · LAYERED ON THE SAME STAGE',
      actions: '03 ACTIONS & FOOTPRINTS · SMOOTH NATURAL MOTION',
    },
    sectionHints: {
      animals: 'Scroll down to hop-spin into the next animal, scroll back to reverse—your cursor pet matches live',
      outfits: 'Scroll to layer a hat, glasses, outfit, shoes, and custom coat colors—scroll back to reverse step by step',
      actions: 'Every paw step leaves snow, wet, or mud tracks while showcasing built-in idle animations',
    },
    sectionHintReduced: 'Pick any animal, outfit step, or action below—your cursor pet updates live',
    sectionCounters: {
      animals: (cur, total, all) => `PETS ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · ${all} BUILT IN`,
      outfits: (cur, total, outfits) => `OUTFIT ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · ${outfits} PIECES`,
      actions: (cur, total, moves) => `MOVES ${String(cur).padStart(2, '0')} / ${String(total).padStart(2, '0')} · ${moves} IDLE MOVES`,
    },
    hopBtn: 'Hop!',
    trackLabels: { snow: 'Snow Prints', wet: 'Wet Prints', mud: 'Mud Prints' },
    playground: {
      eyebrow: '04 LIVE PLAYGROUND · TRY IT RIGHT HERE',
      title: 'Dress, recolor, feed & play right here',
      lead: (c) =>
        `Try a curated set of pets and everyday outfits right in your browser—mix and match, recolor fur, drop dried fish, or toss a yarn ball synced live to your cursor pet. More pets, outfits, and theme sets live in the Windows app (${c.characters} animals, ${c.outfits} pieces, ${c.sets} theme sets).`,
      arenaHint: 'Click the pet to interact, or toss a yarn ball to drag, fling, and watch it pounce',
      arenaFallbackHint: 'WebGL is unavailable in this browser, so the interactive playground is paused. Open this page in a WebGL-enabled browser to dress up, feed, and toss the yarn ball.',
      deckFallbackHint: 'Interactive dress-up, coat coloring, and play controls require WebGL, which is unavailable in this browser.',
      syncBadge: 'Synced to Cursor Pet',
      feedBtn: 'Feed Fish',
      tossBallBtn: 'Toss Yarn Ball',
      stowBallBtn: 'Stow Yarn Ball',
      randomBtn: 'Random Outfit',
      clearOutfitBtn: 'Take Off All',
      tabAnimals: 'Animals',
      tabWardrobe: 'Wardrobe',
      tabCoat: 'Coat Color',
      garmentColorTitle: 'Selected Piece Colors',
      primaryColor: 'Primary',
      secondaryColor: 'Accent',
      coatResetBtn: 'Reset Coat',
      coatUnsupported: 'This pet does not have separate fur colors to customize.',
      hexLabel: 'Hex Color',
      emptySlotHint: 'Click any garment preview to wear it, click again to remove. More pets & outfits are in the Windows app.',
      moreInAppNote: (c) =>
        `Showing a curated preview on the web—the Windows app includes all ${c.characters} built-in animals, ${c.outfits} outfit pieces, and ${c.sets} theme sets.`,
      quickMovesLabel: 'Try a move',
    },
    ending: {
      featuresEyebrow: 'KEY FEATURES',
      featuresTitle: 'Lightweight by design, ready to live on your desktop',
      features: (c) => [
        {
          tag: 'SMOOTH & LIGHT',
          title: 'Fluid Motion With No Hard Cuts',
          body: 'Running, turning, rolling, stretching, and idle moves blend seamlessly into one another, and only the small area around your pet is redrawn to keep everyday resource usage low.',
        },
        {
          tag: `${c.characters} PETS · ${c.outfits} PIECES`,
          title: 'Visual Wardrobe, Coat Colors & Theme Sets',
          body: `Includes ${c.characters} built-in cats, dogs, ducks, fox, bunny, bear, and hamster, ${c.outfits} mix-and-match pieces across 7 areas, and ${c.sets} theme sets—click thumbnails to dress up, save named looks, and recolor fur or outlines.`,
        },
        {
          tag: 'CURSOR / DESKTOP',
          title: 'Feed, Toss Yarn, Footprints & Idle Play',
          body: `Follows your cursor or lounges anywhere on screen with a custom-drawn right-click menu—feed dried fish, toss a yarn ball, leave snow, wet, or mud tracks, and enjoy 4 idle toys (yarn ball, wind-up mouse, feather, plush fish) plus ${c.idleMoves} idle moves.`,
        },
        {
          tag: 'SEPARATE UPDATES',
          title: 'Update Pets & Outfits Independently',
          body: 'New animals and outfits arrive as digitally verified content packs without reinstalling the whole app, checking and loading quietly in the background.',
        },
        {
          tag: 'OUT OF YOUR WAY',
          title: 'Click-Through, Auto-Start & Hotkey',
          body: 'Click-through overlay with an optional click-point dot when hiding the system arrow, optional launch at startup in Settings (off by default, starts quietly in the background without admin rights), instant Ctrl+Alt+Shift+C toggle, and direct typing for every slider and color.',
        },
        {
          tag: 'HONEST & CLEAR',
          title: 'Clear Attribution, Zero Telemetry',
          body: 'Original DeskPaw code is published under MITNC-1.1. Animal audio uses verified CC0 / public domain recordings or synthesized sounds, with full credits listed.',
        },
      ],
      privacyEyebrow: 'PRIVACY COMMITMENT',
      privacyTitle: 'Online only for updates. Zero tracking, zero keylogging.',
      privacyCards: [
        {
          title: 'Network Access Strictly for Updates',
          body: 'DeskPaw connects only to check for and download signed app or content updates, and never uploads user data. Turn off auto-update anytime in Settings; once off, it connects only when you manually click "Check for updates".',
        },
        {
          title: 'Keyboard Interaction Off by Default, No Keys Logged',
          body: 'When off, no keyboard input device is registered at all. When enabled, keystrokes map only to ~15 rough physical zones to animate the mini keyboard—the actual key is discarded immediately and never saved, logged, or sent.',
        },
        {
          title: 'Zero Analytics on This Website',
          body: 'This landing page makes zero third-party requests—no trackers, cookies, or external font links. Everything needed to run the live pets and display fonts is hosted right alongside the page.',
        },
      ],
      sysEyebrow: 'SYSTEM REQUIREMENTS & DOWNLOAD',
      sysTitle: 'Built for Windows 10/11 first',
      sysList: [
        'OS: Windows 10 / Windows 11 (64-bit)',
        'Graphics: Hardware-accelerated DirectX 12 by default (falls back automatically when no GPU is available, plus a --display layered compatibility mode)',
        'Storage: Unzip-and-run portable archive; settings stored locally in %LOCALAPPDATA%\\DeskPaw',
        'Roadmap: Shared core is separated from Windows code; macOS support is in progress',
      ],
      downloadCardTitle: `Download Windows ${RELEASE_TAG}`,
      downloadCardBody: `DeskPaw ${RELEASE_TAG} for Windows 10/11 (x64) is out now. Unzip and run with no installer required, with signed auto-updates and 7 independent content pack types—or try the live playground above first. The first content pack adds Beaver, Shark, Crocodile, Panda, and Cabbage Dog (requires v1.0.1; click "Updates" in the app to install).`,
      faqEyebrow: 'FAQ',
      faqTitle: 'Common Questions',
      faq: (c) => [
        {
          q: 'Will DeskPaw block my clicks, text selection, or slow down my PC?',
          a: 'No. The pet overlay is click-through, so buttons and text selection work normally underneath, and only the small area around the pet is redrawn. You can keep a crisp click-point dot or toggle DeskPaw anytime with Ctrl+Alt+Shift+C.',
        },
        {
          q: 'Does keyboard interaction record passwords or what I type?',
          a: 'Never. It is off by default and registers no keyboard listener while off. When turned on, a key press is converted immediately into one of ~15 rough physical zones and the actual key value is discarded—never stored, logged, or uploaded.',
        },
        {
          q: 'Will I need to reinstall the whole app for new animals and outfits?',
          a: 'Not for new animals and outfits built on existing styles. DeskPaw supports digitally verified content packs so pets and garments can update separately; only brand-new features or motion types require an app update.',
        },
        {
          q: 'How many animals and outfits are included right now?',
          a: `Right now DeskPaw includes ${c.characters} built-in animals, ${c.outfits} individual garment pieces, ${c.sets} theme sets, and ${c.idleMoves} idle moves—with more planned via future updates and content packs.`,
        },
        {
          q: 'How do I install or uninstall DeskPaw?',
          a: `No installer needed. Download the Windows ${RELEASE_TAG} zip from GitHub Releases, unzip it anywhere, and double-click deskpaw.exe to run. Settings live in %LOCALAPPDATA%\\DeskPaw. To remove it, turn off Launch at Startup in Settings if enabled, quit DeskPaw, and delete the folder.`,
        },
      ],
    },
    footerTitle: 'Lightweight company for your desktop, never in the way.',
    footerStats: (c) =>
      `Built in right now: ${c.characters} animals · ${c.outfits} outfit pieces · ${c.sets} theme sets · ${c.idleMoves} idle moves · ${c.acts} expressions and actions.`,
    footerPrivacy:
      'Connects only to check for and download updates, never uploads data; keyboard interaction is off by default and discards keys immediately. Zero trackers on this site.',
    footerNoticeHeading: 'Attribution & Porting (NOTICE.md)',
    footerNoticeBody:
      'References and ports portions of brocketdesign/cat-cursor (v1.4, commit f4417f81). Upstream declares no license; all rights remain with its original author. See NOTICE.md and docs/porting.md.',
    footerLicenseHeading: 'License',
    footerLicenseBody:
      'Original code written for DeskPaw is licensed under MITNC-1.1, excluding upstream-ported portions.',
    footerAudioHeading: 'Audio Sources',
    footerAudioBody:
      'Contains no upstream audio. Animal sounds are edited from verified CC0 / public domain recordings and interaction sounds are synthesized; see crates/audio/sounds/README.md.',
    footerFontsHeading: 'Bundled Fonts',
    footerFontsBody:
      'Rubik, JetBrains Mono, Noto Sans CJK SC, and DeskPaw Display SC (renamed subset derived from Source Han Sans SC Heavy) are self-hosted under SIL OFL 1.1.',
    footerRepoLink: 'View on GitHub',
  },
};
