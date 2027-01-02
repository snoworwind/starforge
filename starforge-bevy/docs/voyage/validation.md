# Voyage 飞行验证记录

[飞控指南与复测命令](afcs.md) · [轨道模型](orbital.md) · [舰体参数](vehicle.md)

通过 Rust 测试程序调用游戏中的飞控、推进、积分和地形接触代码。连续飞行测试使用固定起始 UTC 1798790400 和指定地点，按仿真秒记录。控制器每个子步重新计算，测试加快仿真以缩短等待。轨道量采用天体中心惯性系，地面速度扣除地表自转。下列数值只适用于这些起始条件，轨道预报与游戏积分共用动力学，不构成独立天文星历校验。

## 地球基准

|项目|实测|
|---|---|
|400 km 圆轨道|7672.59859 m/s，5544.85514 s，约 92.414 分钟|
|惯性系静止释放 10 s|下降 434.7219 m，末速 86.9462 m/s|
|相对旋转地表静止释放 10 s|30、60、144 FPS 均下降 433.318828 m|
|无推力传播 10 圈|半径变化 −0.43887 m，128 与 512 步每圈末位置差 0.06312 m|
|10 圈瞬时二体比能与角动量相对变化|2.46 × 10⁻⁸ 和 1.23 × 10⁻⁸|
|120 s 不同请求倍率|1× 至 1,000,000× 各档相对基准的末位置差均小于 1 mm。安全限速仍生效|
|有限时长点火与预测|末位置差 0.549 m，速度差 0.0438 m/s|

两次自由落体的初始切向速度不同。十圈数据包含其他天体摄动，半径变化不能全部归为数值误差。

## 四舰地表起飞与入轨

地球默认起点、满奇异物质、空货舱、目标高度 400 km、轨道倾角 0.9 rad、目标偏心率 0。以 1×、60 Hz 物理步长运行，每 0.1 秒检查一次。旧版为 `996f00b`。表内时间单位为秒。

|舰型|旧版|经济|标准|极限|
|---|---:|---:|---:|---:|
|Striker|1226.8|710.8|406.1|236.7|
|Dispatcher|1219.1|930.1|576.0|282.6|
|Insurgent|1220.6|687.0|389.0|225.7|
|Prospector|1221.8|1282.5|707.3|301.3|

|舰型|档位|到达 100 km 用时 s|奇异物质消耗百分点|峰值动压 kPa|峰值过载 g|入轨偏心率|
|---|---|---:|---:|---:|---:|---:|
|Striker|经济|226.1|0|18.3|1.78|0.000012|
|Striker|标准|141.2|0|33.2|3.77|0.000005|
|Striker|极限|78.5|0|63.2|10.71|0.000005|
|Dispatcher|经济|332.4|0|17.2|1.29|0.000012|
|Dispatcher|标准|207.4|0|17.1|2.01|0.000006|
|Dispatcher|极限|81.0|0|62.1|6.51|0.000003|
|Insurgent|经济|209.6|0|18.4|1.84|0.000012|
|Insurgent|标准|130.9|0|33.8|3.77|0.000004|
|Insurgent|极限|75.6|0|64.6|10.75|0.000004|
|Prospector|经济|471.7|0|12.6|1.13|0.000012|
|Prospector|标准|252.7|0|12.4|1.60|0.000012|
|Prospector|极限|85.4|0|56.3|5.31|0.000002|

复测用 `cargo test voyage::dynamics::tests::profile_ -- --ignored --nocapture`。其中 `profile_roundtrips` 与常规测试 `fleet` 覆盖三档的起飞、入轨和返航，允许时间加速，检查接地和距起点小于 600 m。上述表格仅统计常速入轨。

`autopilot_replays_as_actuator_commands` 从 400 km 圆轨道发起升轨，每档连续 120 步把飞控的推力和转向指令交给独立复制的同一套推进及轨道模型，逐步比对位置、速度、姿态、角速度、奇异物质和热指标。另验证零奇异物质也能维持曲率驱动。此测试检查飞控有无绕过积分，不能证明动力学模型本身精确。

下方索引保留 V5 历史测量数据。

## 逐项复测索引

测试名可作为 `cargo test` 的筛选参数。未单独说明的测试都位于 `voyage::` 下。

