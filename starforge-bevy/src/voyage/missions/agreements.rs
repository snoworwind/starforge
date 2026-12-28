//! Long-term clients are a consequence of signed chapters, never another
//! mutable unlock or a retroactive change to a signed contract.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Client {
    Field(usize, usize),
    Radio(usize),
    Goods(usize, usize),
}
use Client::*;

pub(super) fn offer(line: usize, step: usize, pick: usize) -> Option<Client> {
    let choices = match (line, step) {
        (0, 1) => [Field(2, 1), Field(2, 2)],
        (0, 4) => [Field(3, 0), Field(4, 1)],
        (1, 1) => [Field(0, 1), Field(0, 2)],
        (1, 4) => [Field(3, 1), Field(1, 2)],
        (2, 2) => [Radio(5), Radio(7)],
        (2, 5) => [Radio(8), Radio(4)],
        (3, 0) => [Goods(3, 0), Goods(0, 0)],
        (3, 4) => [Goods(2, 2), Goods(4, 2)],
        _ => return None,
    };
    choices.get(pick).copied()
}
impl Client {
    pub(super) fn label(self) -> String {
        match self {
            Field(b, i) => format!("{}复采 +6 CR", sites::get(b, i).label),
            Radio(b) => format!("{}测距 +6 CR", BODIES[b].name),
            Goods(b, i) => format!("{}收{} +2 CR/箱", BODIES[b].name, market::GOODS[i]),
        }
    }
}
impl Operations {
    pub(super) fn clients(&self, line: usize) -> impl Iterator<Item = Client> + '_ {
        let book = &self.books[line];
        (0..cycles::LEN).filter_map(move |step| offer(line, step, book.pick(step)))
    }
    pub(super) fn partner_pay(&self, g: usize, goals: &[Goal]) -> u32 {
        if self.orders[g].delivered < contracts::BOOK {
            return 0;
        }
        let lines = match g {
            0 => 2..3,
            1 => 0..2,
            _ => return 0,
        };
        let count = lines
            .filter(|&line| self.books[line].step == cycles::LEN)
            .flat_map(|line| self.clients(line))
            .filter(|c| match *c {
                Field(b, i) => goals.contains(&Revisit(b, i)),
                Radio(b) => goals.contains(&Repeat(b)),
                _ => false,
            })
            .count();
        6 * count.min(2) as u32
    }
    pub(super) fn return_rate(&self, b: usize, i: usize) -> u32 {
        2 * u32::from(
            self.books[3].step == cycles::LEN && self.clients(3).any(|c| c == Goods(b, i)),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_choice_retains_one_and_only_one_client_even_at_maximum_reputation() {
        for line in 0..4 {
            for bits in 0..256u16 {
                let mut o = Operations {
                    rep: [20; 3],
                    ..Default::default()
                };
                o.orders
                    .iter_mut()
                    .for_each(|ord| ord.delivered = contracts::BOOK);
                o.books[line].choices = bits;
                for step in 0..cycles::LEN {
                    for pick in 0..2 {
                        let Some(client) = offer(line, step, pick) else {
                            continue;
                        };
                        let pay = |o: &Operations| match client {
                            Field(b, i) => o.partner_pay(1, &[Revisit(b, i)]),
                            Radio(b) => o.partner_pay(0, &[Repeat(b)]),
                            Goods(b, i) => o.return_rate(b, i),
                        };
                        o.books[line].step = 7;
                        assert_eq!(pay(&o), 0);
                        o.books[line].step = 8;
                        assert_eq!(
                            pay(&o),
                            if pick != o.books[line].pick(step) {
                                0
                            } else if line == 3 {
                                2
                            } else {
                                6
                            }
                        );
                    }
                }
                assert_eq!(o.clients(line).count(), 2);
            }
        }
    }
}
