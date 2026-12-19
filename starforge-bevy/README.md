# STARFORGE 星穹熔炉 · Bevy (Rust) 移植版

原项目的浏览器 Three.js 版本已归档到 `../legacy-web/`。本目录是当前主线的 **Bevy 0.19（Rust）移植版**：
原生 Windows 可执行文件，保留原作的球面体素星球、采矿建造、背包合成、科技树、生存系统、像素美术，
并已移植**太空飞船、空间站、星系跃迁、任务线、完整工厂电力网、太空战斗与外部 CC0/CC-BY 素材库**。

> 注意：外部飞船、空间站与起源星地球模型因体积较大不包含在 Git 仓库中。
> 基础版可直接运行；缺少这些模型时，飞船、空间站和起源星使用程序化替代外观。
> 如需完整外观，请从本文档下方 `外部模型下载` 中的对应来源页面下载，并按
> `assets/licenses/models-directory-audit.md` 的目录结构解压到
> `assets/models/external/`（地球模型解压到 `assets/models/earth/`），
> 安装后游戏会自动使用对应的 glTF、纹理和动画资源。

## 运行

全面美术提升的待实施规划见 [`docs/art-overhaul/README.md`](docs/art-overhaul/README.md)。方案包含 66 个工作包、约新增 50,000 行 Rust 的预算、24 个验收场景和 132 条风险的预防/修复步骤，供后续 agent 按依赖分阶段执行。风格、色板、尺度与资产 manifest 规范见 [`art/style-guide.md`](art/style-guide.md)。

```powershell
cargo run --release
cargo run -- --smoke   # 冒烟自测：自动建世界 → 地面游玩 → 进入太空 → SMOKE_OK 退出
cargo run -- --play    # 交互式检查：自动开局，鼠标保持可见且不被窗口捕获
```

### 视觉 QA 与诊断工具（真实 CLI）

以下参数均已在当前代码中实现；`--visual-qa` 运行不会写入用户存档或 `saves/settings.json`。

| 参数 | 作用 |
|---|---|
| `--visual-qa` | 运行确定性视觉 QA（默认 S01 材料庭院 / S02 封闭屋 / S06 流式路线），报告写到 `target/visual-qa/<commit7>/...`；K01 同时生成 `<run>-acceptance.json`，把本轮执行结果与发布门槛分开，并显式记录 `pass/fail/skipped/not_run` |
| `--visual-qa-scene S01,S06` | 选择场景；`S01`/`S02`/`S06` 已实现，`B01` 风格/尺度校准架，`B04` PBR 家族庭院（13 家族 × 5 形态，正午/阴天/夕阳/夜灯/室内 9 机位），`D01` 灰卡曝光与通道矩阵（full/no_post/sun_only/ambient_only/probe_stops/probe_zebra 配对帧），`E01` 云壳诊断矩阵 |
| `--visual-qa-seed 1337` `--visual-qa-biome frozen` `--visual-qa-day 0.75` | 固定种子/生态/日时；默认 seed 11、lush、day 0.5 |
| `--visual-qa-route-frames 240` `--visual-qa-run name` `--visual-qa-out dir` | 路线帧数/运行标签/输出根目录 |
| `--visual-qa-no-capture` `--visual-qa-keep-open` | 不抓图（只测链路）/结束后保留窗口 |
| `--art-audit` | 资产清单/缺失/大小写/许可/未引用审计 + B02 材质目录覆盖（未知 tile/未注册 painter/未使用层与冻结指纹），报告写到 `target/art-audit/art-manifest.json` 与 `target/art-audit/material-catalog.json`（清单与规则见 `src/art/` 与 `art/style-guide.md`） |
| `--texture-audit` | B03/B04 纹理与 PBR 生产审计（纯 CPU，不开窗、不碰存档）：`target/art-audit/texture-pipeline.json`、`pbr-families.json` 与 `texture-contact-sheet.bmp`；`--simulate-low-device` 时按低端参考限制给出 `PaddedAtlas` fallback（实际路由由运行时设备能力决定） |
| `--terrain-overlay` | C01 地形覆盖调试视图：近区块（脏块红/正常青）、LOD 分层矩形、legacy far 范围与曲率半径环（默认关闭） |
| `--render-probe off\|false-color\|zebra\|luminance` | D01 HDR 全屏曝光/裁剪诊断（`Core3dSystems::PostProcess`、tonemapping 之前）；只读，不落盘 |
| `--cloud-debug off\|density\|interval\|transmittance\|scattering\|steps\|depth\|light\|faces` | E01 云壳输入/区间/透射/散射诊断视图；只读，不落盘（E01 场景中按机位自动切换） |
| `--climate-on` `--clouds-off` `--legacy-lod` | 只读探测：强制气候开启 / 关闭云 / 切旧 LOD；不落盘 |
| `--simulate-low-device` | 只降不升地仿真低端设备能力，验证画质降级与 fallback |
| `--lod-log` | 每 60 帧打印一次 LOD 统计（目标/常驻/可见/排队/构建毫秒） |

