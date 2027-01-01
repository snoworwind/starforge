//! Four concurrent casebooks. Evidence belongs to the voyage. Signing a
//! chapter changes only this book and the ship's shared accounts.
use super::*;

#[derive(Default, Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Book {
    pub step: usize,
    pub receipt: bool,
    pub choices: u16,
}

impl Book {
    pub fn page(&self, line: usize, step: usize) -> Chapter {
        cycles::episode(line, step, self.choices)
    }
    pub fn pick(&self, step: usize) -> usize {
        usize::from(self.choices & (1 << step) != 0)
    }
    pub fn valid(&self, log: &Journal, line: usize) -> bool {
        self.step <= cycles::LEN
            && (!self.receipt || self.step > 0)
            && self.choices >> self.step == 0
            && (0..self.step).all(|i| {
                let c = self.page(line, i);
                self.pick(i) < c.options.len() && missing(log, c.goals, default()).is_none()
            })
    }
    pub fn goal(&self, log: &Journal, line: usize) -> Option<Goal> {
        if self.receipt || self.step == cycles::LEN {
            return None;
        }
        next_stop(log, self.page(line, self.step).goals, default())
    }
    pub fn status(&self, line: usize) -> String {
        if self.receipt {
            return "查收回执".into();
        }
        if self.step == cycles::LEN {
            return "已结卷".into();
        }
        format!(
            "{:02} / {:02}   ·   {}",
            self.step + 1,
            cycles::LEN,
            self.page(line, self.step).title
        )
    }
}

pub(super) fn sign(log: &mut Journal, line: usize, step: usize, pick: usize) -> Option<String> {
    let book = log.ops.books.get(line)?;
    if step >= cycles::LEN || step != book.step || book.receipt || book.goal(log, line).is_some() {
        return None;
    }
    let c = book.page(line, step);
    let d = c.options.get(pick)?;
    let o = &mut log.ops;
    let b = &mut o.books[line];
    b.choices |= (pick as u16) << step;
    b.step += 1;
    b.receipt = true;
    o.focus = Focus::Book(line);
    o.credit(d.guild, c.pay);
    Some(String::new())
}

pub(super) fn read(log: &mut Journal, line: usize, step: usize) -> Option<String> {
    let book = log.ops.books.get_mut(line)?;
    if !book.receipt || book.step != step {
        return None;
    }
    book.receipt = false;
    log.ops.focus = if step == cycles::LEN {
        Focus::Off
    } else {
        Focus::Book(line)
    };
    Some(String::new())
}

// Stable catalogue slots. The site flag for Corsica predates this list.
pub(super) const OBS: usize = 2 * crate::voyage::PORT_COUNT;
pub(super) const SLOTS: usize = OBS + sites::TOTAL;
pub(super) fn objective(n: usize) -> Option<Goal> {
    if n < OBS {
        return Some(if n.is_multiple_of(2) {
            Signal(n / 2)
        } else {
            Spectrum(n / 2)
        });
    }
    (0..5)
        .flat_map(|b| (0..sites::count(b)).map(move |i| Array(b, i)))
        .nth(n - OBS)
}

impl Focus {
    pub(super) fn allowed(self, ops: &Operations) -> bool {
        match self {
            Self::Book(i) => ops
                .books
                .get(i)
                .is_some_and(|b| b.step < cycles::LEN || b.receipt),
            Self::Port(b) => b < crate::voyage::PORT_COUNT,
            Self::Field(n) => n < SLOTS,
            Self::Contract(g) => ops.orders.get(g).is_some_and(|o| o.quote.is_some()),
            Self::Freight => ops.unlocked(),
            _ => true,
        }
    }
}
