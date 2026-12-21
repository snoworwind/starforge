# STARFORGE 沙盒游玩模拟与通关测试套件

本套件为 `starforge-bevy` 原生 Bevy 主工程提供两套互补的自动化游玩测试与诊断组件，覆盖真实玩家的各类操作、边界陷阱与完整 34 步双章通关流程，并输出可回溯分析的实机截图、联系表、逐帧遥测、断言清单与完整日志。

## 架构概览

测试套件采用 **引擎内原生 Bevy 驱动 + 外部 Python 编排与视觉/日志分析** 双层结构：

- **引擎内驱动 (`src/playtest/`)**：
  - `src/playtest/mod.rs`：统一 CLI 参数解析、30 Hz 确定性时间步、**每帧不变量看门狗**（NaN/Inf 坐标与物理速度检测、穿出基岩检测、太空模式地形区块隐藏与清屏黑度回归检测、生存数值边界检测、背包幽灵槽/未知物品检测、负星币检测、帧耗时 p50/p95/p99 与卡顿尖峰统计）、结构化遥测/日志写入与异步截图落盘排空（`DRAIN_FRAMES`）。
  - `src/playtest/sandbox.rs`（`--sandbox-sim <out_dir>`）：**16 阶段全面沙盒游玩模拟**。
  - `src/playtest/playthrough.rs`（`--playthrough-test <out_dir>`）：**34 步双章主线通关 + 6 大真实游玩陷阱 + 边疆公会端到端测试**。
  - `src/save.rs`：新增 `STARFORGE_SAVES_DIR` 环境变量支持，保证所有测试存档完全隔离，不污染玩家真实存档。
- **外部编排与分析 (`tools/`)**：
  - `tools/playtest_lib.py`：进程超时与 panic 监控、无头 Linux 自动 `xvfb-run` 包装、截图质量自动异常检测（全黑帧、纯色/过曝帧、连续冻结重复帧）、自动拼接带状态标签的 `contact_sheet.png`、生成汇总 `diagnostic_report.md` 与 `diagnostic_report.json`。
  - `tools/run_sandbox_sim.py`：组件 1 多配置矩阵运行器（`quick` / `standard` / `full` 或自定义种子/生态/难度/低配降级/旧 LOD/关云）。
  - `tools/run_playthrough_test.py`：组件 2 全流程通关测试运行器，附带 `< 1s` 独立静态进度与防卡死审计（`--audit-only`）。

## 组件 1：全面沙盒游玩模拟测试 (`--sandbox-sim`)

覆盖 16 个真实游玩阶段：

1. **出生与地形落地**：验证出生点位于地表上方、初始物资齐全。
2. **移动、疾跑、边缘慢走、跳跃与喷气背包**：驱动真实键盘输入（`W/Shift/Ctrl/D/Space`），校验水平位移、起跳升空与喷气燃料消耗。
3. **视角切换与矿物扫描**：切换第三人称视角并触发 `C` 键扫描脉冲，验证冷却与标记。
4. **采矿、方块修改与掉落入包**：放置并破坏矿石方块，校验世界数据读写与背包数量增量。
5. **背包操作、装备与外骨骼技能**：校验增删往返、装备穿戴与 `sanitize()`、`Q/B/F` 主动技能触发。
6. **完整工厂电网、自动化、储电与防线**：搭建太阳能、电缆、蓄电池、火力机、矿机、传送带、熔炉、箱子、精炼厂、炮塔与医疗站，真实投料并运行 `factory_system`，校验发电/耗电/满足率、蓄电池充能、熔炉冶炼与拆机退款。
7. **昼夜切换与雷暴天气**：切至深夜并触发雷暴，校验太阳能出力下降与无光照/天穹 NaN。
8. **生存受伤、医疗包、死亡与重生恢复**：验证扣血、`H` 治疗、致死后 `respawn_timer` 完整倒计时与地面复活。
9. **野外生物系统健康度**：校验活跃生物数量未越界（`CRE_CAP` 保护）。
10. **全 UI 面板渲染与快速切换压力测试**：依次打开并渲染 `Inventory`、`Tech`、`Frontier`（5 个分页含星灯复联）、`Codex`、`Achievements`、`Map`、`Photo`、`Lighting`、`Network`、`Pause` 并校验关闭后锁定状态清空。
11. **飞船修复、加注、起飞与大气层飞行**：验证大气层推进、加力爬升与姿态稳定。
12. **太空飞行、脉冲引擎与渲染回归检查**：验证太空模式区块全隐藏、背景黑度、脉冲引擎与坐标有限性。
13. **空间站自动泊入、服务菜单、贸易与机库**：调用 `station::begin_dock`，校验站内面板、交易结算与离站恢复。
14. **跨星系曲速跃迁与档案隔离**：锁定邻域星系并完成 `WarpAnim`，验证 `galaxy_count` 递增、`archives` 落档与 `landed_planet == -1`。
15. **边疆公会边界测试**：验证接单/撤单、**满背包原子回滚保护**（拒绝结算且零物资损失）、以及 64m 生态调查间距规则。
16. **完整存档与读档往返**：触发 `SaveEvent` 并通过 `save::load_world` / `save::load_char` 校验版本、星系计数与星币一致性。