每次运行会在 `visual_qa` 模式额外输出 `*-capabilities.json`（设备能力与降级原因）、
`*-diagnostics.json`（生效设置、生命周期、资源计数与阈值告警）与 `*-rendering.json`（D01 相机/target/
format/通道清单、AA 能力矩阵与 probe 生效状态）；每个场景的 `metrics.json` 还包含
`terrain` 覆盖诊断（near/LOD/far 半径与计数、脏区块、曲率、`input_signature`，见 C01）与
`clouds` 云壳诊断（生效 coverage/density/steps、legacy 云分辨率惰性标记、中心射线 first/far 区间、
密度纹理统计与 debug 状态，见 E01）；`plan_cache` 记录结构计划缓存命中/未命中/淘汰与容量
（有界缓存，淘汰后按同一种子重建相同计划，见 G01）；run summary 还记录 B02 材质目录
`catalog_version` 与 `catalog_id_fingerprint`/`catalog_face_fingerprint`（换贴图顺序不改方块/存档 ID 的冻结指纹）；
`*-capabilities.json` 记录 B03 `texture_route`（array/padded/classic 与拒绝原因）与 `surface_compression`。

素材根目录固定为可执行文件旁的 `assets/`；测试或冷安装检查可用环境变量
`STARFORGE_ASSET_DIR` 指向隔离目录。启动时会区分两种素材路径并打印一行摘要：

- **最小素材路径**：仅使用仓库内自带资产（Kenney/Quaternius 模型、程序化贴图、内嵌音频）即可启动并完成地面与起飞流程；缺少下载模型时，飞船使用程序化船体，空间站使用与碰撞区域一致的程序化站体，起源星使用程序化贴图球。
- **完整素材路径**：额外存在下载的 `assets/models/external/` 与 `assets/models/earth/` 时自动使用外部飞船/空间站/地球模型，无需改配置。

发布后的可执行文件必须与资源目录放在同一目录层级：

```text
starforge-bevy.exe
assets/
  models/
  shaders/
```

程序会固定从 `starforge-bevy.exe` 所在目录的 `assets/` 读取模型、纹理、动画和着色器，
不依赖启动时的当前工作目录。外部飞船/空间站/地球模型也必须放在该目录下的
`assets/models/external/`（地球模型为 `assets/models/earth/`）；模型下载和目录映射见本文档的“外部模型下载”及 `CREDITS.md`。

首次构建需编译全部依赖（约 10~30 分钟，取决于机器）。请使用当前 Rust stable 工具链。

## GitHub 自动发布

Windows x64 版本由 GitHub Actions 在推送 `v*` 版本标签后自动构建并发布。
下载 ZIP 后完整解压，直接运行包内的 `starforge-bevy.exe`。
版本校验、预发布、手动重跑及素材打包规则见 [`RELEASING.md`](RELEASING.md)。

## 操作

### 地面（星球）

