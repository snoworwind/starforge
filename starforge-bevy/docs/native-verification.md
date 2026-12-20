# 原生版复核记录

以 `feature/horizon-v21` 的 `af112ba` 为对照。以下检查在 Linux 版 Bevy 中进行，未运行归档的 Web 版本。命令均从 `starforge-bevy/` 执行，发布打包测试除外。

## 模型和动作

| 内容 | 方法 | 结果 |
|---|---|---|
| 居民、矿工、工程师、植物学家、制图师、旅行者 | 构建六套带装备的展示造型，按骨骼实例累计三角形 | 每人 5,370 至 6,450 个三角形，随发型、装备和头盔变化。成对关节复用几何，每人 9 份网格、13 个可见实例，共用一份材质 |
| 动物与遗迹守卫 | 逐个检查 7 个 GLB 的骨架、蒙皮、动画和边界，额外以 Bevy 载入并切换动作 | Khronos 校验通过。1,232 次姿势采样，180 帧播放检查覆盖 28 段动作。7 个 GLB 共 2,316,676 字节 |
| 飞船 | 组合四种机身和四个等级，核对起落架、船体外形和喷口位置 | 16 种组合通过几何检查。机身、风挡与发光部件分批绘制 |
| 声音 | 从合成器重新计算并比较随包 PCM | 33 个 WAV 共 3,603,372 字节。原有 33 个声音文件共 47,243,516 字节，体积减少约 92%。虚拟音频设备无法验证扬声器或耳机的实际听感 |

[素材登记](../CREDITS.md)列出可复现的生成器及校验方法。[角色规范](../art/style-guide.md)说明面部、头饰、服装和四肢的接口位置。细部随游戏角色参数生成，制作展示图时另行布光。下列截图直接来自原生窗口。

## 复现画面

- [工程师、植物学家与漫步兽](screenshots/encounter.png) · [停泊飞船](screenshots/lander.png) · [轨道飞行](screenshots/orbit.png)
- 主要场景使用种子 4242，1280 × 720，视距 4，分层 LOD，云层开启，12 步云采样，抗锯齿为自动。星灯页另用快速 FXAA、视距 3 和关闭云层的配置验证面板对比度。拍摄时使用独立的测试目录。玩家在已有安装中运行时会沿用本机的画质设置。
- `cargo run --locked -- --capture-tour target/tour` 输出七个场景。先在设置中更改抗锯齿，再用另一个输出目录复拍。比较树冠、翼缘与远处海面。快速转动、穿过大气层或改变窗口尺寸时另行检查拖影。
- 设置 `STARFORGE_TOUR_MOTION=1` 可将单帧角色合影替换为连续 36 帧。合影用游戏本身的角色、动作系统、材质和兽群，在场景中安排站位。用 `ffmpeg -framerate 12 -i target/tour/motion/%03d.png -pix_fmt yuv420p encounter.mp4` 查看 3 秒动作。回放帧率由采样间隔决定，不能用来推断设备帧率。

## 检查命令

```sh
cargo fmt --all -- --check
cargo check --locked --all-targets --all-features
cargo clippy --locked --all-targets --all-features -- -D warnings
cargo test --locked --all-targets --all-features
cargo run --locked -- --art-audit
cargo run --locked -- --texture-audit
python3 tools/forge_fauna.py --check
python3 tools/synthesize_audio.py --check
```

格式、全目标编译和严格 Clippy 检查通过。主工程测试 501 项通过，0 项失败，1 项手动网格基准单独执行。发布打包脚本 5 项单测通过。在仓库根目录运行 `python3 -B -m unittest discover -s .github/scripts -p 'test_*.py'`。运行资源审计覆盖 7 个模型、33 个声音文件与 4 个着色器。纹理审计覆盖 62 种材质、13 个 PBR 家族和默认五级 mip。此轮无清单缺失、大小写错误、未登记文件、贴图串色或透明覆盖率检测失败。

### 可选的 Horizon 扩展测试

主工程只导入了 Horizon 的部分库。单独运行 `-p horizon-client-core --lib` 时，5 项语言检查还会读取原版客户端目录、语言规则和共享用例。仓库没有打包这些上游开发文件。复核时在临时工作区使用 [Horizon 4c15bb3](https://github.com/horizon-rust/horizon/tree/4c15bb324a980966d734e192a2afa7c8cf5ef11a) 的以下路径，其余代码及 Cargo 清单使用本工程版本。两个项目中的 `horizon-client-core/src/lang.rs` 和 `text.rs` 在这个版本上内容相同。

- `crates/horizon-client/src/`、`crates/horizon-client-render/src/`、`crates/horizon-client/assets/horizon/lang/en_us.json`
- `tests/fixtures/translation_templates.json`、`tests/fixtures/translation_text_rules.json`
- `tools/lang_unformattable.json`、`tools/lang_unicode_tables.json`

在该临时工作区重跑 `cargo test --locked -p horizon-client-core --lib`，144 项通过，4 项忽略。线程采样测试要求 CPU 有足够的连续运行时间。与三个软件渲染窗口并发时有 4 项未达到采样阈值，使用单测试线程独立复测通过。12 个抽检库共通过 2,695 项，保留上游默认忽略项 328 项。此处没有覆盖整个 Horizon 工作区。

## 区块网格性能取样

`cargo test --locked benchmark_neighborhood -- --ignored --nocapture` 在种子 11 的 5 × 5 区块中取中心 3 × 3，预先截取相邻方块。每次构建 45 个网格，重复 11 次，取每区块耗时中位数。对照使用原网格构建逻辑和同一取样程序。

| 生态 | 原网格构建 | 本轮网格构建 | 中位耗时变化 |
|---|---:|---:|---:|
| 繁茂 | 7.598 ms | 3.348 ms | −55.9% |
| 海洋 | 6.383 ms | 4.131 ms | −35.3% |

测试机为 Debian 13，Xeon Platinum 8573C，容器配额 4 核、16 GiB 内存。Rust 1.100.1，测试环境将开发配置及依赖的优化级别设为 0，禁用调试信息与增量编译。仓库的发布配置不受影响。窗口使用 Xvfb 和 Mesa llvmpipe 软件 Vulkan。上述计时仅包括 CPU 网格构建，不含世界生成、上传、渲染或帧同步。Windows 打包运行、实体显卡帧率及长时间游玩仍需对应硬件实测。
