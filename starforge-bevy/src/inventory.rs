//! Player inventory — port of the inventory semantics in js/player.js.

use std::path::Path;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};

use horizon_core::provenance::{
    Actor, Cause, Destroy, Flush, Held, Loaded, Location, MintSource, Origin, Sink, StackId,
    Transaction,
};

use crate::data;

static NEXT_STACK_SEQ: AtomicU64 = AtomicU64::new(1);
static MINTED_TX_COUNT: AtomicU64 = AtomicU64::new(0);
static TRANSFER_TX_COUNT: AtomicU64 = AtomicU64::new(0);
static DESTROY_TX_COUNT: AtomicU64 = AtomicU64::new(0);
static TX_TICK: AtomicU64 = AtomicU64::new(1);
static PROVENANCE_SINK: OnceLock<Arc<dyn Sink>> = OnceLock::new();

/// Open and attach the live `horizon-antidupe` WAL provenance sink (`mode = "alert"`).
/// Safe to call once at startup after `horizon_antidupe::install()`.
pub fn init_provenance_wal() -> bool {
    if PROVENANCE_SINK.get().is_some() {
        return true;
    }
    let dir = Path::new("saves/antidupe");
    let _ = std::fs::create_dir_all(dir);
    let _ = std::fs::create_dir_all("logs");
    let cfg = "[antidupe]\nenabled = true\nmode = \"alert\"\ntrack = \"all\"\ninstance = 1\nflush_ms = 1000\nlog = \"logs/antidupe.log\"\n";
    match horizon_core::provenance::load(cfg, dir) {
        Loaded::Active(sink) => {
            let _ = PROVENANCE_SINK.set(sink);
            true
        }
        _ => false,
    }
}

/// Allocate a fresh monotonic `horizon-core::provenance::StackId` raw value.
/// Reserves from the live `horizon-antidupe` WAL sink when active.
#[inline]
pub fn next_stack_id() -> u64 {
    if let Some(sink) = PROVENANCE_SINK.get() {
        let range = sink.reserve(1);
        NEXT_STACK_SEQ.fetch_add(1, Ordering::Relaxed);
        return StackId::new(1, range.start).raw();
    }
    let seq = NEXT_STACK_SEQ.fetch_add(1, Ordering::Relaxed);
    StackId::new(1, seq).raw()
}

/// Total number of provenance stack IDs allocated this session.
#[inline]
pub fn allocated_stack_count() -> u64 {
    NEXT_STACK_SEQ.load(Ordering::Relaxed).saturating_sub(1)
}

/// Returns `(wal_active, allocated_stacks, mint_tx, transfer_tx, destroy_tx, alert_count)`.
pub fn provenance_stats() -> (bool, u64, u64, u64, u64, usize) {
    let (active, alerts) = if let Some(sink) = PROVENANCE_SINK.get() {
        let mut buf = Vec::new();
        sink.alerts(&mut buf);
        (true, buf.len())
    } else {
        (false, 0)
    };
    (
        active,
        allocated_stack_count(),
        MINTED_TX_COUNT.load(Ordering::Relaxed),
        TRANSFER_TX_COUNT.load(Ordering::Relaxed),
        DESTROY_TX_COUNT.load(Ordering::Relaxed),
        alerts,
    )
}

/// Flush the live WAL provenance sink on save or shutdown.
pub fn flush_provenance(why: Flush) {
    if let Some(sink) = PROVENANCE_SINK.get() {
        sink.flush(why);
    }
}

fn emit_inventory_mint(slot_idx: usize, item: &str, count: i32, stack_id: u64) {
    MINTED_TX_COUNT.fetch_add(1, Ordering::Relaxed);
    if let Some(sink) = PROVENANCE_SINK.get() {
        let tick = TX_TICK.fetch_add(1, Ordering::Relaxed);
        let held = [Held {
            at: Location::PlayerSlot {
                player: 1,
                slot: slot_idx as u16,
            },
            id: StackId::from_raw(stack_id),
            item: Arc::from(item),
            count: count.max(0) as u32,
            max: data::item_by_key(item)
                .map(|i| i.stack.max(1) as u32)
                .unwrap_or(250),
            origin: Origin::Fresh,
        }];
        let tx = Transaction::new(
            tick,
            Actor::Player {
                uuid: 1,
                creative: false,
                op: 0,
            },
            Cause::Pickup,
        )
        .closed(true)
        .after(&held)
        .mint(MintSource::BlockBreak);
        let _ = sink.transaction(&tx);
    }
}

