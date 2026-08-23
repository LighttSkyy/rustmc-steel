//! Picking the enchantments an item receives, vanilla's enchanting-table maths.
//!
//! Everything here is driven by a caller-supplied random source: the enchanting
//! table seeds it per player so its three offers stay stable until the player
//! enchants something, and the client must be able to predict them.

use steel_registry::data_components::vanilla_components::ENCHANTABLE;
use steel_registry::enchantment::{Enchantment, EnchantmentCost, EnchantmentRef};
use steel_registry::item_stack::ItemStack;
use steel_registry::vanilla_enchantment_tags::EnchantmentTag;
use steel_registry::vanilla_items;
use steel_registry::{REGISTRY, TaggedRegistryExt as _};
use steel_utils::random::Random;

/// Bookshelves beyond this many stop adding power.
const MAX_BOOKSHELVES: i32 = 15;

/// One offered enchantment and the level it would be applied at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EnchantmentInstance {
    /// The enchantment on offer.
    pub enchantment: EnchantmentRef,
    /// The level it would be applied at.
    pub level: u32,
}

/// Evaluates a cost curve at `level`, vanilla `Enchantment.Cost.calculate`.
const fn cost_at_level(cost: EnchantmentCost, level: u32) -> i32 {
    cost.base + cost.per_level_above_first * (level as i32 - 1)
}

/// Experience level cost shown in one of the table's three slots.
///
/// Mirrors vanilla `EnchantmentHelper.getEnchantmentCost`.
pub fn enchantment_cost(
    random: &mut impl Random,
    slot: usize,
    bookshelves: i32,
    stack: &ItemStack,
) -> i32 {
    if stack.get(ENCHANTABLE).is_none() {
        return 0;
    }

    let bookshelves = bookshelves.min(MAX_BOOKSHELVES);
    let base = random.next_i32_bounded(8)
        + 1
        + (bookshelves >> 1)
        + random.next_i32_bounded(bookshelves + 1);

    match slot {
        0 => (base / 3).max(1),
        1 => base * 2 / 3 + 1,
        _ => base.max(bookshelves * 2),
    }
}

/// The enchantments an enchanting table may offer, vanilla's
/// `#minecraft:in_enchanting_table` tag.
#[must_use]
pub fn enchanting_table_candidates() -> Vec<EnchantmentRef> {
    REGISTRY
        .enchantments
        .iter()
        .map(|(_, enchantment)| enchantment)
        .filter(|enchantment| {
            REGISTRY
                .enchantments
                .is_in_tag(enchantment, &EnchantmentTag::IN_ENCHANTING_TABLE)
        })
        .collect()
}

/// Every candidate that could land on `stack` at this power level.
///
/// Mirrors vanilla `EnchantmentHelper.getAvailableEnchantmentResults`: books
/// accept everything, other items only their primary enchantments, and each
/// enchantment contributes the highest level whose cost window contains `power`.
#[must_use]
pub fn available_enchantment_results(
    power: i32,
    stack: &ItemStack,
    candidates: &[EnchantmentRef],
) -> Vec<EnchantmentInstance> {
    let is_book = stack.is(&vanilla_items::BOOK);

    candidates
        .iter()
        .copied()
        .filter(|enchantment| is_book || enchantment.is_primary_item(stack.item()))
        .filter_map(|enchantment| level_for_power(enchantment, power))
        .collect()
}

/// Highest level of `enchantment` whose cost window contains `power`.
fn level_for_power(enchantment: EnchantmentRef, power: i32) -> Option<EnchantmentInstance> {
    (1..=enchantment.max_level).rev().find_map(|level| {
        let within_window = power >= cost_at_level(enchantment.min_cost, level)
            && power <= cost_at_level(enchantment.max_cost, level);
        within_window.then_some(EnchantmentInstance { enchantment, level })
    })
}

/// Picks the enchantments an item gets for `enchantment_cost` levels.
///
/// Mirrors vanilla `EnchantmentHelper.selectEnchantment`, including the
/// enchantability spread, the ±15% jitter and the halving loop that decides
/// whether a second and third enchantment come along.
pub fn select_enchantments(
    random: &mut impl Random,
    stack: &ItemStack,
    enchantment_cost: i32,
    candidates: &[EnchantmentRef],
) -> Vec<EnchantmentInstance> {
    let mut results = Vec::new();
    let Some(enchantable) = stack.get(ENCHANTABLE) else {
        return results;
    };

    let enchantability = enchantable.value();
    let mut power = enchantment_cost
        + 1
        + random.next_i32_bounded(enchantability / 4 + 1)
        + random.next_i32_bounded(enchantability / 4 + 1);
    let jitter = (random.next_f32() + random.next_f32() - 1.0) * 0.15;
    power = ((power as f32).mul_add(jitter, power as f32).round() as i32).max(1);

    let mut candidates = available_enchantment_results(power, stack, candidates);
    if candidates.is_empty() {
        return results;
    }

    if let Some(picked) = take_weighted(random, &mut candidates) {
        results.push(picked);
    }

    while random.next_i32_bounded(50) <= power {
        if let Some(last) = results.last() {
            retain_compatible(&mut candidates, *last);
        }
        if candidates.is_empty() {
            break;
        }

        if let Some(picked) = take_weighted(random, &mut candidates) {
            results.push(picked);
        }
        power /= 2;
    }

    results
}