| 键位 | 功能 |
|---|---|
| `W A S D` | 移动 |
| `Shift` | 疾跑 |
| `空格` | 跳跃（落地前 150 ms 可预按，离开边缘后 120 ms 内仍可跳）/ 长按喷气背包 / 水中上浮 |
| `V` | 地面切换视角；`Ctrl+V` 保留给蓝图粘贴 |
| `鼠标左键` | 采矿激光（选中 0 号槽） |
| `鼠标右键` | 放置方块 / 机器（带虚影预览） |
| `R` / `Shift+R` | 旋转放置朝向 / 恢复跟随视角 |
| `滚轮` / `0~9` | 切换快捷栏（`0` = 激光） |
| `E` | 交互（机器 / 飞船 / 村庄村民 / 自动充能） |
| `G` | 丢出手中物品（`Shift+G` 整组） |
| `C` | 扫描（脉冲 + 矿物标记，范围随科技 24/48/80，6s 冷却） |
| `Tab` | 背包与合成（左键取放/右键拆半/Shift 快速移动/垃圾桶/整理/充能，Shift+点击合成 ×5） |
| `T` | 科技树 |
| `L` | 边疆公会：补给委托 / 远征故事 / 生态图鉴 / 里程碑（地面、飞船和空间站均可使用） |
| `M` | 星球全息地图（标记增删/全星系显示/信标与 POI 图钉） |
| `K` | 星际图鉴（方块/物品/生态/生物/机器收录，每 5 项奖励研究数据） |
| `J` | 成就面板（40+ 项长期目标与统计） |
| `N` | 小地图显示 / 隐藏（地面） |
| `Q` | 冲刺（需研究「机动外骨骼」） |
| `X` | 护盾冲击波（需研究「护盾爆发器」） |
| `Z` | 应急供氧：护盾换氧气（需研究「应急氧气回收」） |
| `H` | 使用医疗包 |
| `B` / `F` | 战术夜视 / 头灯（需研究「战术目镜」） |
| `F2` | 摄影模式（自由环绕镜头、滤镜、电影黑边、保存截图到 `screenshots/`） |
| `Ctrl+C` / `Ctrl+V` | 复制 / 粘贴机器蓝图（对准机器复制 5×5 范围，粘贴近旁消耗对应物品） |
| `[` / `]` | 旋转蓝图朝向 |
| `P` | 创造物品库（创造模式） |
| `O` | Bevy 原生联机（创建主机 / 加入 / 聊天 / 在线列表） |
| `F5` | 快速存档 |
| `Esc` | 关闭面板 / 系统菜单（设置 / 保存 / 返回主菜单） |

### 飞船

| 键位 | 功能 |
|---|---|
| `E`（近飞船） | 检查 / 修复 / 登船 |
| `W`（舱内） | 点火起飞（需发射燃料，或停在发射平台上） |
| `W/S`（飞行） | 油门 / 刹车 |
| `Shift` | 加力 |
| `A/D` | 滚转 |
| `鼠标` | 转向 |
| `鼠标左键`（太空） | 武器开火（双发弹道，可击碎小行星/击毁访客船） |
| `E`（大气中） | 就地降落 |
| `J`（太空） | 脉冲引擎（消耗氚，冲刺至 900 u/s） |
| `C`（太空） | 扫描（最近天体距离） |
| `M`（太空） | 星系地图（锁定目标星系，脉冲冲刺对准即自动跃迁，需曲率电池） |
| `F`（飞行） | 第一人称 / 第三人称镜头切换 |
| `滚轮`（第三人称） | 镜头距离缩放（6~60） |
| `鼠标右键`（飞行，按住） | 自由环视（只转镜头，不改变飞船航向） |
| `N`（太空/停泊） | 打开换船电脑 |
| `E`（太空） | 靠近星球无缝再入；靠近空间站顶部自动停泊 |

### 空间站

| 键位 | 功能 |
|---|---|
| `W`（停泊） | 离站 |
| `E`（停泊） | 打开空间站服务（贸易终端 / 买船中心 / 换船电脑） |
| `N`（太空/停泊） | 打开换船电脑 |

## 已移植（相对原版）

### 新增：边疆公会内容扩展

按 **L** 打开探索终端，或从空间站服务菜单进入。新角色和旧存档均可直接使用。

- **30 种循环补给委托**：6 个委托方、5 级公会声望，从求生补给到精密制造、医疗救援、殖民与曲率航行。最多同时接 3 单，接受后的需求固定，交付后刷新；科技不足的成品订单不会提前出现。
- **7 条远征、28 个阶段**：《长夜里的灯》《沉默的流水线》《无人应答的频率》《群星的颜色》《遗迹的回声》《第二个家园》《风中邮局》。新路线从见习级开放：下船按 C 在同一星球测向，完成首发业务后可为补给委托选择信用点或研究数据加成。
- **16 种生态调查**：地面按 C，在同一生态获取 3 处调查记录；同一星球的调查点两两至少相距 64m，也可跨星球采样。提交对应实物样本后获得研究数据、信用点和声望，并归档调查成果。
- **13 个一次性里程碑**：供应链、生态图鉴、远征、航路防卫、遗迹、跃迁与殖民均有长期目标和手动领取的奖励。原有六线目标保留，完成全部七线可领取「七封来信」。
- **可持续的村庄委托**：完成后可以继续接取新需求，每次额外增加 4 点公会声望，HUD 隐藏已完成订单。
- **完整持久化和奖励保护**：接受的订单、远征阶段、调查点、已领取奖励和计数保存到世界存档，跨星球/星系保留。交付仅扣角色背包；背包无空间容纳奖励时整笔交易取消，物资和进度均保留。创造模式可浏览，奖励仅在生存模式结算。