fn emit_inventory_destroy(slot_idx: usize, item: &str, count: i32, stack_id: Option<u64>) {
    DESTROY_TX_COUNT.fetch_add(1, Ordering::Relaxed);
    if let Some(sink) = PROVENANCE_SINK.get() {
        let tick = TX_TICK.fetch_add(1, Ordering::Relaxed);
        let id = stack_id.map(StackId::from_raw).unwrap_or(StackId::NONE);
        let held = [Held {
            at: Location::PlayerSlot {
                player: 1,
                slot: slot_idx as u16,
            },
            id,
            item: Arc::from(item),
            count: count.max(0) as u32,
            max: data::item_by_key(item)
                .map(|i| i.stack.max(1) as u32)
                .unwrap_or(250),
            origin: Origin::Kept,
        }];
        let tx = Transaction::new(
            tick,
            Actor::Player {
                uuid: 1,
                creative: false,
                op: 0,
            },
            Cause::Destroy(Destroy::Used),
        )
        .closed(true)
        .before(&held)
        .destroyed(&held);
        let _ = sink.transaction(&tx);
    }
}

/// Record a factory machine item transfer into the live `horizon-antidupe` WAL.
pub fn record_factory_transfer(pos: [i32; 3], item: &str, count: i32) {
    TRANSFER_TX_COUNT.fetch_add(1, Ordering::Relaxed);
    if let Some(sink) = PROVENANCE_SINK.get() {
        let tick = TX_TICK.fetch_add(1, Ordering::Relaxed);
        let sid = StackId::from_raw(next_stack_id());
        let held = [Held {
            at: Location::Block {
                dim: 0,
                pos,
                slot: 0,
            },
            id: sid,
            item: Arc::from(item),
            count: count.max(1) as u32,
            max: data::item_by_key(item)
                .map(|i| i.stack.max(1) as u32)
                .unwrap_or(250),
            origin: Origin::Fresh,
        }];
        let tx = Transaction::new(tick, Actor::Server, Cause::Tick)
            .closed(true)
            .after(&held)
            .mint(MintSource::Smelt);
        let _ = sink.transaction(&tx);
    }
}

