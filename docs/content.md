# 内容包（动物、服装、套装、动作、声音、玩具与脚印）

一个版本包含当前要保留的全部扩展内容。补充新项时也保留以前发布的扩展内容。内置内容始终可用。删除扩展项后，存档与运行状态均能安全处理、不崩溃且不丢存档：

- **角色**：找不到存档角色时暂用第一个内置角色，保留原存档。
- **服装**：忽略穿不上的衣服，并清理失去前置部位的依赖服装。
- **主题套装**：套装里有任何缺少或部位不匹配的衣服时不显示该套装。
- **闲置小动作**：正在播放已移除动作时平滑收尾，已保存的开关按 id 保留。
- **叫声与音效**：角色未写 `voice` / `purr` 或引用已被移除的声音组时保持静音，不用其他动物代替。
- **闲置玩具**：正在玩已移除玩具时平滑收尾，存档引用已移除玩具时暂用首个内置玩具并保留原存档。
- **脚印样式**：角色引用的脚印形状被移除时回退为默认猫爪；存档选中的地面类型被移除时暂不生成新脚印、保留原存档，旧脚印正常到期消失。

## 哪些可以单独更新，哪些仍要更新软件

### 可通过内容包单独更新

| 目录 | 说明 | 文件格式 |
|---|---|---|
| `characters/` | 新配色、已有骨骼参数角色、图片角色（可指定 `voice`、`purr`、`footprint`） | `.json`、同目录 `.png` |
| `outfits/` | 使用已有形状（`capsule`/`ring`/`paint`/`hood`/`coat`/`drape`）与部位的服装 | `.json` |
| `sets/` | 主题套装（由衣柜中的可单穿部件组成，可新增和修订） | `.json` |
| `moves/` | 使用现有动作曲线格式的闲置小动作 | `.json` |
| `sounds/` | 动物叫声、呼噜声或系统音效（带强制来源记录） | `.json`、同目录 `.wav` |
| `toys/` | 闲置玩具的外观矢量与参数，复用现有玩法（`bat`/`pounce`/`dangle`/`kick`） | `.json` |
| `footprints/` | 脚印形状（`kind: "shape"`）与地面类型外观（`kind: "surface"`） | `.json` |

### 仍需要更新软件

- 新骨骼类型、新穿戴部位或新的通用身体部位着色器。
- 基础动作（走、跑、睡、拖、翻滚、打字、进食等）与核心行为状态机逻辑。
- 全新玩法的闲置玩具（超出已有 `bat` 拍打弹跳、`pounce` 追扑按住、`dangle` 空中吊抓、`kick` 仰面抱踢）。
- 全新渲染效果、程序界面、快捷键或系统层功能、缺陷修复。
- 提高 `schema_version` 或引入旧版软件不认识的新字段。

## 最小示例

以下均为可通过打包与校验的最小有效文件示例（详细字段见[角色](add-character.md)、[服装](add-outfit.md)、[闲置小动作](add-move.md)）。

### 1. 角色（`characters/sample-cat.json`）

```json
{
  "schema_version": 1,
  "kind": "quadruped",
  "category": "cat",
  "footprint": "cat",
  "id": "sample-cat",
  "name": "云朵猫",
  "word": "MEOW!",
  "voice": "cat",
  "purr": "purr",
  "accent": "4FA3A5",
  "anchor": { "reach": 33, "scale": 1 },
  "body": { "chub": 1, "head": 1 },
  "coat": { "pattern": "solid", "fur": "4FA3A5", "fur2": "E6F2F2" },
  "eyes": { "color": "E5B437", "pupil": "050505", "pupil_size": 0.68, "size": 1 },
  "ears": { "shape": "pointed", "size": 1, "inner": "89C6C8" },
  "tail": { "shape": "long", "length": 1, "fluff": 1 },
  "outline": { "color": "FAFAF7", "width": 1 }
}
```