### 运行方式

```bash
cd starforge-bevy

# 快速单场景沙盒测试（含截图与联系表）
python3 tools/run_sandbox_sim.py --matrix quick

# 标准 3 场景矩阵（繁茂/极寒困难/熔火低配仿真）
python3 tools/run_sandbox_sim.py --matrix standard --release

# 完整 6 场景矩阵（含海洋创造、旧 LOD、关云）
python3 tools/run_sandbox_sim.py --matrix full --out target/sandbox-full

# 直接运行底层 Bevy 参数
STARFORGE_SAVES_DIR=target/tmp_saves cargo run --locked -- --sandbox-sim target/sandbox_one --sim-seed 4242 --sim-biome lush
```

## 组件 2：全流程通关测试 (`--playthrough-test`)

专门验证 **34 步双章主线（`q_wake` → `q_colony_online`）** 与 6 类真实通关常见陷阱：

- **静态进度与防卡死审计**：校验 34 步任务物品/方块/科技引用有效性、28 项科技树 DAG 无环可达、93 个配方输入输出有效、30 项边疆委托有效。
- **陷阱 A（第一章中段存读档）**：起飞前落盘并校验 `WorldData` 完整恢复。
- **陷阱 B（提前着陆旗标防跳过）**：进入 `q_explore` 前预置 `newPlanet=true`，断言 `quests.check()` 强制重置该旗标，随后执行真实异星着陆推进。
- **陷阱 C（跨星系跃迁后太空存档保护）**：跃迁抵达新星系后立即在太空存档，验证 `landed_planet == -1` 防止旧星系星球被误认为新星系 0 号星球。
- **陷阱 D（夜间光伏断电与地热/蓄电池兜底）**：放置玄武岩地基 + 地热机 + 蓄电池并在深夜验证电网满足率。
- **陷阱 E（提前击杀海盗重置 + 太空战斗死亡重生）**：验证进入 `q_pirate` 时重置 `pirateDefeated`，并主动触发太空战死亡以验证 `flight_respawn_system` 空间站外复活不卡死主线。
- **陷阱 F（提前点亮殖民重置 + 真实殖民核心周期）**：验证进入 `q_colony_online` 时重置 `colonyOnline`，在真实 16 格 `habitat_floor` + 稳定地热供电下投入 `oxygen_cell`/`medkit`/`biofiber`，等待真实 `factory_system` 完成生产周期并触发 `colonyOnline` 与「第二章完结」播报。
- **边疆公会端到端结算与最终通关存档校验**：完成真实补给交付 + 3 点 ≥64m 生态调查 + 最终存档 `quest_idx >= 34` 往返验证。

### 运行方式