/// Record a dismantled factory machine item refund into the live WAL.
pub fn record_factory_refund(items: &[(String, i32)]) {
    if items.is_empty() {
        return;
    }
    TRANSFER_TX_COUNT.fetch_add(items.len() as u64, Ordering::Relaxed);
    if let Some(sink) = PROVENANCE_SINK.get() {
        for (slot_idx, (item, count)) in items.iter().enumerate() {
            if *count <= 0 {
                continue;
            }
            let tick = TX_TICK.fetch_add(1, Ordering::Relaxed);
            let sid = StackId::from_raw(next_stack_id());
            let held = [Held {
                at: Location::PlayerSlot {
                    player: 1,
                    slot: slot_idx as u16,
                },
                id: sid,
                item: Arc::from(item.as_str()),
                count: (*count).max(1) as u32,
                max: data::item_by_key(item)
                    .map(|i| i.stack.max(1) as u32)
                    .unwrap_or(250),
                origin: Origin::Fresh,
            }];
            let tx = Transaction::new(
                tick,
                Actor::Player {
                    uuid: 1,
                    creative: false,
                    op: 0,
                },
                Cause::Pickup,
            )
            .closed(true)
            .after(&held)
            .mint(MintSource::BlockBreak);
            let _ = sink.transaction(&tx);
        }
    }
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Slot {
    pub item: String,
    pub n: i32,
    /// Optional monotonic provenance `StackId` (from `horizon-provenance`) for anti-dupe tracking.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stack_id: Option<u64>,
}

pub const INV_SLOTS: usize = 36;
pub const HOTBAR: usize = 9;

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Inventory {
    pub slots: Vec<Option<Slot>>,
}

impl Default for Inventory {
    fn default() -> Self {
        Self {
            slots: vec![None; INV_SLOTS],
        }
    }
}

impl Inventory {
    pub fn count_item(&self, item: &str) -> i32 {
        self.slots
            .iter()
            .flatten()
            .filter(|s| s.item == item)
            .map(|s| s.n.max(0))
            .fold(0, |total, n| total.saturating_add(n))
    }

    /// Normalize data loaded from disk to the fixed-size inventory shape.
    pub fn from_slots(slots: Vec<Option<Slot>>) -> Self {
        Self::from_slots_with_capacity(slots, INV_SLOTS)
    }

    /// Normalize a variable-size container without rearranging valid saved slots.
    pub fn from_slots_with_capacity(slots: Vec<Option<Slot>>, capacity: usize) -> Self {
        let mut inventory = Self {
            slots: vec![None; capacity],
        };
        let mut overflow = Vec::new();
        for (index, slot) in slots.into_iter().take(capacity).enumerate() {
            if let Some(mut slot) = slot
                && slot.n > 0
                && let Some(item) = data::item_by_key(&slot.item)
            {
                let count = slot.n.min(1_000_000);
                slot.n = count.min(item.stack);
                if count > slot.n {
                    overflow.push(Slot {
                        item: slot.item.clone(),
                        n: count - slot.n,
                        stack_id: None,
                    });
                }
                inventory.slots[index] = Some(slot);
            }
        }
        // Reserve every saved slot before redistributing oversized stacks.
        for slot in overflow {
            inventory.add_item(&slot.item, slot.n);
        }
        inventory
    }

    /// Add items; merges into partial stacks (oldest first), then empty slots.
    /// Returns the number actually added.
    pub fn add_item(&mut self, item: &str, n: i32) -> i32 {
        if n <= 0 {
            return 0;
        }
        let max_stack = data::item_by_key(item).map(|i| i.stack).unwrap_or(250);
        let mut remaining = n;
        // partial stacks first
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if remaining <= 0 {
                break;
            }
            if let Some(s) = slot
                && s.item == item
            {
                let current = s.n.max(0).min(max_stack);
                let add = (max_stack - current).min(remaining);
                if add > 0 {
                    s.n = current + add;
                    let sid = *s.stack_id.get_or_insert_with(next_stack_id);
                    emit_inventory_mint(idx, item, add, sid);
                    remaining -= add;
                }
            }
        }
        // empty slots
        for (idx, slot) in self.slots.iter_mut().enumerate() {
            if remaining <= 0 {
                break;
            }
            if slot.is_none() {
                let add = max_stack.min(remaining);
                let sid = next_stack_id();
                *slot = Some(Slot {
                    item: item.to_string(),
                    n: add,
                    stack_id: Some(sid),
                });
                emit_inventory_mint(idx, item, add, sid);
                remaining -= add;
            }
        }
        n - remaining
    }

    /// Remove up to n of an item from the tail backwards; returns true if enough existed.
    pub fn remove_item(&mut self, item: &str, n: i32) -> bool {
        if n < 0 {
            return false;
        }
        if n == 0 {
            return true;
        }
        if self.count_item(item) < n {
            return false;
        }
        let mut remaining = n;
        for i in (0..self.slots.len()).rev() {
            if remaining <= 0 {
                break;
            }
            if let Some(s) = &mut self.slots[i]
                && s.item == item
            {
                let take = s.n.max(0).min(remaining);
                let sid = s.stack_id;
                s.n -= take;
                remaining -= take;
                if s.n <= 0 {
                    self.slots[i] = None;
                }
                emit_inventory_destroy(i, item, take, sid);
            }
        }
        true
    }

    /// Remove up to `n` from one exact slot and return what was removed.
    pub fn take_from_slot(&mut self, index: usize, n: i32) -> Option<Slot> {
        if n <= 0 {
            return None;
        }
        let slot = self.slots.get_mut(index)?;
        let current = slot.as_mut()?;
        let take = current.n.max(0).min(n);
        if take <= 0 {
            return None;
        }
        let item = current.item.clone();
        let sid = current.stack_id;
        current.n -= take;
        if current.n <= 0 {
            *slot = None;
        }
        emit_inventory_destroy(index, &item, take, sid);
        Some(Slot {
            item,
            n: take,
            stack_id: sid,
        })
    }

    pub fn has_items(&self, costs: &[(&str, i32)]) -> bool {
        let mut totals = std::collections::HashMap::<&str, i32>::new();
        for (item, n) in costs {
            if *n < 0 {
                return false;
            }
            let total = totals.entry(item).or_default();
            let Some(sum) = total.checked_add(*n) else {
                return false;
            };
            *total = sum;
        }
        totals
            .into_iter()
            .all(|(item, n)| self.count_item(item) >= n)
    }

    pub fn pay_items(&mut self, costs: &[(&str, i32)]) -> bool {
        if !self.has_items(costs) {
            return false;
        }
        for (item, n) in costs {
            self.remove_item(item, *n);
        }
        true
    }

    /// Sort storage slots 9..36 only (merge & compact), hotbar untouched.
    pub fn sort_storage(&mut self) {
        if self.slots.len() <= HOTBAR {
            return;
        }
        let mut totals: Vec<(String, i32, Option<u64>)> = Vec::new();
        let storage_end = self.slots.len().min(INV_SLOTS);
        for s in self.slots[HOTBAR..storage_end].iter().flatten() {
            if let Some(t) = totals.iter_mut().find(|(item, _, _)| *item == s.item) {
                t.1 = t.1.saturating_add(s.n);
                if t.2.is_none() {
                    t.2 = s.stack_id;
                }
            } else {
                totals.push((s.item.clone(), s.n, s.stack_id));
            }
        }
        // A malformed legacy or modded oversized stack can require more
        // slots than storage has. Keep the original stacks intact in that case.
        let slots_needed: usize = totals
            .iter()
            .map(|(item, count, _)| {
                let cap = data::item_by_key(item).map_or(250, |i| i.stack).max(1);
                ((*count).max(0) as usize).div_ceil(cap as usize)
            })
            .sum();
        if slots_needed > storage_end - HOTBAR {
            return;
        }
        let mut idx = HOTBAR;
        for (item, mut n, mut first_sid) in totals {
            let max_stack = data::item_by_key(&item).map_or(250, |i| i.stack).max(1);
            while n > 0 {
                let take = n.min(max_stack);
                let sid = first_sid.take().unwrap_or_else(next_stack_id);
                self.slots[idx] = Some(Slot {
                    item: item.clone(),
                    n: take,
                    stack_id: Some(sid),
                });
                n -= take;
                idx += 1;
                if idx >= storage_end {
                    break;
                }
            }
        }
        self.slots[idx..storage_end].fill(None);
    }

    /// Capacity remaining for an item.
    pub fn room_for(&self, item: &str) -> i32 {
        let max_stack = data::item_by_key(item).map(|i| i.stack).unwrap_or(250);
        let mut room: i32 = 0;
        for s in &self.slots {
            match s {
                Some(s) if s.item == item => {
                    room = room.saturating_add((max_stack - s.n.max(0)).max(0))
                }
                None => room = room.saturating_add(max_stack),
                _ => {}
            }
        }
        room
    }
}