### 2. 服装（`outfits/sample-hat.json`）

```json
{
  "schema_version": 1,
  "id": "sample-hat",
  "name": "星光帽",
  "slot": "head",
  "colors": ["3E8EDE"],
  "shapes": [
    { "type": "capsule", "from": [0, 0, 1], "to": [0, 0, 11], "radii": [10, 3], "color": 1 }
  ]
}
```

### 3. 主题套装（`sets/sample-set.json`）

```json
{
  "schema_version": 1,
  "id": "sample-set",
  "name": "星光装",
  "outfit": {
    "head": { "item": "sample-hat" },
    "back": { "item": "cape", "colors": ["3E8EDE"] }
  }
}
```

### 4. 闲置小动作（`moves/sample-look.json`）

```json
{
  "schema_version": 1,
  "id": "sample-look",
  "name": "左右张望",
  "name_en": "Look Around",
  "group": "calm",
  "duration": 2.0,
  "weight": 1.0,
  "after_fall": true,
  "preview_at": 0.6,
  "signals": {
    "look": {
      "type": "keys",
      "points": [
        { "t": 0.0, "v": 0.0, "ease": "smooth" },
        { "t": 0.6, "v": 1.0, "ease": "smooth" },
        { "t": 1.4, "v": -1.0, "ease": "smooth" },
        { "t": 2.0, "v": 0.0 }
      ]
    }
  },
  "quadruped": [{ "target": "head_yaw", "signal": "look", "scale": 0.5 }],
  "biped": [{ "target": "head_yaw", "signal": "look", "scale": 0.5 }],
  "picture": [{ "target": "rotation", "signal": "look", "scale": 0.15 }]
}
```

### 5. 叫声与音效（`sounds/sample-chirp.json` + 同目录 `.wav`）

```json
{
  "schema_version": 1,
  "id": "sample-chirp",
  "gap_ms": 4000,
  "click": false,
  "clips": ["sample-chirp-1.wav", "sample-chirp-2.wav"],
  "sources": [
    {
      "clips": ["sample-chirp-1.wav", "sample-chirp-2.wav"],
      "license": "self-made",
      "author": "DeskPaw",
      "origin": "self-synthesized test clip",
      "verified_on": "2027-01-01"
    }
  ]
}
```

### 6. 闲置玩具（`toys/sample-bell.json`）

```json
{
  "schema_version": 1,
  "id": "sample-bell",
  "name": "小铃铛",
  "behavior": "bat",
  "speed": 1.0,
  "scale": 1.0,
  "shadow_width": 18.0,
  "icon": { "x": 96.0, "y": 72.0, "scale": 5.0 },
  "parts": [
    {
      "type": "oval",
      "center": [0.0, 0.0],
      "radii": [8.0, 8.0],
      "halo": true,
      "fill": "F2C53D",
      "outline": true
    },
    {
      "type": "line",
      "from": [-6.5, -1.5],
      "to": [6.5, -1.5],
      "stroke": { "color": "7A4B2E", "width": 1.6, "alpha": 1.0 }
    }
  ]
}
```

### 7. 脚印样式（`footprints/`）

脚印形状（`footprints/shape-star.json`）：

```json
{
  "schema_version": 1,
  "kind": "shape",
  "id": "sample-star",
  "front": {
    "size": 1.0,
    "marks": [
      { "type": "oval", "center": [0.0, 1.5], "radii": [3.5, 2.8] },
      { "type": "oval", "center": [-3.0, -3.5], "radii": [1.4, 1.6] },
      { "type": "oval", "center": [0.0, -4.5], "radii": [1.4, 1.6] },
      { "type": "oval", "center": [3.0, -3.5], "radii": [1.4, 1.6] }
    ]
  }
}
```

地面类型（`footprints/surface-sand.json`）：