```bash
cd starforge-bevy

# 秒级静态防卡死审计（无需 GPU / 编译）
python3 tools/run_playthrough_test.py --audit-only

# 运行完整 34 步通关与陷阱测试
python3 tools/run_playthrough_test.py --seeds 4242 --difficulties normal

# 多难度 / 多种子通关矩阵
python3 tools/run_playthrough_test.py --seeds 4242,1337 --difficulties normal,hard --release
```

## 输出调试产物说明

每次运行会在目标输出目录生成以下可分析产物：

| 文件 / 目录 | 说明 |
|---|---|
| `screenshots/*.png` | 每个关键阶段、UI 面板与空间切换的实机渲染截图 |
| `contact_sheet.png` | 自动拼接的带帧号、模式与异常标签的截图总览图 |
| `telemetry.jsonl` | 每 10 帧记录的完整玩家/飞船/电网/实体/任务/帧耗时 JSONL 时序数据 |
| `events.log` | 带时间戳与帧号的阶段切换、断言与异常事件日志 |
| `process.log` | 完整引擎 stdout/stderr 与 Rust panic 回溯日志 |
| `checks.json` | 全部命名断言的 `pass / fail / warn` 结构化明细 |
| `summary.json` | 汇总指标（通过率、严重异常数、帧耗时 p50/p95/p99/max、截图清单） |
| `diagnostic_report.md` / `.json` | 多矩阵汇总诊断报告（含失败断言、不变量异常与截图质检告警） |


## v2 增强与真实运行验证记录

### 新增覆盖能力
- **看门狗升级 (`src/playtest/mod.rs`)**：
  - 新增 `velocity_explosion`（星球模式速度 `|v| > 150` 检测）与 `entity_leak`（ECS 实体暴涨检测）。
  - 新增 `telemetry.jsonl` 字段 `entity_count`、`panel_locked`；静态审计新增 `static_expeditions_and_relays`（7 条边疆远征 + 4 座星灯复联站）。
  - 新增 `--sim-fast` / `--sim-res WxH` 与无头 Xvfb 自动窗口聚焦、软件渲染视距/阴影降载，使无 GPU 环境的 Mesa Lavapipe 也能稳定跑完完整流程并截取真实画面。
- **沙盒模拟扩展至 19 阶段 (`src/playtest/sandbox.rs`)**：
  - 第 06 阶段补齐流体网络（`pump` + `pipe` + `tank`）与智能物流分流（`splitter` + `filter`）。
  - 第 13 阶段新增 `ShipSwitchEvent` 车库换船测试。
  - 新增第 16 阶段（地图标记与多星球归档持久化）、第 17 阶段（高频输入 Fuzz / 混沌压力测试）、第 18 阶段（边疆远征 `shelter` + 星灯复联机关交互）、第 19 阶段（完整存读档闭环）。
- **通关测试扩展至 10 类陷阱 A–J (`src/playtest/playthrough.rs`)**：
  - 新增陷阱 G（下游科技前置依赖锁定校验）、陷阱 H（跨星系跃迁后原点地图标记归档校验）、陷阱 I（边疆远征 + 星灯复联交互）、陷阱 J（创造模式隔离保护，确保不会污染生存主线与公会声望）。
- **Python 诊断工具升级 (`tools/playtest_lib.py`)**：
  - 自动注入 `STARFORGE_ASSET_DIR`、自动识别无头 Linux Lavapipe ICD 并附加安全参数。
  - 新增遥测事后分析（实体数区间、星球瞬移跳变检测、最慢阶段 Top 3）及 Bevy ECS / egui 警告提取。

