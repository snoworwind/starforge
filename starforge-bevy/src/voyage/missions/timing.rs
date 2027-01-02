//! Pencil work on the historical reception log. Never edits a flight clock.
#[derive(Default)]
pub struct Worksheet(pub [bool; 4]);

pub const SEGMENTS: [(&str, u32); 4] = [
    ("红脉冲    土星至地球", 4200),
    ("红脉冲    土星台排队", 480),
    ("红脉冲    海王星至土星", 11848),
    ("绿脉冲    海王星直达地球", 14551),
];
pub fn utc(t: u32) -> String {
    format!("{:02}:{:02}:{:02}", t / 3600, t / 60 % 60, t % 60)
}
impl Worksheet {
    pub fn readings(&self) -> [u32; 2] {
        let mut t = [12 * 3600 + 35 * 60 + 28, 12 * 3600 + 8 * 60 + 31];
        for (i, (_, dt)) in SEGMENTS.iter().enumerate() {
            if self.0[i] {
                t[usize::from(i == 3)] -= dt;
            }
        }
        t
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn queue_delay_alone_reverses_the_inferred_order() {
        let mut w = Worksheet::default();
        for mask in 0..16 {
            w.0 = std::array::from_fn(|i| mask & (1 << i) != 0);
            let [red, green] = w.readings();
            assert_eq!(
                red,
                45328 - (mask & 1) * 4200 - ((mask >> 1) & 1) * 480 - ((mask >> 2) & 1) * 11848
            );
            assert_eq!(green, 43711 - (mask >> 3) * 14551);
        }
        assert_eq!(w.readings().map(utc), ["08:00:00", "08:06:00"]);
        w.0[1] = false;
        assert_eq!(w.readings().map(utc), ["08:08:00", "08:06:00"]);
    }
}
