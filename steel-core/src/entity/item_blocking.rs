//! Damage math for vanilla's `blocks_attacks` item component.
//!
//! Only the pure rules live here. The world-facing parts of blocking — the
//! block sound, item wear, and the counter-knockback — stay on `LivingEntity`,
//! next to the damage pipeline that calls them.

use steel_registry::data_components::components::{
    BlocksAttacks, DamageReduction, ItemDamageFunction,
};

use super::damage::DamageSource;
use crate::inventory::equipment::EquipmentSlot;
use steel_utils::types::InteractionHand;

/// Equipment slot a hand draws its item from.
#[must_use]
pub const fn hand_slot(hand: InteractionHand) -> EquipmentSlot {
    match hand {
        InteractionHand::MainHand => EquipmentSlot::MainHand,
        InteractionHand::OffHand => EquipmentSlot::OffHand,
    }
}

/// Ticks of item use that must elapse before the item blocks anything.
///
/// Vanilla `BlocksAttacks.blockDelayTicks`.
#[must_use]
pub fn block_delay_ticks(blocks_attacks: &BlocksAttacks) -> i32 {
    (blocks_attacks.block_delay_seconds() * 20.0).round() as i32
}

/// Damage a single reduction rule absorbs.
///
/// Vanilla `BlocksAttacks.DamageReduction.resolve`. `angle` is the horizontal
/// angle in radians between where the blocker looks and where the damage comes
/// from.
fn resolve_reduction(
    reduction: &DamageReduction,
    source: &DamageSource,
    dealt_damage: f32,
    angle: f64,
) -> f32 {
    if angle > f64::from(reduction.horizontal_blocking_angle().to_radians()) {
        return 0.0;
    }

    if let Some(damage_types) = reduction.damage_types()
        && !damage_types.contains(source.damage_type)
    {
        return 0.0;
    }

    reduction
        .factor()
        .mul_add(dealt_damage, reduction.base())
        .clamp(0.0, dealt_damage)
}

/// Damage the whole component absorbs from one hit.
///
/// Vanilla `BlocksAttacks.resolveBlockedDamage`.
#[must_use]
pub fn resolve_blocked_damage(
    blocks_attacks: &BlocksAttacks,
    source: &DamageSource,
    dealt_damage: f32,
    angle: f64,
) -> f32 {
    let blocked: f32 = blocks_attacks
        .damage_reductions()
        .iter()
        .map(|reduction| resolve_reduction(reduction, source, dealt_damage, angle))
        .sum();
    blocked.clamp(0.0, dealt_damage)
}

/// Durability the blocking item loses for absorbing `blocked_damage`.
///
/// Vanilla `BlocksAttacks.ItemDamageFunction.apply`.
#[must_use]
pub fn blocking_item_damage(item_damage: ItemDamageFunction, blocked_damage: f32) -> i32 {
    if blocked_damage < item_damage.threshold() {
        return 0;
    }

    item_damage
        .factor()
        .mul_add(blocked_damage, item_damage.base())
        .floor() as i32
}

/// Cooldown ticks applied when an attack disables blocking, e.g. an axe hit.
///
/// Vanilla `BlocksAttacks.disableBlockingForTicks`.
#[must_use]
pub fn disable_blocking_ticks(blocks_attacks: &BlocksAttacks, base_seconds: f32) -> i32 {
    let seconds = base_seconds * blocks_attacks.disable_cooldown_scale();
    if seconds > 0.0 {
        (seconds * 20.0).round() as i32
    } else {
        0
    }
}

#[cfg(test)]
#[expect(
    clippy::float_cmp,
    reason = "the expected blocked amounts are exact by construction"
)]
mod tests {
    use std::f64::consts::PI;

    use steel_registry::data_components::components::{
        BlocksAttacks, DamageReduction, ItemDamageFunction,
    };
    use steel_registry::vanilla_damage_types;

    use super::super::damage::DamageSource;
    use super::{block_delay_ticks, blocking_item_damage, resolve_blocked_damage};

    fn shield_like(reductions: Vec<DamageReduction>) -> BlocksAttacks {
        BlocksAttacks::new(
            0.25,
            1.0,
            reductions,
            ItemDamageFunction::new(3.0, 1.0, 1.0).expect("valid item damage function"),
            None,
            None,
            None,
        )
        .expect("valid blocks_attacks component")
    }

    fn player_attack() -> DamageSource {
        DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK)
    }

    #[test]
    fn blocks_nothing_outside_the_blocking_angle() {
        let component = shield_like(vec![DamageReduction::default_rule()]);
        let source = player_attack();

        // The default rule covers 90 degrees to either side, so a hit from
        // straight behind must get through untouched.
        assert_eq!(resolve_blocked_damage(&component, &source, 8.0, PI), 0.0);
        assert_eq!(resolve_blocked_damage(&component, &source, 8.0, 0.0), 8.0);
    }

    #[test]
    fn blocked_damage_never_exceeds_the_hit() {
        // Two rules that each fully absorb the hit must not stack into double
        // absorption; vanilla clamps the sum to the damage dealt.
        let rule = || DamageReduction::new(90.0, None, 0.0, 1.0).expect("valid damage reduction");
        let component = shield_like(vec![rule(), rule()]);

        assert_eq!(
            resolve_blocked_damage(&component, &player_attack(), 6.0, 0.0),
            6.0
        );
    }

    #[test]
    fn item_wear_starts_at_the_threshold() {
        let item_damage = ItemDamageFunction::new(3.0, 1.0, 1.0).expect("valid item damage");

        assert_eq!(blocking_item_damage(item_damage, 2.9), 0);
        assert_eq!(blocking_item_damage(item_damage, 3.0), 4);
    }

    #[test]
    fn block_delay_rounds_to_whole_ticks() {
        // A quarter-second shield delay is five ticks, not four.
        let component = shield_like(vec![DamageReduction::default_rule()]);
        assert_eq!(block_delay_ticks(&component), 5);
    }
}