### 真实运行结果摘要（Linux Xvfb + Mesa Lavapipe 实测）
- **Rust 单元测试** (`cargo test --locked --bin starforge-bevy playtest`)：`2 passed; 0 failed`（CLI 解析 + 34 主线 / 28 科技 DAG / 93 配方 / 30 委托 / 7 远征 / 4 星灯静态防卡死审计）。
- **全流程双章节通关实测** (`run_playthrough_test.py --seeds 4242 --difficulties normal`)：**PASS**（`exit=0`，耗时 `199.3s`，`21/21` 检查项全通过，`0` 严重异常，`8/8` 真实截图正常生成，实机完成 34 步主线至「第二章 · 灯火长明」并验证真实殖民核心产出与最终存档）。
- **19 阶段沙盒游玩模拟实测** (`run_sandbox_sim.py --matrix quick`)：`exit=0`，耗时 `377.5s`，**`28/28` 运行时检查项全通过，`0` 严重异常**，生成真实多场景截图与联系表；同时实际捕获到以下真实工程/UI 线索：
  1. **PlanetSwitch 粒子双销毁警告**：`starforge_bevy::particles::particle_system` 在 `visual world epoch 1→2 reason=PlanetSwitch` 同帧尝试 `despawn` 已被星球切换清理的粒子实体，触发 `bevy_ecs::error::handler` 命令错误。
  2. **边疆公会面板 egui Widget ID 抖动**：连续切换边疆公会页签时，日志出现 `Widget rect [[427.0 152.0] - [437.0 230.0]] changed id between passes`。
  3. **低分辨率面板裁剪**：在 `480×270` 极小窗口下，科技树与星灯复联面板下半部分超出视口。
  4. **无头软件渲染说明**：Debian 12 Mesa 22.3.6 Lavapipe 在开启大气层/云层或 `TAA` 时会触发驱动级段错误，且存在每帧 ~80 MB 的软件驱动内存增长；`playtest_lib.py` 已在无头软件渲染下自动附加 `--clouds-off --simulate-low-device --sim-fast` 规避。

## 1080p Multi-Scene Visual & Rendering QA (`--visual-1080p`)

Dedicated high-resolution (`1920x1080`) visual inspection harness designed to catch rendering, lighting, terrain/prop placement, camera/spawn, and UI layout issues across 12 representative scenes and 3 biomes:

- **Lush Planet**: `lush_day_1p`, `lush_day_3p`, `factory_machines` (14-machine cluster), `dusk_sunset`, `night_lightning`
- **UI Overlays**: `ui_tech_tree`, `ui_frontier_relay`
- **Flight / Space / Station**: `atmo_flight`, `space_orbit`, `station_dock`
- **Other Biomes**: `frozen_biome` (seed=1337), `volcanic_biome` (seed=7777), plus optional `desert_biome`

### Running the 1080p Visual QA Suite
```bash
# Default 12-scene batched 1080p run (Lavapipe / headless safe, auto-sets Xvfb 1920x1080x24)
python3 tools/run_visual_1080p.py --out target/playtest_visual_1080p

# Resume an interrupted run
python3 tools/run_visual_1080p.py --resume --out target/playtest_visual_1080p

# On a machine with a real GPU (full graphics, clouds & shadows enabled)
python3 tools/run_visual_1080p.py --full-gfx --no-fast --out target/playtest_visual_1080p

# Direct Rust binary invocation for specific scenes
cargo run --locked -- --visual-1080p target/vis_out --visual-scenes lush_day_1p,factory_machines

# Check water depth, wave continuity and cloud reflections from above the coast
cargo run --locked -- --visual-1080p target/ocean --sim-biome ocean --sim-seed 11 --visual-scenes ocean_overlook,sunlit_coast --climate-on
cargo run --locked -- --visual-1080p target/terrain --sim-biome lush --sim-seed 11 --visual-scenes terrain_overlook,forest_ridge --climate-on

# Capture each remaining biome in a fresh world at a lower viewing angle
for biome in desert frozen volcanic alien crystal fungal ashen amber ferrous murk salt obsidian redmoss hive; do
    cargo run --locked -- --visual-1080p "target/planet-$biome" --sim-biome "$biome" --sim-seed 11 --visual-scenes planet_panorama --climate-on
done
```

These five opt-in landscape scenes hide the HUD, wait 16 frames for terrain
and weather streaming, and use the same daytime lighting. Leave `--sim-fast`
off to preserve shadow maps and the normal view distance. Use a fresh output
directory per biome. The scene name sets the camera, while `--sim-biome`
selects the world at startup. Check the PNG as well as the capture status.