```json
{
  "schema_version": 1,
  "kind": "surface",
  "id": "sample-sand",
  "name": "沙地",
  "default_seconds": 9,
  "dry_steps": 1,
  "layers": [
    { "scale": 1.12, "dy": 0.0, "color": "B8925A", "alpha": 210 },
    { "scale": 1.0, "dy": 0.45, "color": "F5E5C0", "alpha": 230 },
    { "scale": 0.92, "dy": -0.25, "color": "DEC08A", "alpha": 235 }
  ]
}
```

## 制作与打包

1. 在空目录中创建 `characters/`、`outfits/`、`sets/`、`moves/`、`sounds/`、`toys/`、`footprints/` 中的一个或多个。文件名只用 ASCII 字母、数字、点、横线和下划线，不以点开头，不含连续两个点。不要放子目录、链接、缩略图或其他文件。
2. 包内每类内容的 `id` 唯一（`footprints/` 内形状与地面类型各自唯一）。新建时使用新的稳定 `id`，修订时保留原 `id`（服装同时保留穿戴部位）。内容版本和最低软件版本分别用三段数字。每次发布递增内容版本，程序纳入新版内容时同步提高 `cat_update::content::BUILTIN`。同 `id` 只有包版本较高时才覆盖内置项，旧包独有的项目仍可用。
3. 在仓库根目录用 Rust、Bash 和 OpenSSL 3 本地打包。参数依次为输入目录、内容版本、最低软件版本、仓库外私钥路径、输出目录。下面只生成一次性测试密钥。

```bash
work=$(mktemp -d)
openssl genpkey -algorithm ed25519 -out "$work/test.pem"
scripts/package-content.sh ./input 1.0.0 0.1.0 "$work/test.pem" ./site
```

脚本不发布。不要提交私钥。正式打包和发布由负责人在用户确认后执行。使用固定的 GitHub 预发布标签 `content-v1`，先传 `deskpaw-content-1.0.0.paw`，最后更新 `content.manifest`。不要设为最新版，软件更新仍走 `latest/download`。

仓库根目录的 `content/` 为待发布扩展内容源目录（目前含 `content/characters/` 下的海狸、鲨鱼、鳄鱼、熊猫与白菜狗，目录内不得放 `README` 等非内容文件）。发布该内容包时，清单的最低软件版本（`minimum`）必须是已包含白菜狗菜叶坐姿直立收拢改动与 `voice` 叫声字段（`RHEA-1069`）的程序版本。

## 校验、音频限制与恢复