/// Leaf plugin: inventory data/logic; plugin form keeps the 'everything is a
/// plugin' contract uniform (a pick-up system could live here later).
pub struct InventoryPlugin;

impl bevy::prelude::Plugin for InventoryPlugin {
    fn build(&self, _app: &mut bevy::prelude::App) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn storage_sort_preserves_oversized_legacy_stacks_if_the_split_would_overflow() {
        let mut inventory = Inventory::default();
        inventory.slots[HOTBAR] = Some(Slot {
            item: "iron".into(),
            n: i32::MAX,
            stack_id: Some(17),
        });
        inventory.slots[HOTBAR + 1] = Some(Slot {
            item: "copper".into(),
            n: 1,
            stack_id: Some(18),
        });
        let before = inventory.slots.clone();
        inventory.sort_storage();
        assert_eq!(inventory.slots, before);
    }

    #[test]
    fn payment_aggregates_duplicate_costs_and_is_atomic() {
        let mut inventory = Inventory::default();
        inventory.add_item("iron", 5);
        let before = inventory.slots.clone();
        assert!(!inventory.pay_items(&[("iron", 3), ("iron", 3)]));
        assert_eq!(inventory.slots, before);
        assert!(!inventory.pay_items(&[("iron", i32::MAX), ("iron", 1)]));
        assert_eq!(inventory.slots, before);
        assert!(inventory.pay_items(&[("iron", 2), ("iron", 3)]));
        assert_eq!(inventory.count_item("iron"), 0);
    }