/// Drops every candidate that clashes with `picked`.
fn retain_compatible(candidates: &mut Vec<EnchantmentInstance>, picked: EnchantmentInstance) {
    candidates
        .retain(|candidate| Enchantment::are_compatible(picked.enchantment, candidate.enchantment));
}

/// Weighted pick, vanilla `WeightedRandom.getRandomItem`.
fn take_weighted(
    random: &mut impl Random,
    candidates: &mut [EnchantmentInstance],
) -> Option<EnchantmentInstance> {
    let total_weight: i32 = candidates
        .iter()
        .map(|candidate| candidate.enchantment.weight as i32)
        .sum();
    if total_weight <= 0 {
        return None;
    }

    let mut roll = random.next_i32_bounded(total_weight);
    candidates
        .iter()
        .find(|candidate| {
            roll -= candidate.enchantment.weight as i32;
            roll < 0
        })
        .copied()
}

#[cfg(test)]
mod tests {
    use steel_registry::{init_vanilla_registry, vanilla_items};
    use steel_utils::random::legacy_random::LegacyRandom;

    use super::*;

    fn diamond_sword() -> ItemStack {
        init_vanilla_registry();
        ItemStack::new(&vanilla_items::DIAMOND_SWORD)
    }

    #[test]
    fn first_slot_never_offers_below_one_level() {
        let stack = diamond_sword();

        // Without bookshelves the raw roll can land below three, and vanilla
        // still charges one level rather than zero.
        for seed in 0..64 {
            let mut random = LegacyRandom::from_seed(seed);
            assert!(enchantment_cost(&mut random, 0, 0, &stack) >= 1);
        }
    }

    #[test]
    fn third_slot_scales_with_bookshelves() {
        let stack = diamond_sword();

        // The last slot is floored at twice the bookshelf count, so a full ring
        // of fifteen always offers thirty levels.
        for seed in 0..64 {
            let mut random = LegacyRandom::from_seed(seed);
            assert_eq!(enchantment_cost(&mut random, 2, 15, &stack), 30);
        }
    }

    #[test]
    fn bookshelves_past_fifteen_add_nothing() {
        let stack = diamond_sword();

        for seed in 0..32 {
            let mut capped = LegacyRandom::from_seed(seed);
            let mut over = LegacyRandom::from_seed(seed);
            assert_eq!(
                enchantment_cost(&mut capped, 2, 15, &stack),
                enchantment_cost(&mut over, 2, 64, &stack)
            );
        }
    }

    #[test]
    fn unenchantable_items_cost_nothing() {
        init_vanilla_registry();
        let mut random = LegacyRandom::from_seed(1);
        let stack = ItemStack::new(&vanilla_items::STONE);

        assert_eq!(enchantment_cost(&mut random, 2, 15, &stack), 0);
    }

    #[test]
    fn offers_are_stable_for_a_seed() {
        let stack = diamond_sword();

        // The table shows the same three offers until the player enchants, so
        // the same seed must reproduce the same picks exactly.
        let mut first = LegacyRandom::from_seed(42);
        let mut second = LegacyRandom::from_seed(42);
        assert_eq!(
            select_enchantments(&mut first, &stack, 30, &enchanting_table_candidates()),
            select_enchantments(&mut second, &stack, 30, &enchanting_table_candidates())
        );
    }

    #[test]
    fn picked_enchantments_never_clash() {
        let stack = diamond_sword();

        for seed in 0..128 {
            let mut random = LegacyRandom::from_seed(seed);
            let picked =
                select_enchantments(&mut random, &stack, 30, &enchanting_table_candidates());
            for (index, first) in picked.iter().enumerate() {
                for second in &picked[index + 1..] {
                    assert!(
                        Enchantment::are_compatible(first.enchantment, second.enchantment),
                        "{:?} and {:?} cannot sit on the same item",
                        first.enchantment.key,
                        second.enchantment.key
                    );
                }
            }
        }
    }
}
