<div align="center">

# DeskPaw（桌爪）

**跟着光标奔跑、也能随时住进桌面的轻量 Rust 桌面宠物。**

简体中文 · [English](README.en.md)

[![Release v1.0.1](https://img.shields.io/badge/release-v1.0.1-0D1520?style=flat-square)](https://github.com/lthero-big/deskpaw/releases/latest)
[![Platform](https://img.shields.io/badge/Windows-10%2F11%20x64-0078D6?style=flat-square)](#下载与安装)
[![Rust](https://img.shields.io/badge/built%20with-Rust-EA580C?style=flat-square)](#项目架构与文档)
[![License](https://img.shields.io/badge/license-MITNC--1.1-475569?style=flat-square)](LICENSE)

<br/>

[![下载 Windows v1.0.1](https://img.shields.io/badge/%E2%AC%87%EF%B8%8F%20%E4%B8%8B%E8%BD%BD%20Windows%20v1.0.1-0D1520?style=for-the-badge)](https://github.com/lthero-big/deskpaw/releases/latest)&nbsp;&nbsp;[![官网在线体验](https://img.shields.io/badge/%F0%9F%8C%90%20%E5%AE%98%E7%BD%91%E5%9C%A8%E7%BA%BF%E4%BD%93%E9%AA%8C%20lthero.cat-3AA8FF?style=for-the-badge)](https://lthero.cat/)

**[最新版发布页](https://github.com/lthero-big/deskpaw/releases/latest)** · **[ZIP 压缩包直链（v1.0.1）](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/DeskPaw-1.0.1-windows-x64.zip)** · **[便携单文件直链（v1.0.1）](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/deskpaw-1.0.1.exe)** · **[官网在线试玩](https://lthero.cat/)**

[下载与安装](#下载与安装) · [界面截图](#界面截图) · [核心特性](#核心特性) · [隐私与安全](#隐私与安全) · [项目架构与文档](#项目架构与文档) · [来源与许可](#来源与许可)

<br/>

![DeskPaw 实时渲染预览：多种动物、自由换装与闲置动作](docs/assets/deskpaw-preview.gif)

</div>

## 下载与安装

| 渠道 | 说明 | 下载地址 |
|---|---|---|
| **GitHub Releases（推荐）** | 始终指向最新正式版与更新日志 | [releases/latest](https://github.com/lthero-big/deskpaw/releases/latest) |
| **Windows x64 压缩包** | `v1.0.1` 标准分发包，解压即用 | [DeskPaw-1.0.1-windows-x64.zip](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/DeskPaw-1.0.1-windows-x64.zip) |
| **Windows x64 便携单文件** | `v1.0.1` 单文件免安装，双击直开 | [deskpaw-1.0.1.exe](https://github.com/lthero-big/deskpaw/releases/download/v1.0.1/deskpaw-1.0.1.exe) |
| **网页免安装体验** | 浏览器实时 WebGL2 试玩换装与互动 | [https://lthero.cat/](https://lthero.cat/) |

- **系统要求**：Windows 10 / 11（64 位），默认 DirectX 12 硬件加速，无显卡自动降级（macOS 版开发中）。
- **快速上手**：解压运行 `deskpaw.exe` 即可出现小宠并打开设置窗；按 `Ctrl+Alt+Shift+C` 或右键托盘随时显示/隐藏。
- **首个内容包**：新增海狸、鲨鱼、鳄鱼、熊猫、白菜狗，需要 `v1.0.1`，在软件里点「更新」即可安装。
- **SmartScreen 提示**：当前版本未购置商业代码签名证书，首次运行若弹出 Windows SmartScreen 拦截，点击 **更多信息 → 仍要运行** 即可。

## 界面截图

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/ui-characters.png" alt="角色选择与毛色自定义" width="100%" /><br/>
      <strong>21 只内置动物 · 分类筛选与分部位毛色自定义</strong>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/ui-wardrobe.png" alt="看图换装与主题套装" width="100%" /><br/>
      <strong>46 件服饰与 6 套主题搭配 · 看图穿脱与实时预览</strong>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/assets/ui-actions.png" alt="闲置小动作与互动预览" width="100%" /><br/>
      <strong>6 种闲置小动作与 4 种玩具 · 单独开关即点即试</strong>
    </td>
    <td align="center" width="50%">
      <img src="docs/assets/ui-settings.png" alt="显示、描边与行为设置" width="100%" /><br/>
      <strong>跟随光标 / 桌宠双模式 · 尺寸、描边与行为细调</strong>
    </td>
  </tr>
</table>

## 核心特性

| 维度 | 亮点 |
|---|---|
| **角色与毛色** | 内置 **21 只动物**（猫、狗、柯尔鸭、困困鸭、狐狸、兔子、小熊、仓鼠等），支持分类筛选、分部位毛色与描边粗细/颜色自定义，所有色值与滑块可直接输入。 |
| **自由换装** | **46 件单品**（头饰、眼镜、耳机、颈饰、衣服、背饰、鞋子 7 个部位）+ **6 套主题搭配**（女仆、巫师、海盗、火枪手、骑士、行商），支持点图穿脱与命名保存搭配。 |
| **双模式与互动** | 默认跟随光标（拍爪、打滚、呼噜、转晕），也可停驻桌面任意角落（右键自绘菜单）；支持喂小鱼干、扔毛线球、4 种闲置玩具、6 种闲置小动作与雪/湿/泥脚印。 |
| **轻巧流畅** | 动作之间自动平滑过渡无硬切；仅局部重绘宠物所在小块区域，长期常驻桌面也轻巧省电。 |
| **7 类内容热更新** | 除软件自动更新外，动物、服饰、套装、小动作、声音、玩具与脚印样式均可通过独立内容包免重装更新。 |
| **顺手可控** | 6 项可自定义全局快捷键、可选当前用户开机自启（无需管理员权限）、可选 15 区隐私键盘互动。 |
| **减少打扰（Windows）** | 音效默认关闭。前台窗口全屏时，所在屏幕上的宠物默认自动隐藏。可选「打字时让到一边」只在跟随模式且键盘互动关闭时生效，仅根据最近输入时间和鼠标活动判断。 |

## 隐私与安全

- **仅在检查与下载更新时联网**：不收集统计、不上传任何设备或用户数据；关闭自动更新后，仅在你手动点击“检查更新”时联网。
- **Ed25519 数字签名校验**：软件更新与 7 类独立内容包均经签名验证，支持安全替换与自动回滚。
- **键盘互动默认关闭、绝不记录按键**：关闭时不注册任何键盘监听；开启后仅将按键映射到约 15 个粗略物理区域驱动小键盘动画，原始按键立即丢弃，不保存、不写日志、不上传。

## 项目架构与文档

核心逻辑与平台层完全解耦，同一套 `cat-core` / `cat-render` 同时驱动 Windows 桌面客户端、开发中 macOS 原型以及 [lthero.cat](https://lthero.cat/) WebAssembly 官网：

```mermaid
flowchart LR
  Core["crates/core · 骨骼 / 动作 / 角色与服饰"]
  Render["crates/render · wgpu 渲染与图集"]
  Effects["crates/effects · 特效 / 食物 / 毛线球 / 小键盘"]
  Audio["crates/audio · CC0 录音与合成音效"]
  Settings["crates/settings · 本地配置与迁移"]
  Update["crates/update · Ed25519 签名热更新"]
  App["crates/app · Windows 正式版 / macOS 适配中"]
  Site["site/ · WASM + WebGL2 官网 lthero.cat"]

  Core --> Render
  Core --> Effects
  Core --> App
  Render --> App
  Effects --> App
  Audio --> App
  Settings --> App
  Update --> App
  Core --> Site
  Render --> Site
```

| 目录 | 职责 |
|---|---|
| `crates/core` | 平台无关核心：动作、骨骼、跟随、角色、服饰、套装、闲置小动作、玩具与脚印定义 |
| `crates/render` | 基于 `wgpu` 的角色渲染器与官网缩略图图集生成工具 `web_thumbs` |
| `crates/effects` | 纯 CPU 矢量特效、食物、毛线球、闲置玩具与小键盘绘制 |
| `crates/audio` | CC0 / 公有领域真实录音加载与交互音效合成 |
| `crates/settings` | 本地配置存储（`%LOCALAPPDATA%\DeskPaw`）与旧版配置自动迁移 |
| `crates/update` | 软件自动更新与 7 类 Ed25519 签名内容包校验、替换与回滚 |
| `crates/app` | 系统层与界面：透明窗口、指针替换、全局快捷键、托盘、设置窗口 |
| `site` | [lthero.cat](https://lthero.cat/) 官网（WebAssembly + WebGL2 实时渲染与构建期图集） |

**开发文档**：[添加新角色](docs/add-character.md) · [添加服装](docs/add-outfit.md) · [添加闲置小动作](docs/add-move.md) · [7 类内容包制作与校验](docs/content.md) · [自动更新接入与测试](docs/update.md) · [与上游的关系与差异](docs/porting.md) · [性能测量与防回归](docs/performance.md)

<details>
<summary><strong>使用技巧与命令行参数</strong></summary>

- **快捷控制**：双击托盘爪印或再次双击 `deskpaw.exe` 打开设置；在「设置 → 快捷键」可录制/清除 6 项全局热键（默认显示/隐藏为 `Ctrl+Alt+Shift+C`）。
- **桌宠模式**：托盘取消“跟随光标”后可拖到任意位置并记忆坐标；右键宠物可喂食、扔/收毛线球、随机换装或恢复跟随。
- **开机自启**：默认关闭，在「设置 → 启动」开关，仅写入当前用户启动项，静默后台启动。
- **命令行参数**：
  ```text
  deskpaw.exe [--display wgpu|layered] [--follow 24] [--follow-drag 40]
  deskpaw.exe --background   启动时不打开设置窗口（可与其他参数组合）
  deskpaw.exe --quit         退出正在运行的实例
  deskpaw.exe --restore      退出并强制恢复系统鼠标指针
  ```
- **数据路径**：配置位于 `%LOCALAPPDATA%\DeskPaw`（存在旧版 `CatCursorRs` 时自动复制迁移），日志位于 `%TEMP%\deskpaw.log`。

</details>

<details>
<summary><strong>从源码构建与测试</strong></summary>

```sh
cargo test --workspace --locked                         # 渲染测试需显卡或 Linux mesa-vulkan-drivers
cargo run -p cat-render --bin sheet -- sheet.png        # 导出全角色 × 全动作总览图
cargo run -p cat-render --bin outfits                   # 导出单件服装与混搭总览图
npm --prefix site ci && npm --prefix site run build     # 构建官网静态资源、WASM 与缩略图图集
```

- 设置窗口离屏截图（Linux 需 Noto Sans CJK）：`STUDIO_SHOTS=./studio cargo test --locked -p cat-cursor studio::tests::screenshots`
- 真实 Windows 桌面端到端测试（会接管鼠标，默认忽略）：`cargo test -p cat-cursor --test desktop -- --ignored --exact works_on_a_real_desktop`

</details>

## 来源与许可

- **上游致谢**：最初参考并移植自 [brocketdesign/cat-cursor](https://github.com/brocketdesign/cat-cursor)（基准 `v1.4`，提交 `f4417f81`）；上游未声明许可证，移植部分不在本仓库许可范围内，详见 [NOTICE.md](NOTICE.md) 与 [docs/porting.md](docs/porting.md)。
- **声音来源**：`crates/audio/sounds/` 不含上游音频，动物叫声与呼噜均来自逐条核对的 CC0 / 公有领域录音，交互音效为自合成，详见 [crates/audio/sounds/README.md](crates/audio/sounds/README.md)。
- **许可证**：DeskPaw 自行编写的代码采用 [MITNC-1.1](LICENSE)（MIT + No Capture，源码可见，非 OSI 开源许可证）。