|编号|场景与用例|测量或范围|
|---|---|---|
|1–3|orbital::tests::earth_400km_elements_coast_and_unpowered_fall 和 dynamics::tests::freefall|见地球基准|
|4、11|dynamics::tests::fleet|见四舰表，入轨检查偏心率和近地点|
|5–7|dynamics::tests::lunar 和 lambert_flight|连续动力航程地表到月面 20295.3 s，返程 23425.9 s。另测 Lambert 航程月球捕获，末高度约 109.46 km。两种航程独立计时|
|8|dynamics::tests::mars|545051.3 s 后捕获，轨道高度约 213.54 km，偏心率小于 0.001|
|9|dynamics::tests::jovian|木星至木卫二 26509.4 s，再至木卫三 40006.3 s。检查两次捕获的参考天体和偏心率。另测 earth_to_jupiter，地表到木星捕获 1261781.9 s，轨道高度 16079.53 km|
|10|orbital::tests::moving_jupiter_changes_heliocentric_speed_on_unpowered_flyby|无动力掠过木星，转角 116.1669°，日心速率从 9386.29 增至 27570.67 m/s|
|12–13|vehicle::tests、handling::tests 和 dynamics::tests::hover_and_agl|阻力、热、悬停、地形跟随和关闭动力后的下降。设定 500 m 和 60 m/s，实测 500.000 m 和 60.000 m/s，地面支架承担接触力|
|14|tests::flight_tests、boarding::eva、tests::aboard|离座、舱内走动、出舱和回收分项验证。未安排一次覆盖整段地月航行的真人舱外操作|
|15–16|dynamics::tests::warp 和 finite_burn|见地球基准。有限推力与理想瞬时节点有偏差|
|17|dynamics::tests::lunar、journal 和 tests::start_in_sol_resume_and_return_to_pixel_space|转移途中用游戏存档接口写入临时文件，重新读取，重建飞行控制状态并继续航行。没有在同一次自动航行中强制终止操作系统进程|
|18|squad::tests::room_epoch_and_soi_velocity_are_one_ordered_snapshot、squad::passengers|时钟、参考系、惯性速度和多人同舰。本机 UDP 回环，未覆盖跨公网延迟|
|19|tests::expedition_chart_approach_eva_sample_reboard_and_return、hud、missions、terrain|跃迁、球形地图、任务与地面交互的自动化回归。默认忽略的离线地形与 EVA 审计不计入通过数|
|20|dynamics::tests::freefall|三种帧率的位置差小于 1 mm，仅验证相同物理时间和初态|

## 截图来源

入轨、地月转移与月面下降从测试输出的真实航程日志读取。轨道图、飞行计算机和座舱使用同一近地轨道记录。再入使用单独的 entry 高速试航场景。软件 Vulkan 渲染的耗时不代表独立显卡游戏性能。

## 构建与回归范围

当前 Linux 环境使用 rustc 及本项目 Cargo 构建缓存中的依赖编译游戏和测试程序，未从空缓存重建全部依赖。通过 `voyage::` 筛选的测试有 1082 项通过，0 项失败，8 项默认忽略。其余模块有 754 项通过，0 项失败，12 项默认忽略。两组使用同一个测试程序分别执行。默认忽略项未计入通过数。

测试 inertial_save_restores_cockpit_before_first_tick 验证读档后首帧前的地速误差低于 0.002 m/s。对接训练目标在锁定时中心距 72.142 m，相对速度 0.0477 m/s。错过点火的独立测试覆盖单节点延期和停用过时的多节点任务。没有进行真实空间站、远程双人公网联机或长时间设备故障测试。

可在同一渲染会话中依次查看七个场景。目录须包含四个同版本快照，输出目录须存在。

```sh
STARFORGE_FLIGHT_SERIES=/tmp/flight STARFORGE_FLIGHT_REPLAY=/tmp/flight/orbit.json \
STARFORGE_AFCS_TAB=1 STARFORGE_VOYAGE_SHOT=/tmp/orbit.png cargo run -- --voyage earth
```

## 曲率驱动四视角实机截图

在同一段起飞回放中依次记录正后、斜后、侧面和俯视画面。只调整追尾相机，驱动负荷仍取自飞控。四张图片记录连续时刻，文件名依次为 `stern.png`、`quarter.png`、`profile.png` 和 `above.png`。请使用单独的输出目录。

```sh
mkdir -p /tmp/drive-log /tmp/drive-shots
STARFORGE_FLIGHT_LOG=/tmp/drive-log cargo test voyage::dynamics::tests::fleet -- --nocapture
STARFORGE_DRIVE_SERIES=1 STARFORGE_FLIGHT_REPLAY=/tmp/drive-log/ascent.json \
STARFORGE_VOYAGE_SHOT=/tmp/drive-shots/stern.png cargo run -- --voyage earth
```