- 与[软件更新](update.md)共用 Ed25519 签名格式、匿名 GET、超时、文件锁和原子写入。签名 JSON 中 `app` 固定为 `deskpaw-content`，其余字段为 `version`、`minimum`、`file`、`size`、`sha256`。清单最多 16 KiB。只有清单 404 视为「暂无新内容」，不算失败。最低版本不满足时返回 `RequiresSoftware`，提示「先更新软件才能用新内容」。
- 下载内容包前先检查目标目录是否可写；目录不可写时直接返回 `NotWritable` 并给出提示，不会反复下载内容包。
- 包是无压缩记录序列，每条依次为路径字节数、UTF-8 路径、数据字节数、数据，长度均为小端 u32。只在内存查找文件，不解包到文件系统。最多 256 条、总上限保持 **8 MiB**（未放宽，避免增加下载与内存开销）、路径 128 字节、每份 JSON 64 KiB、每张 PNG 1 MiB 和 1024 × 1024 像素，重复引用图片也计入 8 MiB 图片预算。
- **音频限制**：每条音频必须是单声道 24,000 Hz 16-bit PCM WAV，时长 0.05–4.0 秒，单个 WAV 不超过 256 KiB，包内音频总计不超过 4 MiB（重复引用同样计入预算），每组 1–8 条；禁止未引用的孤立 WAV。所有音频必须填写 `sources` 来源记录，`license` 仅允许 `self-made`、`cc0` 或 `public-domain`，且每条 WAV 均须有作者（`author`）、来源（`origin`）与核对日期（`verified_on`）。运行时若某条音频解码失败，仅跳过该次播放，不影响其他声音；同组 ≥2 条音频沿用「不连续重复同一条」规则。
- 打包与加载均校验图元上限：包内每件服装不得重于同部位最复杂的内置服装，且合并后任意角色穿满全套都不能超过 128 段图元上限，防止渲染时被截断。打包阶段另用实际渲染裁剪范围检查各动作及闲置动作（空装最多 44 段，面积平均不超过 38%，峰值不超过 52%），并验证全部玩具与脚印样式可正常绘制。
- 程序旁的 `deskpaw.content/` 保存两份独立快照。每份以小端 u32 标明签名清单长度，后接原清单和包。下载、验签、哈希和全部解析通过后才替换非当前槽。启动时在后台线程调用 `Store::load` 校验加载，绝不阻塞首帧；选最高可用版本，忽略临时文件，均不可用时使用内置内容。
- 更新或后台加载完成后，主循环在同一帧边界用同一份目录刷新角色页、换装页（含套装）、动作页（含闲置玩具）、设置页（含脚印样式）、音频库与 `Scene::reload`。外观未改时保留身体动画；正在使用的角色外观变化时，经短暂淡出淡入再替换外形并保留同体型姿势连续性；新套装、声音、玩具与脚印无需重启即可使用。
- 设置页「更新」一栏分开显示「软件更新」和「内容更新」的版本与状态，共用「检查更新」按钮和「自动更新」开关；关闭「自动更新」时两者都不自动联网，手动检查仍可用。只有检查和下载更新允许联网。

## 验证

```bash
cargo test --locked -p cat-update
cargo test --locked -p cat-update --test content startup -- --ignored --nocapture
```

第二条在 Linux 分别测量纯内置、空安装目录和安装内容包后的目录初始化。取 101 次中位时间及同进程 RSS，包含分配器缓存，不能替代 Windows 从进程启动到首帧的测量。


## 下载前预览与兼容性

默认检查只读取内容清单。用户点「更新」后重新验签并核对所选版本，若已换版则重新展示。进度按收到的字节数计算，校验和原子写入完成前最多显示 99%。取消在下一块数据或提交前生效。确认展示后，后台在内容目录的 `notified` 文件记录已提醒的版本。目录不可写时只能在本次运行中去重。「以后再说」不影响设置和托盘入口。

清单继续使用 v1 签名信封，新增可选数组 `inventory`，每项由稳定的 `kind` 和 `id` 标识。打包程序从校验后的完整扩展目录生成，包含历次保留的新增项目。客户端按用户当前可用目录排除已有 ID，按种类统计，避免跨版本漏算。修订同一 ID 不算新增。旧清单没有目录时仍可提示版本、大小和内容修订。

| kind | 含义 |
| --- | --- |
| animal、outfit、move | 动物、衣服、小动作 |
| set、sound、toy、track | 套装、声音组、玩具、脚印。脚印形状用 `shape:<id>`，地面用 `surface:<id>`，同名时各计一项 |

可选字段 `icon` 以 16 个 RGBA 调色板项开头，每项 8 个十六进制字符（未预乘），随后是逐行排列的 56 × 56 个十六进制索引。每张固定 3264 字节。使用程序的离屏渲染器生成，打包机需要可用的图形驱动（可使用软件实现）。最多四张，随 JSON 一起签名，计入 16 KiB 总限额。无需访问图片网址或解压外部文件。

以后只添加可选字段，保持已有字段类型和含义。新种类沿用上述共同字段，旧客户端跳过未知种类。接入新种类时同时扩展打包目录、本地 ID 比较和查看入口。如果包体含旧程序不能解读的数据，必须提高 `minimum`，旧版可读清单并引导先更新软件。破坏清单兼容性的变更另开发布路径，保留 v1 入口。
