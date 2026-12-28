# 星穹熔炉 · 美术与声音来源

当前 Bevy 主版本内置的模型、角色动作和音效均为本项目原创。安装包包含游戏运行所需的全部资源。过去的第三方音效、角色包及可选飞船、空间站、地球模型已退出运行和发行流程。旧版本的来源和署名记录保留在[对应版本的登记簿](https://github.com/snoworwind/starforge/blob/af112ba3a72cd4e078edf599c6041c618b71599e/starforge-bevy/CREDITS.md)。

## 模型

| 游戏中的物体 | 制作与加载方式 |
|---|---|
| 十二种野生动物、遗迹守卫 | `tools/forge_fauna.py` 生成网格、蒙皮、关节和待机、行走、受惊、攻击四段动作。十三个独立的 GLB 位于 `assets/models/creatures/`，由 `src/creatures.rs` 加载 |
| 殖民地联络官、旅客与联机角色 | [`src/char/`](src/char/) 用局部体素网格建立方脸、像素表情、发型与头盔、工作服、手套和职业工具。步态、招手、注视和职业动作由关节实时驱动 |
| 玩家、商人与访客飞船 | `src/space/ship_mesh.rs` 组合四种机身和 C/B/A/S 等级，按机型设计风挡、座椅、翼梢、散热片与液压支架，按喷口位置绘制尾焰 |
| 空间站 | `src/space/station_mesh.rs` 定义四种站体的塔、环、辐条、泊位与运动部件。碰撞体和可见结构共用尺寸 |
| 小行星与行星表面 | `src/space/rocks.rs` 构造五种岩体。星球外观由 `src/space/planet.rs` 按地貌和种子异步绘制 |

## 声音与画面

- `tools/synthesize_audio.py` 从振荡器、包络、滤波噪声与脉冲合成 33 个 32 kHz PCM WAV。单次音效支持空间定位，雨声、喷气和引擎使用立体声循环。游戏内材质接触声、音乐和环境声另由 `src/audio/` 与 `src/music/` 合成。
- `src/textures/` 和 `src/art/` 生成地形贴图和材质。机器、天空、云层与粒子来自项目代码和 `assets/shaders/`。上述原创模型、声音与生成器随项目原作采用 MIT 许可。
- 《首次曙光》是项目原有的 AI 辅助菜单主视觉，源文件为 `art/first_light.jpg`。新世界页面按照种子绘制分层景观，用于提示生态风格，地形以进入游戏后为准。

## 字体和软件许可

- Starforge UI SC 是从 [Noto Sans SC](https://github.com/google/fonts/tree/main/ofl/notosanssc) 制作的静态字重 460 实例。原字体版权归 Adobe 所有，保留字体名为 Source。字体沿用 SIL Open Font License 1.1，随发行包保留 [OFL 全文](assets/licenses/NotoSansSC_OFL.txt)。游戏将字体编入可执行文件。
- Starforge 原作代码见 [LICENSE](LICENSE)。合入的 Horizon 组件和合并二进制适用的 LGPL 条款见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) 和 `Cargo.toml`。

## 从源码复核

在 `starforge-bevy/` 下执行以下命令。前两个命令需要 Python 3.10 或更高版本，声音脚本还需要 NumPy。普通玩家无需安装生成工具。

```sh
python3 tools/forge_fauna.py --check
python3 tools/synthesize_audio.py --check
cargo run --locked -- --art-audit
cargo run --locked -- --texture-audit
```

去掉 `--check` 会重建相应文件。清单 v4 检查模型、音效、着色器和纹理的路径、大小写和未引用文件，并区分编入程序的资源和运行时依赖。发行版可用 `STARFORGE_ASSET_DIR` 将核对目录指向解压后的 `assets/`。
