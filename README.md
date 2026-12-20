# STARFORGE 星穹熔炉

[中文](README.md) · [English](README_EN.md)

STARFORGE 已完成从浏览器 Three.js 版本到原生 Bevy 版本的主线迁移。当前主工程位于 [`starforge-bevy/`](starforge-bevy/)，旧版 Web 游戏、Node 联机服务器和浏览器回归测试统一归档在 [`legacy-web/`](legacy-web/)。

## Bevy 主版本

```powershell
cd starforge-bevy
cargo run --locked --release
cargo run --locked -- --smoke
```

功能、操作、素材许可和测试说明见 [`starforge-bevy/README.md`](starforge-bevy/README.md)。

## 这个版本可以体验什么

- **从地面到轨道**。四种机身、四级飞船、四种空间站、五种小行星和星球地貌由游戏生成。六种动物和遗迹守卫共有 28 段骨骼动作。村民会注视你、向你招手，并按职业穿戴不同装备。
- **光影与声音**。默认模式的 62 种方块表面共用五级分材质纹理，设置中可选自动抗锯齿、清晰 SMAA、快速 FXAA 或关闭，也可保留经典像素模式。33 个原创音效配合实时音乐、材质脚步、天气和引擎反馈。
- **控制与界面**。按住 Ctrl 沿建筑边缘慢走，V 切换视角。按 M 定位自己和飞船，按 N 开关小地图，打开 Tab 背包后可按材料搜索配方。
- **星灯复联**。按 L 进入四站接线挑战。第一站免费，鼠标左、右键旋转线路，点亮所有节点并修复断口后即可结算。后续关卡需要工厂制造的配件。

**边疆公会**：30 种循环委托、7 条远征（28 阶段）、16 种生态调查、13 个里程碑和可连续接取的村庄委托。按 **L → 远征故事 → 风中邮局** 接取新路线，下船后按 **C** 实地测向。找回最后一袋信，选择快递或声音档案业务。详见[玩法与存档说明](starforge-bevy/FRONTIER_EXPANSION.md)。

运行时将 `assets/` 与可执行文件放在一起。仓库中已包括全部模型和声音，无需外部素材包。美术制作与校验见 [素材来源](starforge-bevy/CREDITS.md) 和 [风格规范](starforge-bevy/art/style-guide.md)。[历史美术规划](starforge-bevy/docs/art-overhaul/README.md) 记录设计背景。

## 原生 Bevy 实机截图

![野外相遇](starforge-bevy/docs/screenshots/encounter.png)

工程师、植物学家与漫步兽在种子 4242 的原生游戏场景中合影。角色用 2.5 厘米的体素搭建，眨眼和注视由独立关节驱动。[查看停泊飞船](starforge-bevy/docs/screenshots/lander.png) · [查看星球轨道](starforge-bevy/docs/screenshots/orbit.png) · [截图复现与画面选项](starforge-bevy/README.md#画面与角色)

## GitHub 自动发布

推送与 `starforge-bevy/Cargo.toml` 版本一致的 `v*` 标签（如 `v0.21.0-horizon.21`）后，
GitHub Actions 会运行检查与测试、构建 Windows x64 版本，并自动发布包含可执行文件、
仓库内素材和许可证的 ZIP 及 SHA-256 校验文件。支持手动重跑和预发布标签。
配置与操作见 [`发布说明`](starforge-bevy/RELEASING.md)。

## 旧版 Web 归档

旧版源码及其说明见 [`legacy-web/`](legacy-web/)；该目录不再维护或进入 CI，仅作历史归档和迁移核对，不是 Bevy 版的依赖或兼容目标。

## 迁移资料

- [`starforge-bevy/MIGRATION_REPORT.md`](starforge-bevy/MIGRATION_REPORT.md)：迁移核对报告
- [`STARFORGE_BEVY_PORT_SPEC.md`](STARFORGE_BEVY_PORT_SPEC.md)：总体移植规格
- [`SPEC_data.md`](SPEC_data.md)、[`SPEC_player.md`](SPEC_player.md)、[`SPEC_world.md`](SPEC_world.md)：核心系统规格
- [`TEXTURES_SPEC.md`](TEXTURES_SPEC.md)：程序化纹理规格

## 目录

```text
starforge/
├── starforge-bevy/   # 当前 Bevy/Rust 主工程
├── legacy-web/       # 旧 Three.js/Node.js 版本与浏览器测试
├── .github/          # Bevy 主版本的持续集成
└── *_SPEC.md         # 移植规格与核对资料
```

原作代码采用 [MIT](LICENSE)。合入组件及二进制的许可见 [第三方声明](starforge-bevy/THIRD_PARTY_NOTICES.md)，字体许可见 [素材登记簿](starforge-bevy/CREDITS.md)。