### Origin ecology and settlements

Use a fresh world for the revised terrain generator. From the Bevy crate run

```sh
cargo run --locked -- --visual-1080p target/origin --sim-seed 11 --sim-biome lush --visual-scenes origin_village,origin_ranges,origin_wetlands,origin_market --climate-on
```

Inspect the settlement around X 144, Z 120 for continuous paths and rooflines,
the river bend for consistent water and terrain detail, and the wetland margin
for the transition between reeds, broadleaf trees and dry scrub.

### Expedition gameplay and model checks

Start a new character and world for save version 6. In the Bevy directory run

```sh
python3 tools/forge_fauna.py --check
cargo run --locked -- --visual-1080p target/expedition --sim-seed 11 --sim-biome lush --visual-scenes origin_market,cargo,fauna,littoral,rift --climate-on
```

- The colony and rift use generated terrain. The rift camera looks up from
  X -81, Z 169. Check that the shaft reaches daylight and keeps its bedrock.
- The cargo scene supplies test ingredients. The two animal scenes place
  posed rigs on test platforms for inspection. They bypass natural encounters.
- At normal difficulty, harvest wild grass, reeds or ferns. In the inventory
  select 烹饪 to combine greens and carbon. Middle-click a meal in the bag
  or right-click a selected food stack in the hotbar. Full stats should
  prevent consumption. Save and reload to check the satiety meter.
- A fuelled furnace can process greens, venison, poultry, reef flesh and
  gel individually. The two advanced meals require the portable cooker.
- Wild herds are restricted to lush, ocean and salt worlds. Check skiffs
  above ocean water, and try taking cover from salt shard attacks. Machines
  guarding ruins remain active on hazard worlds. Creative players should
  trigger neither wildlife attacks nor sentinel pursuit.

### Automated Pixel-Level Checks (`tools/playtest_lib.py`)
- Exact resolution verification (`1920x1080`, flags `RES_MISMATCH`)
- Missing-texture / broken-shader magenta pixel detector (`#FF00FF`, flags `MAGENTA_MISSING_TEX`)
- Pure-black / flat-frame / overexposed-highlight detection (`PURE_BLACK_FRAME`, `FLAT_SINGLE_COLOR`, `OVEREXPOSED_CLIPPED`)
- Viewport letterboxing / black-border clipping detector (`BLACK_BORDER_LETTERBOX`)
- Generates `visual_1080p_contact_sheet.png`, `visual_1080p_report.md`, and `visual_1080p_report.json`


## 起源星山系与生态回归

使用版本 7 新世界。在游戏目录运行以下命令，或将场景名拆开分别运行。

```sh
cargo run --release -- --visual-1080p target/earth --sim-seed 11 --sim-biome lush --visual-scenes foothill,summit,divide,massif,karst,larches,redbeds --climate-on
```

- 从山脚和空中查看同一山系。陡坡应露出片麻岩，背风的雪沟与缓坡应有更多积雪。检查轮廓是否有相连的山肩，以及近景和远景交界处是否有裂缝。种子 11 的主峰位于 X −869、Z 376 附近，仰视时检查雪层侧面有无反复出现的泥土色带，俯视时检查雪岩交界是否有零散浅色岩石和暗色薄雪。
- 在 X 779、Z 361 朝西北观察原孤峰所在区域，检查坡面光照以及地形细节切换。切到近处时应保留单格棱角。
- 检查落叶松、红层和峰林的地表种类，跨区块检查树冠是否截断。用创造模式在 Y 255 放灯，保存重进后移除，核对天光和碰撞。
- 执行 `--art-audit` 和 `--texture-audit` 检查材质绑定、透明覆盖率、法线、粗糙度及图集渗色。
- 运行 `cargo test --bin starforge-bevy benchmark_alpine -- --ignored --nocapture`，单独测量种子 11 的雪山、低地和分水岭。每个位置取 3×3 个区块，分别统计生成和构建网格的 9 轮中位数。保持相同构建配置，关闭实机截图进程再测。此项不包含 GPU 上传或渲染。
