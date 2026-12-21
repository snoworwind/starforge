# STARFORGE 模型与音效制作记录

当前版本随仓库提供一套完整的模型和音效。玩家可直接使用发行包，无需另行下载模型、录音或制作工具。运行方法见 [README](README.md)，美术、字体和代码的许可范围见 [CREDITS](CREDITS.md) 与 [THIRD_PARTY_NOTICES](THIRD_PARTY_NOTICES.md)。

## 1. 资源从哪里来

| 内容 | 制作与加载方式 | 修改入口 |
| --- | --- | --- |
| 12 种野生生物与哨兵 | 13 个独立 GLB，各自包含几何、骨架和 Idle / Walk / React / Strike 动画。运行时按物种加载，复用动画图 | [生成器](tools/forge_fauna.py) · [生物与动画](src/creatures.rs) |
| 殖民地联络官、站员与联机角色 | 依据职业和外观数据创建方块风角色。头部、服装、四肢分别建模，眼神与步态实时驱动 | [骨架](src/char.rs) · [造型](src/char/) |
| 玩家及访客飞船 | 按机型和等级组合船体，复用网格并按喷口位置放置尾焰 | [飞船](src/space/ship_mesh.rs) |
| 空间站、小行星、起源星 | 种子决定站体和岩体形态，轨道行星表面由后台任务绘制 | [空间站](src/space/station_mesh.rs) · [岩体](src/space/rocks.rs) · [星球](src/space/planet.rs) |
| 33 个音效 | 32 kHz、16 位 PCM。30 个单声道事件音支持空间定位，雨声、喷气背包与飞船引擎使用立体声循环。由振荡器、滤波噪声和短时共振合成 | [合成器](tools/synthesize_audio.py) · [加载清单](src/audio.rs) · [混音](src/audio/mix.rs) |
| 地表接触音、配乐和环境音 | 启动时生成 8 类材质各两种接触声，按脚步和工具事件选取。配乐与环境音随场景实时合成 | [接触音](src/audio/foley.rs) · [音乐](src/music/mod.rs) |

[运行时清单](src/art/manifest.rs) 由生物映射、`SFX_PATHS` 和 5 个 WGSL 文件组成。磁盘资源共 51 项。角色和轨道物体由代码构建，字体与菜单主视觉由程序内嵌。清单只统计运行时从磁盘读取的模型、音效及着色器。

## 2. 复现和验收

在 `starforge-bevy/` 下运行。前两条命令用于核对生成结果，需要 Python 3.10 或更高版本，音效脚本另需 NumPy。去掉 `--check` 会重新生成并覆盖对应的资源文件。

```sh
python3 tools/forge_fauna.py --check
python3 tools/synthesize_audio.py --check
cargo test --locked audio::
cargo run --locked -- --art-audit
cargo run --locked -- --texture-audit
```

- 生成器检查导出结果是否与源文件匹配。音效脚本另查电平、循环接缝、静音缺口和多余文件。Rust 测试使用游戏实际的解码器读取音效。
- 资产审计检查文件存在性、大小写、未引用文件和材质目录，报告保存在 `target/art-audit/`。测试解压后的发行包时，将 `STARFORGE_ASSET_DIR` 设为该包 `assets` 的绝对路径，避免误检开发机上的源码目录。资源根目录不应与旧包混用。
- 动画和混音需在游戏内另行核对。观察生物从待机转为行走时脚底与地面的关系，测试开关背包、采矿、加速飞行、跃迁与泊入。对比地表和地下的雨声音量，持续使用喷气背包检查循环接缝。

## 3. 历史调研存档