入门建议：先接一份现有资源能完成的补给单，开启《长夜里的灯》，带上氧气与钠，在三处不同位置按 C 调查起始生态。委托所得研究数据可以用于现有科技树；更高的公会声望会解锁后续远征与高级订单。详细设计与检查记录见 [FRONTIER_EXPANSION.md](FRONTIER_EXPANSION.md)。

### 新增：沉浸感与表现升级

- **程序化实时音乐**：内嵌实时合成器（PolyBLEP 振荡器、滤波器、FM 铃声、Karplus-Strong 拨弦、鼓组、延时/混响/合唱、限幅器），音乐随场景无缝交叉淡入淡出——主菜单、每颗星球（按生态选择调式与配器）、洞穴、太空、空间站、曲率跃迁各有独立音景；战斗强度、血量/危险度、昼夜、曲率飞行实时驱动配器与心跳脉冲，探索/研究/扫描/跃迁均有一击式动机点缀。零音频文件、零内存音频缓冲。
- **环境氛围声**：风、洞穴滴水、海浪、火山轰鸣、森林鸟鸣与夜晚虫鸣均为实时合成，按生态/洞穴/昼夜交叉淡入淡出；雨声沿用原有气候系统。
- **天气事件**：雷暴（闪电照亮天空、雷声、近距落雷伤害与屏幕闪光）、极光（夜间的流动光带）、沙暴（能见度与雾压变化）、流星雨（陨石坠落留下金属矿）。
- **体素环境光遮蔽（AO）**：逐顶点采样邻域方块，堆叠结构拥有真实接触阴影，画面立体感显著提升。
- **粒子系统**：脚步（按草/沙/雪/金属/水/岩浆/异星材质）、落地扬尘、喷气尾焰、飞船双引擎喷流、再入火花、采矿火花、机器烟雾/蒸汽/电火花、治疗、护盾、爆炸、水花、雨点飞溅等 20+ 预设；全部按风格缓存材质，上限保护。
- **镜头手感**：基于创伤的屏幕震动（开火/受伤/爆炸/雷击/降落/跃迁）、第一人称头部摇曳、落地下沉、冲刺 FOV、横移侧倾、第三人称弹簧跟随与地形防穿模、飞船镜头惯性平滑、第三人称换镜不瞬移。
- **屏幕反馈**：受伤红晕与低血量心跳暗角、受击方向指示、水下/高温/严寒/毒素/辐射/磁暴色调、雷击白闪、治疗/护盾/发现/升级闪光、夜视绿色画面增益（**拾取与挖掘不会整屏闪烁**：挖掘火花按触击节奏释放，方块破碎只保留碎片）。
- **生物行为**：兽群聚集、夜间休息、被疾跑玩家惊扰、按体型区分的叫声（愤怒时低吼）、行走扬尘；小地图实时显示野兽、机器、停泊飞船与朝向。
- **工厂可视化**：熔炉/燃烧器黑烟与火星、反应堆蒸汽、装配机工作火花、矿机钻击火花、太阳能反光、医疗舱治疗光雾、地热蒸汽、水泵气泡、殖民核心脉冲、按负载点亮的机器灯光池，以及传送带上随物品移动的货物方块。
- **边疆与成长扩展**：新增科技分支「机动外骨骼 / 战术目镜 / 护盾爆发器 / 应急氧气回收」以及对应技能；星际图鉴（K）与 40+ 成就（J），解锁即奖励信用点/研究数据并播放音乐动机。
- **上手引导**：首次情境提示（移动/采矿/合成/扫描/夜晚/飞船/太空/图鉴）与随状态变化的常驻小提示。
- **摄影模式（F2）**：暂停 HUD 的自由环绕镜头、距离/视野/仰角滑块、5 种滤镜、电影黑边与一键截图。
- **机器蓝图**：对准机器 `Ctrl+C` 复制 5×5 范围内的全部机器，`[`/`]` 旋转，`Ctrl+V` 消耗背包中对应物品粘贴建造。

### 原有主线系统

