//! Unabridged fragments travel with the corresponding signed page. These
//! are optional to read. They never unlock a goal or alter the inquiry.
mod ground;
mod sky;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::voyage) struct Original {
    pub kind: &'static str,
    pub title: &'static str,
    pub lines: [&'static str; 3],
}

pub(super) fn supplement(line: usize, step: usize, choices: u16) -> Option<Original> {
    let signed = choices & ((2 << step) - 1);
    if line < 2 {
        ground::page(line, step, signed)
    } else {
        sky::page(line, step, signed)
    }
}

pub(super) fn original(step: usize, choices: u16) -> Option<Original> {
    if step >= super::COUNT {
        return None;
    }
    let c = super::chapter(step, choices);
    let note = [
        "新境开拓公约 · 母宇宙仍与我们通航。先遣站经虫洞分批运入。",
        "样品标签 · 月球静海，地表采集。严禁混入母宇宙样本。",
        "公约第二条 · 大型公共设施优先入轨。独立营地尊重原生生态。",
        "冷箱装载单 · 科学院留样与私人标本分格存放。",
        "测线备注 · 单点样品不能说明地层的变化。",
        "基准台凭证 · 木星台与天王星台分别保留原始时标。",
        "校时附件 · 比较时须采用同一时刻的历表。",
        "值班表 · 天线转向期间，收发队列继续计时。",
        "测距卡 · 红脉冲经过两条光路和一次等待。",
        "测距卡 · 直达信号无需等候天线转向。",
        "测绘规范 · 将发射时刻和到达时刻分列记录。",
        "母宇宙来函 · 我们把两幅地图贴在了教室后墙。",
    ][step];
    Some(Original {
        kind: "新境开拓局  /  首航原件",
        title: c.title,
        lines: [c.sender, c.result, note],
    })
}
