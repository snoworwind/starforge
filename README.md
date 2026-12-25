# STARFORGE 星穹熔炉

[中文](README.md) · [English](README_EN.md) · [运行指南](starforge-bevy/README.md#运行) · [操作表](starforge-bevy/README.md#操作)

星穹熔炉是一款用 Rust 和 Bevy 开发的体素沙盒游戏，支持单人和多人联机。

![蓝白飞船侧倾转弯，下方是湖岛、红岩与雪山](starforge-bevy/docs/screenshots/coastal-bank.webp)

修好飞船以后，你可以从自家基地起飞，去空间站做笔交易，再沿着熟悉的河流飞回来。下面三张图拍的都是同一颗星球，世界种子是 `11`。

## 开始游戏

当前版本 **0.1.0-alpha.2** 使用 Bevy 0.20.1。从源码启动需要 Rust 1.97.1 或更新的稳定版。在仓库根目录执行以下命令。

```sh
cd starforge-bevy
cargo run --locked --release
```

游戏已在 Vulkan 上测试。启动时需要显卡和驱动支持 wgpu 的 `EXPERIMENTAL_MESH_SHADER`、`IMMEDIATES` 和至少 48 字节的即时参数。各平台的依赖见[运行指南](starforge-bevy/README.md#运行)。

如果下载的是打包版，解压后请把 `assets/` 留在可执行文件旁边。模型、音效和着色器都在里面。

## 在始源星上

![从飞船后方向下俯瞰，河流绕过林地，在雪山脚下的聚落旁汇入湖泊](starforge-bevy/docs/screenshots/river-valley.webp)

图里河湾旁边的小聚落是殖民地。你可以在附近盖座工厂，用传送带运矿石，铺管道输送流体。给殖民地供上电，再送去氧气、医疗包和生物纤维，就能换到研究数据和信用点。

找不到某种材料的用途时，按 `Tab` 打开背包，用材料名搜配方。按 `T` 查看科技树。出门采矿忘了飞船停在哪儿，可以按 `M` 在地图上找，`N` 切换小地图。

想去远一点的地方，可以按 `L` 打开探索终端，接「远征故事」里的「风中邮局」。下船按 `C` 记下第一个方向，走出至少 64 米再扫一次，看看两条线交在哪里。

<details>
<summary>建造、科技和任务一览</summary>

- 建造范围为 Y=0 到 Y=511。沿边缘施工时可以按住 `Ctrl` 慢走。
- 始源星有 36 种局部生境，包括潮滩、红杉林和高山草甸。
- 除空气外有 172 种方块，另有 200 种物品、107 个配方和 28 个科技节点。
- 主线分两章，共 34 步。边疆公会有 30 种补给委托、7 条远征（共 28 个阶段）、16 种生态调查和 13 个里程碑。「星灯复联」里还有四座等着修复的导航站。

</details>

[边疆公会与远征](starforge-bevy/FRONTIER_EXPANSION.md) · [方块材质、水面与光照](starforge-bevy/README.md#画面与角色)

## 从地表飞向轨道

![飞船驶向始源星的晨昏线，日照面可见海岸与云层，远处是空间站和另一颗天体](starforge-bevy/docs/screenshots/orbital-twilight.webp)

初始星系里有五颗行星和一座空间站。在轨道上看中一片海湾，就可以朝那里飞。进大气层后飞船还会往前滑行一段，斜着切入时记得提前减速。

| 阶段 | 操作 |
| --- | --- |
| 登船起飞 | 靠近飞船按 `E` 检查或修复，船尾按 `E` 开门，用 `WASD` 沿舷梯走到驾驶座，按 `E` 入座、`G` 启动主引擎、`W` 起飞。准备好发射燃料，或从发射平台起飞。 |
| 大气内飞行 | 鼠标转向，`W` 加速，`S` 刹车，`Shift` 加力，`A` / `D` 滚转。 |
| 调整镜头 | `F` 切换驾驶舱与第三人称。第三人称下按住鼠标右键环视，滚轮调整跟拍距离。 |
| 太空航行 | `C` 扫描附近天体，`M` 打开星系地图，按住 `J` 启动消耗氚的脉冲引擎。靠近空间站顶部的泊位会自动停靠。 |
| 返回地面 | 朝星球飞行会自动进入大气层。在平坦陆地上方减速调平，按 `U` 放下起落架，按住 `Ctrl` 下降（空格爬升），接地后按 `G` 关闭主引擎，按 `E` 离座后走到后舱气闸按 `E` 下船。 |

## 星球与光影

从太空看，海岸线和山脉的位置由地面那套地形生成器决定。飞近后，游戏还会读取你改过的区块顶面。远处看不见自己搭的桥，可能只是因为桥太窄，恰好落在两个采样点之间。

每颗星球分成六个相连的区域，局部半径为 16,384 格。玩家和飞船用双精度坐标。近处按需加载 16 × 16 × 512 的区块，远处逐级简化地形和树冠。轨道视角只用一张全球图和两层局部细节图。俯冲得快时，有时能看到远景切换。

地表支持体素间接光、体积光和动态云影。近看方块能看到砖缝和木纹的像素级视差，浅水区能看到屏幕空间反射、折射和水下焦散。实际启用的效果取决于设备能力和画面设置。

[球面坐标、远景 LoD 与再入](starforge-bevy/docs/cubed-sphere.md)

## 联机与存档

按 `O` 创建或加入原生 UDP 房间，最多 32 人，无需另装服务器。房主和访客需使用相同的地形生成器和联机协议（当前为第 7 版）。房主负责处理世界修改，公会任务进度由各玩家在本地记录。

第一次玩需要先创建角色和世界。当前存档格式为第 9 版，不支持导入旧格式。角色、建筑和机器库存都随世界保存。按 `F5` 快速存档。

备份时，请把 `saves/worlds/` 里的 `<世界名>.world.sfw` 和隐藏文件 `.<世界名>.world.sfw.bak` 一起复制。主档损坏时，游戏会提示你从有效备份恢复。

## 开发与发布

在 `starforge-bevy/` 中运行以下命令。冒烟测试会写入测试存档，截图巡游会使用独立的种子 4242 测试世界。

```sh
cargo test --locked --bin starforge-bevy
cargo run --locked -- --smoke
cargo run --locked -- --capture-tour target/tour
```

- [主工程与技术说明](starforge-bevy/README.md) · [测试指南](starforge-bevy/PLAYTEST_GUIDE.md) · [美术规范](starforge-bevy/art/style-guide.md)
- [发布指南](starforge-bevy/RELEASING.md)　推送与 Cargo 版本匹配的 `v*` 标签后，GitHub Actions 会检查、测试并发布 Windows x64 压缩包和 SHA-256 校验文件。
- [旧版 Web 归档](legacy-web/)　保留 Three.js 游戏、Node.js 服务器和浏览器测试，供迁移核对。原生版本独立运行。

<details>
<summary>迁移与设计资料</summary>

[迁移报告](starforge-bevy/MIGRATION_REPORT.md) · [移植规格](STARFORGE_BEVY_PORT_SPEC.md) · [数据](SPEC_data.md) · [玩家](SPEC_player.md) · [世界](SPEC_world.md) · [纹理](TEXTURES_SPEC.md) · [美术规划](starforge-bevy/docs/art-overhaul/README.md)

</details>

## 许可

原作代码采用 [MIT 许可](LICENSE)。合入组件、字体和素材的许可见[第三方声明](starforge-bevy/THIRD_PARTY_NOTICES.md)和[素材登记簿](starforge-bevy/CREDITS.md)。