- **球面体素星球**：16×16×96 区块流式加载；16 种生态的全部地形公式、洞穴（5 种）、矿脉（6 种）、树木/巨菌、村庄与遗迹（3 种）、浮空岛；
- **星球连续曲率**：`assets/shaders/planet_curvature.wgsl`（主通道与 prepass 共享）按 `planet_scale` 的局部星球半径 16384、曲率平坦半径 256 → 完全弯曲半径 1500 渐变弯曲远景地形，与球面轨道视角衔接；水面波浪、发光方块与 NMS 式扫描脉冲由地形扩展材质（TerrainExtension）提供；
- **像素美术**：62 张 16×16 程序化方块贴图中重绘了 52 张，保留原图集编号；物品图标使用最近邻采样。地形按表面生成法线、粗糙度、金属度与发光遮罩；
- **工厂反馈**：25 种机器使用共享近远景模型；近处可观察运动部件、传送带货物、路由和状态灯。地面灯具与天然发光体共用 6 个局部光源，低、中、高档分别最多为 0、1、2 个附近灯具开启阴影；
- **玩家控制与生存**：六维状态、无条件氧气消耗、生态危险、危险低值警报、熔岩灼烧、充能、死亡重生、摔落伤害；
- **采矿与建造**：硬度→挖掘时间、掉率难度倍率、掉落物磁吸与同类合并（上限 90）、拆机内容退款、上方植物连带掉落、方块与机器放置、「需要采矿激光」提示；
- **完整工厂电力网**：太阳能、风力、火力、核能与地热发电；电缆组成独立局部电网，工业蓄电池自动充放电；装配、精炼、采矿、医疗、流体泵、殖民核心和炮塔按实际工况耗电，并在 HUD 显示满足率；
- **自动化与物流**：传送带转弯并向机器投料，智能分流器轮转出口，筛选分流器按物品分线；管道、储液罐和流体泵组成定向流体网络；另有伐木机器人（扫描→伐木→送货）、收集点、标记方块和免燃料起飞的发射平台；
- **殖民与防务闭环**：殖民核心扫描周围舱室规模，消耗压缩氧气瓶、医疗包与生物纤维，在稳定供电下周期产出研究数据和信用点；自动防御炮塔以 24 格射程保护基地，主动攻击遗迹守卫，并只反击已敌对的本地生物；
- **内容/背包/合成/科技**：87 种方块、114 种物品、93 个配方与 24 节点科技树；36 格背包支持取放、合并、拆半、Shift 快速移动、整理和物品提示，研究计时、完成播报与进度均可持久化；
- **太空飞船**：CC-BY-4.0 外部 glTF 飞船模型（等级差异化 C/B/A/S，含材质、纹理和动画）、登船/下船、燃料加注、大气层飞行（经纬环绕、地形碰撞细分步进防高速穿墙、转向侧倾压弯、再入俯冲保护、冲出大气交棒）、太空飞行（姿态/滚转/脉冲引擎/氚消耗）、恒星高温危险、**小行星群（GLB 陨石，可击碎掉落氚/金）**；
- **太空战斗**：鼠标左键双发激光弹道、武器威力随等级（C1/B1/A2/S4）、高速线段碰撞、**访客船队巡航/进站/停靠/离站 + 可击毁（战利品直入货仓 + 信用点，35-65s 补员）**，站体遇袭会升起护盾并封闭泊入通道；
- **无缝换系**：体素 ↔ 球面坐标精确互逆映射（有往返测试），大气层 ⇄ 太空零传送；**多星球**：同星系多星球再入，星球档案（建筑/机器/区块改动/地图标记）随离开归档、返回恢复；跨星系档案（`galaxyArchives`）；
- **空间站**：靠近站顶即自动悬停泊入（无需进机库/强制落地）、按模型实际包围盒的逐网格碰撞（镂空区域可穿越）、停泊后 `E` 打开服务菜单（贸易终端 / 买船中心 / 换船电脑）、`N` 键快捷换船、游商船停靠休息（不再对话卖船）、太空访客船停靠休息后离站；
- **星系与曲率跃迁**：初始星系 5 行星 + 空间站；随机星系生成（4~7 颗星球、市场波动、站体与星球分离校验）；可交互的旋转 3D 投影星图（55 邻域 + 已到访标记 + 回家锁定）、脉冲冲刺自动跃迁、180 条发光曲速星线与动态拉伸、抵达新星系（跨星系标记随档案换档）；
- **34 步双章主线任务线**：采集/合成/放置/研究/事件全类型推进，从求生、自动化和跃迁延伸到智能物流、外骨骼、深空海盗、殖民核心与基地防线；含任务日志 HUD、奖励 ₪ 与村庄支线委托；
- **星球全息地图（M）**：2D 全景地图（村庄/遗迹/信标/飞船/玩家箭头）、点击添加标记（名称/全星系显示）、标记列表（切换范围/删除）、存档持久化；
- **捏人**：主菜单角色创建（肤色/发型/发色/制服/饰条/裤装/靴子/目镜/头盔，🎲 随机），外观随存档；原创体素 NPC，含五种岗位服饰、道具、骨骼式层级待机/行走动作；
- **像素风低分辨率渲染模式**：经典图集、640×360 渲染目标和最近邻全屏放大（暂停设置中开启，重启生效）；
- **存档**：人物/世界分离 JSON（`saves/`），含外观/装备/飞船/机库/任务进度/旗标/动态市价/星系种子/太空船状态/**地图标记/跃迁锁定/放置计数/研究进度/机器库存与殖民统计/跨星系档案**；
- **Bevy 原生联机（O）**：内置权威 UDP 主机，无外部服务器依赖；同世界指纹校验、最多 32 人、玩家位置/状态插值、聊天与在线列表、方块及机器放置增量、迟加入增量回放、输入边界与超时校验。协议仅服务 Bevy 版，不兼容旧版 Node.js；
- **昼夜与气候**：480s 昼夜周期、16 种生态独立天气（雨/雪/灰烬/孢子等粒子）、生态化高空云团、太空可见的行星云层，云层和天气可在设置中独立关闭；**Minecraft 风格生物系统**（24m 兽群网格确定性生成 + 密度上限 16、24–128m 生成环带、>128m 卸载/<96m 重载、被杀生物永久消失、兽群与格子掩码随存档/跨星系档案持久化；淡入淡出 + 散步/休息状态机 + 行走摇摆/弹跳/呼吸/受击程序化动画）、**Sonniss GDC 2026 音效库（32 条 WAV，含雨声/引擎/喷气/爆炸/扫描/UI 全套；脚步沿用迁移前音效 + 主音量控制）**；
- **星球 LOD**：普通加载优先准备着陆点周围最多五环，进度按区块生成与网格完成数计算。游玩中近身区块优先保障碰撞，外围异步生成，远景按实际覆盖范围退让；出大气层时地形淡出、星球球面淡入。星球贴图采样真实体素地形（512×1024 线性过滤）。

## 外部素材（全部可免费商用）

### 外部模型下载

外部飞船、空间站与起源星地球模型因体积较大不随 Git 仓库分发。请从下表对应的来源页面下载模型压缩包，解压后保留 `scene.gltf`、`scene.bin`、`textures/` 和 `license.txt`，并放入 `assets/models/external/` 下对应目录（地球模型解压到 `assets/models/earth/`）。完整 URL、作者署名和目录映射见 `CREDITS.md` 与 `assets/licenses/models-directory-audit.md`。

| 目录 | 来源 |
|---|---|
| `assets/models/earth/` | [Earth（起源星）](https://sketchfab.com/3d-models/earth-4de1bcbd22a444abb4f089b9b78ec96a) |
| `assets/models/external/ships/space_ship_b/` | [Space Ship B](https://sketchfab.com/3d-models/space-ship-356a3acb00164c698d657146caa5ebf3) |
| `assets/models/external/ships/space_ship_c/` | [Space Ship C](https://sketchfab.com/3d-models/space-ship-63ce372c1aa843e98bf1548109e055d8) |
| `assets/models/external/ships/space_ship_torb/` | [Space Ship “Torb”](https://sketchfab.com/3d-models/space-ship-torb-fb9cac9500d147528b6cdef8385cf926) |
| `assets/models/external/ships/supermatic_sky_cruiser/` | [Supermatic Sky Cruiser](https://sketchfab.com/3d-models/supermatic-sky-cruiser-d8e0d3253dfa45479f7637d3cff32c4c) |
| `assets/models/external/ships/unsa_destroyer/` | [UNSA Destroyer](https://sketchfab.com/3d-models/unsa-destroyer-spaceship-0fd8c6ecd9374392a1ed900e82d7417d) |
| `assets/models/external/stations/space_station/` | [Space Station](https://sketchfab.com/3d-models/space-station-0da4a24e7edd49159737675ffcc06228) |
| `assets/models/external/stations/space_station_3/` | [Space Station 3](https://sketchfab.com/3d-models/space-station-3-a7a6ad10261149cab31aa394bfcf8940) |
| `assets/models/external/stations/space_station_4/` | [Space Station 4](https://sketchfab.com/3d-models/space-station-4-cf80075368174bf9895f4fd266cf17e3) |
| `assets/models/external/stations/helveta/` | [HelVeta Space Battle Ship](https://sketchfab.com/3d-models/helveta-space-battle-ship-b743d59343834ec593aa6c2c02bf8473) |

| 素材 | 来源 | 许可 |
|---|---|---|
| 音效（assets/audio/，32 条 Sonniss WAV + 1 条旧版脚步 OGG） | Sonniss GDC 2026 Game Audio Bundle + Kenney Sci-Fi Sounds | Sonniss GDC Game Audio License + CC0 |
| 随仓库提供的飞船/宇航员/陨石模型 | Kenney Space Kit | CC0 1.0 |
| 外部飞船/空间站模型 | Sketchfab（作者见 `CREDITS.md`） | CC-BY-4.0，必须署名 |
| 起源星地球模型（assets/models/earth/） | Sketchfab（作者：SebastianSosnowski） | CC-BY-4.0，必须署名 |
| 旧 NPC 角色模型（冒险者 5 款） | KayKit Character Pack: Adventurers（保留备用，当前未实例化） | CC0 |
| 遗迹守卫（骷髅） | KayKit Character Pack: Skeletons | CC0 |
| 生物模型（羊驼/鹿/狐/狼，带骨骼动画） | Quaternius Ultimate Animated Animal Pack | CC0 1.0 |

完整登记与署名要求见 **`CREDITS.md`**，许可证原文在 `assets/licenses/`。

## 迁移状态

核心玩法与最后一轮缺口已完成迁移：原生联机、生态天气与云层、访客泊站、空间站护盾、交互式星图和曲速星线均由 Bevy/Rust 实现。旧 Three.js/Node.js 版本只在 `../legacy-web/` 中归档，不参与新版本运行。

## 技术栈

- [Bevy 0.19](https://bevy.org)（MIT/Apache-2.0）—— ECS、PBR、窗口、音频、GLB 场景；
- [bevy_egui 0.41](https://crates.io/crates/bevy_egui)（MIT/Apache-2.0）—— UI；
- [rodio](https://crates.io/crates/rodio)（MIT/Apache-2.0）—— 自定义 `Decodable` 音频源，程序化音乐/氛围直接流式合成进 Bevy 音频混音器；
- 自定义 `ExtendedMaterial<StandardMaterial, TerrainExtension>` 顶点着色器：曲率弯曲/水面波浪/发光/扫描脉冲；
- 程序化噪声（复刻原版 mulberry32 / 2D Perlin / 3D 值噪声，含 JS 黄金值回归测试）；
- 体素网格逐顶点环境光遮蔽与 PolyBLEP/Freeverb 等实时音频算法；
- 字体：[Noto Sans SC](https://github.com/google/fonts)（SIL OFL 1.1，`assets/fonts/`）。

## 测试

```powershell
cargo test --locked --all-targets --all-features
cargo clippy --locked --all-targets --all-features -- -D warnings
```

## 目录结构

```
src/
├── main.rs         # 薄入口：模块声明与 `app::run()`；状态机流程（菜单/加载/保存/星球切换/光标）
├── app.rs          # 单一插件装配、启动参数解析、素材装配（最小/完整路径）、启动相机
├── visual/         # 视觉契约与基础设施：VisualFrame、CelestialLighting、能力/画质、生命周期、设置、统一诊断
├── visual_qa/      # 确定性视觉 QA 场景（S01/S02/S06）、manifest/metrics/diagnostics 报告
├── data.rs         # 方块/物品/配方/科技/生态 + 任务线/贸易/飞船等级/星系生成（data.js 1:1）
├── world.rs        # 地形生成、区块、网格（含环境光遮蔽）、射线、RLE、远景地形
├── structures/     # G01 稳定结构计划/随机流/AABB 查询与有界缓存（diag 见 plan/query）
├── player.rs       # 移动/液体/喷气背包/采矿激光/放置/快捷栏/生存/镜头
├── textures.rs     # 方块贴图 + 物品图标
├── materials.rs    # 地形扩展材质 + 曲率 uniform + 灯池（跟随灯块）
├── network.rs      # Bevy 原生 UDP 主机/客户端、聊天、玩家与体素增量同步
├── daynight.rs     # 昼夜循环、星空、太阳
├── weather/        # mod.rs 16 生态天气/云壳/太空云；diag.rs E01 射线区间与调试视图
├── storms.rs       # 雷暴/极光/沙暴/流星雨事件
├── creatures.rs    # 生物（GLB 模型）+ 遗迹守卫 + 掉落物
├── wildlife.rs     # 兽群聚集/夜息/惊扰/叫声/足迹
├── factory.rs      # 局部电网 + 物流/流体网络 + 全部机器 + 殖民核心/自动炮塔
├── machine_fx.rs   # 机器烟雾/灯光/钻击火花/传送带货物可视化
├── space.rs        # 太空飞行/大气层飞行/曲速跃迁/星系/星球换系/太空战斗/访客舰队
├── station.rs      # 空间站泊入/站内行走/贸易/购船
├── quests.rs       # 34 步双章任务线 + 村庄支线
├── frontier.rs     # 30 种委托 / 28 阶段远征 / 16 种调查 / 13 个里程碑 / 原子结算
├── frontier_ui.rs  # 边疆公会四页终端，L 键与空间站入口
├── char.rs         # 捏人外观 + 原创体素 NPC 与层级骨骼动作
├── inventory.rs    # 背包
├── suit.rs         # 外骨骼主动技能（冲刺/护盾冲击/应急供氧/夜视/头灯）
├── codex.rs        # 星际图鉴 + 奖励 + 持久化
├── achievements.rs # 统计与 40+ 成就 + 面板
├── tutorial.rs     # 情境引导与常驻提示
├── minimap.rs      # 地面小地图（缓存地表贴图 + 实体标记）
├── photo.rs        # 摄影模式（滤镜/黑边/截图）
├── particles.rs    # 通用粒子框架与 20+ 视觉预设
├── feedback.rs     # 方块碎裂/闪光等共享反馈
├── camera_fx.rs    # 屏幕震动/头部摇曳/落地下沉/冲刺 FOV/横滚
├── screen_fx.rs    # 全屏色调/暗角/受击方向/事件闪光
├── tween.rs        # 缓动/弹簧/平滑阻尼/噪声
├── music/
│   ├── mod.rs      # 音乐/氛围资产、导演系统、Bevy 集成
│   ├── dsp.rs      # 振荡器/滤波/包络/延时/混响/鼓组/拨弦
│   ├── theory.rs   # 调式/和弦/进行/鼓型/琶音
│   ├── engine.rs   # 自适应编曲引擎与实时合成
│   └── ambience.rs # 风/洞穴/海浪/火山/森林氛围合成
├── ui.rs           # egui HUD / 背包 / 科技树 / 机器面板 / 贸易 / 车库 / 星系图 / 星球地图 / 菜单
├── audio.rs        # Sonniss GDC 2026 音效库 + 迁移前脚步音效（内嵌 + 主音量）
├── save.rs         # 人物/世界 JSON 存档（含太空状态/标记/档案）
├── lod.rs          # 层级体素远景
├── planet_scale.rs # 星球尺度/大气交接
├── schedule.rs     # GameSet 调度契约与共享模式判定
├── terrain/        # C01 地形覆盖诊断（diag.rs）与 LOD/曲率/脏块调试覆盖层（overlay.rs）
├── art/            # B01 资产 manifest/审计（manifest.rs）、色板与尺度锚点（style.rs）
└── rng.rs          # mulberry32 / Perlin / 值噪声（含黄金值测试）
art/
└── style-guide.md  # B01 风格/色彩/尺度/manifest 规范（ART_STYLE_VERSION=1）
assets/
├── audio/          # 32 条 Sonniss GDC 2026 WAV + 迁移前 step.ogg
├── models/         # 仓库内模型；external/ 外部大模型需按上文下载
├── licenses/       # 第三方许可证原文
├── fonts/NotoSansSC.ttf
└── shaders/        # cloud_shell.wgsl、planet_curvature{,_prepass}.wgsl、visual/exposure_probe.wgsl（D01）
```

## 许可

本项目代码 [MIT](LICENSE)（沿用原项目许可）；外部素材许可见 `CREDITS.md` 与 `assets/licenses/`；
体积云为仓库内自研实现：`assets/shaders/cloud_shell.wgsl` + `weather/mod.rs::CloudShellMaterial`（192×32×192 密度场、HG 相函数、深度截断、预乘 alpha；`--cloud-debug` 可查看密度/区间/透射/散射等诊断视图），不依赖外部 vendored 云库；
Noto Sans SC 字体按 [SIL Open Font License 1.1](https://scripts.sil.org/OFL) 分发。
