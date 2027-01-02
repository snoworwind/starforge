//! The staffed counter and K share the same stock, orders, ledger and save path.
use super::*;

pub(in crate::voyage) fn offer(log: &Journal, key: usize) -> (String, Option<Command>) {
    let b = log.ship.body;
    if b >= PORT_COUNT {
        return ("本站只转发航运情报。九座内网商港可装卸货物。".into(), None);
    }
    market::counter(log, key)
}

pub(in crate::voyage) fn task(log: &Journal) -> String {
    let o = &log.ops;
    if o.receipt {
        return "返舰后按 K，查收上一段航程的回执。".into();
    }
    if o.step == COUNT {
        return "首航测绘已经完成。请到 K 的经营页发行星图。".into();
    }
    format!(
        "第 {:02} 站   /   {}   ·   返舰按 K 查看目标",
        o.step + 1,
        o.chapter().title
    )
}

pub(in crate::voyage) fn report(log: &Journal) -> (&'static str, Option<Command>) {
    let b = log.ship.body;
    let bit = 1u64 << b;
    if log.ops.reports & bit != 0 {
        ("你的记录已进入本站星图。每颗天体只发一次首测奖。", None)
    } else if log.orbital & bit == 0 {
        ("到大厅尽头的蓝色观测窗按住 E 两秒，再来交付观测。", None)
    } else {
        (
            "1   提交本天体的轨道观测     +40 CR",
            Some(Command::Report(b)),
        )
    }
}