旧版先后试验过程序化占位、第三方录音与外部模型。旧资产登记、授权和历史发布版本仍可在 [替换前的素材登记](https://github.com/snoworwind/starforge/blob/af112ba3a72cd4e078edf599c6041c618b71599e/starforge-bevy/CREDITS.md) 中核对。[原调研全文](https://github.com/snoworwind/starforge/blob/af112ba3a72cd4e078edf599c6041c618b71599e/starforge-bevy/ASSETS_RESEARCH.md) 保留了当时的 Bevy API 示例与实施方案。

以下表格仅记录早期比较过的候选资源，保留原调研时的链接和许可摘要。个别条目曾在旧版本使用。这里的许可摘要未经本次重新核验，不能用于判定当前发行包的依赖或授权。

<details>
<summary>展开早期候选音效、角色和飞船目录</summary>

### 音效

| # | 素材包 | 来源 | 许可证 | 格式 | 适配说明 |
|---|---|---|---|---|---|
| A1 | **Kenney 音频全家桶**（UI Audio / Impact Sounds / Interface Sounds / Sci-Fi Sounds / RPG Audio） | https://kenney.nl/assets/ui-audio （同站其他包同理） | **CC0，免署名** | OGG/WAV | 游戏通用音效最省心来源：UI 点击、拾取、爆炸、脚步全覆盖；像素风契合度最高。每包 50–150+ 条 |
| A2 | **Sonniss #GameAudioGDC 免费大包**（2015–2026 历年） | https://sonniss.com/gameaudiogdc/ ；许可证 https://sonniss.com/gdc-bundle-license/ | **自定义宽松**：可商用、免署名；**禁把原始素材作为独立音效库转售/再分发** | WAV(24-bit) | 专业录音棚级素材底库：引擎、爆炸、环境垫、生物、机器人全都有。每年 GDC 更新（2024 版 27.5GB+） |
| A3 | **Signature Sounds CC0 系列**（Space & Spaceship / Footsteps on the Moon / Cave Atmospheres / 雨 / 风 / BRAAAMS 等 10+ 包） | https://signaturesounds.squarespace.com/store/p/space-spaceship-sound-effects-free-download-cc0-wav-sample-pack- 等 | **CC0，免署名** | WAV | 科幻/太空/环境针对性最强，直接对口本作太空阶段与月面星球 |
| A4 | **OGA 512 Sound Effects (8-bit style)** + **qubodup Audio** | https://creazilla.com/media/audio/15530273/512-sound-effects-8-bit-style ；https://opengameart.org/content/qubodup-audio-cc0 | **CC0，免署名** | WAV/OGG | 8-bit 复古音效，适合 UI 与合成音点缀 |
| A5 | **Creazilla 站内音频**（站内全部 CC0）：60 CC0 Sci-Fi SFX、63 Digital Sound Effects（激光/相位枪/太空）、50 CC0 Retro/Synth SFX 等 | https://creazilla.com/media/audio/15534159/60-cc0-sci-fi-sfx ；https://creazilla.com/media/audio/15535620/63-digital-sound-effects-lasers-phasers-space-etc. | **CC0，免署名** | WAV | 激光/武器/扫描/警报/曲速类齐备 |

### 生物与角色

| # | 素材包 | 来源 | 许可证 | 动画 | 格式 | 适配说明 |
|---|---|---|---|---|---|---|
| B1 | **Quaternius Ultimate Animated Animal Pack** | https://quaternius.com/packs/ultimateanimatedanimals.html | **CC0** | ✅ 骨骼动画（Idle/Walk/Gallop/Jump/Death 等） | glTF/FBX/Blend/OBJ | 12 种动物，旧版曾接入 Alpaca、Deer、Fox、Wolf 四个 glTF |
| B2 | **Kenney Animal Pack Remastered** | https://kenney.nl/assets/animal-pack-remastered | **CC0** | ❌ 静态 | 多格式含 glTF | **方块风格**（鹿/牛/羊/熊等 10+），与 16×16 体素风最契合；当时考虑用呼吸或浮动表现静态模型 |
| B3 | **KayKit Character Pack: Adventurers** | https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Adventures-1.0 | **CC0** | ✅ 基础动画 | **GLB** + FBX | 4 个低多边形人形角色 → 殖民地联络官/NPC 位 |
| B4 | **KayKit Character Pack: Skeletons** | https://github.com/KayKit-Game-Assets/KayKit-Character-Pack-Skeletons-1.0 | **CC0** | ✅ | GLB + FBX | 4 个骷髅 → 敌对怪物位 |
| B5 | **KayKit Character Animations**（动画库） | https://kaylousberg.itch.io/kaykit-character-animations | **CC0** | ✅ | FBX/glTF | 配合 KayKit 角色用 |
| B6 | **Quaternius Animated LowPoly Dinosaurs** | https://quaternius.itch.io/animated-lowpoly-dinosaurs | **CC0** | ✅ 骨骼动画 | FBX/glTF | 10+ 恐龙 → 外星/巨型生物 |
| B7 | **Quaternius Ultimate Monsters Pack** | https://sketchfab.com/3d-models/ultimate-monsters-pack-fd72e114d119488da71fe3a16f216c4f | **CC0** | 部分 | GLB/FBX | 30+ 怪物（含史莱姆/软体怪）→ 史莱姆位 |
| B8 | **Quaternius Ultimate Space Kit** | https://sketchfab.com/3d-models/ultimate-space-kit-84c108ff2bcf4d4cbf2adff74a942822 | **CC0** | 多为静态 | GLB | 机器人/无人机/舱体 → 遗迹守卫无人机位 |
| B9 | **Quaternius 3D Animated Robots** | https://gdevelop.io/asset-store/free/3d-animated-robots-3d-animated-robots | **CC0** | ✅ | 多格式 | 机器人 → 无人机/机械敌人 |
| B10 | **Poly Pizza**（体素/低模生物搜索：voxel / animal / crab / slime） | https://poly.pizza | 逐模型 **CC0 / CC-BY** | 多静态 | **GLB** | ⚠️ CC-BY 条目需署名；**注意选非 Draco 压缩下载项** |

### 飞船与空间站

| # | 素材包 | 来源 | 许可证 | 格式 | 适配说明 |
|---|---|---|---|---|---|
| C1 | **Kenney Modular Space Kit** | https://kenney.nl/assets/modular-space-kit | **CC0** | OBJ/GLTF | **模块化飞船零件**——原方案拟替换程序化拼装：保持"零件组装"架构，只换零件模型 |
| C2 | **Quaternius Ultimate Spaceships Pack** | https://godotengine.org/asset-library/asset/1674 | **CC0** | GLTF | 多艘低模飞船（小型→大型），天然覆盖 C/B/A/S 等级差异化 |
| C3 | **Kenney Space Station Kit** | https://kenney.nl/assets/space-station-kit | **CC0** | 多格式 | 空间站模块 → 站体外观（可选） |
| C4 | **KayKit Space Base Bits** | https://kaylousberg.itch.io/space-base-bits | **CC0** | 多格式 | 太空基地模块（可选） |
| C5 | **itch.io Free CC0 3D Sci-fi Props**（14 艘飞船+组件） | https://itch.io/games-like/2434944/free-cc0-scifi-props | CC0（以商品页为准） | 多格式 | 等级差异化补充 |
| C6 | **GDevelop 3D Spaceships / 3D Space Station**（Quaternius CC0 再打包） | https://gdevelop.io/ru-ru/asset-store/free/3d-spaceships-3d-spaceships | **CC0** | 多格式 | 同上位素材备选 |
| C7 | **Kenney Voxel Pack** | https://www.kenney.nl/assets/voxel-pack | **CC0** | 多格式 | 体素道具/装饰 |

</details>