    #[test]
    fn loaded_inventory_preserves_hotbar_and_storage_layout() {
        let mut slots = vec![None; INV_SLOTS];
        slots[2] = Some(Slot {
            item: "iron".into(),
            n: 3,
            stack_id: None,
        });
        slots[8] = Some(Slot {
            item: "copper".into(),
            n: 5,
            stack_id: None,
        });
        slots[INV_SLOTS - 1] = Some(Slot {
            item: "iron".into(),
            n: 7,
            stack_id: None,
        });

        let inventory = Inventory::from_slots(slots.clone());
        assert_eq!(inventory.slots, slots);
        // Character loading normalizes once while reading and again at spawn.
        assert_eq!(Inventory::from_slots(inventory.slots).slots, slots);
    }

    #[test]
    fn loaded_cargo_preserves_slot_layout() {
        let mut slots = vec![None; 48];
        slots[10] = Some(Slot {
            item: "iron".into(),
            n: 3,
            stack_id: None,
        });
        slots[47] = Some(Slot {
            item: "iron".into(),
            n: 7,
            stack_id: None,
        });

        let inventory = Inventory::from_slots_with_capacity(slots.clone(), 48);
        assert_eq!(inventory.slots, slots);
    }

    #[test]
    fn loaded_slots_sanitize_without_displacing_valid_stacks() {
        let max_stack = data::item_by_key("iron").unwrap().stack;
        let copper = Some(Slot {
            item: "copper".into(),
            n: 5,
            stack_id: None,
        });
        let inventory = Inventory::from_slots_with_capacity(
            vec![
                Some(Slot {
                    item: "iron".into(),
                    n: max_stack + 3,
                    stack_id: None,
                }),
                copper.clone(),
                Some(Slot {
                    item: "iron".into(),
                    n: 0,
                    stack_id: None,
                }),
                Some(Slot {
                    item: "carbon".into(),
                    n: -1,
                    stack_id: None,
                }),
                Some(Slot {
                    item: "unknown_item".into(),
                    n: 10,
                    stack_id: None,
                }),
            ],
            6,
        );

        assert_eq!(inventory.slots.len(), 6);
        assert_eq!(inventory.slots[1], copper);
        assert_eq!(inventory.count_item("iron"), max_stack + 3);
        assert_eq!(inventory.count_item("copper"), 5);
        for slot in inventory.slots.iter().flatten() {
            let item = data::item_by_key(&slot.item).unwrap();
            assert!(slot.n > 0 && slot.n <= item.stack);
        }
        assert_eq!(inventory.slots.iter().flatten().count(), 3);
    }

    #[test]
    fn variable_container_preserves_requested_capacity() {
        let inventory = Inventory::from_slots_with_capacity(
            vec![Some(Slot {
                item: "iron".into(),
                n: 3,
                stack_id: None,
            })],
            48,
        );
        assert_eq!(inventory.slots.len(), 48);
        assert_eq!(inventory.count_item("iron"), 3);
    }

    #[test]
    fn exact_slot_take_does_not_consume_other_stacks() {
        let mut inventory = Inventory {
            slots: vec![
                Some(Slot {
                    item: "iron".into(),
                    n: 2,
                    stack_id: None,
                }),
                Some(Slot {
                    item: "iron".into(),
                    n: 5,
                    stack_id: None,
                }),
            ],
        };
        let taken = inventory.take_from_slot(0, 1).unwrap();
        assert_eq!(taken.n, 1);
        assert_eq!(inventory.slots[0].as_ref().map(|slot| slot.n), Some(1));
        assert_eq!(inventory.slots[1].as_ref().map(|slot| slot.n), Some(5));
    }
}
