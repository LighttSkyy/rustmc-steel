//! Shared consumable-item behaviour: starting a consumption, the effects and
//! sounds emitted while consuming, and what happens when it completes.
//!
//! Mirrors vanilla's `Consumable` component and the `FoodProperties` listener.

use std::sync::Arc;

use steel_registry::data_components::components::Consumable;
use steel_registry::data_components::vanilla_components::{CONSUMABLE, FOOD, ItemUseAnimation};
use steel_registry::item_stack::ItemStack;
use steel_registry::sound_event::SoundEventHolder;
use steel_registry::sound_events;
use steel_registry::stat::vanilla_stat_types;

use crate::behavior::{InteractionResult, UseItemContext};
use crate::entity::consume_effects::apply_consume_effect;
use crate::entity::{Entity, LivingEntity};
use crate::player::Player;
use crate::world::World;

/// Vanilla `Consumable.canConsume`: only food is refused, and only when the
/// player is full.
#[must_use]
pub fn can_consume(user: &Player, stack: &ItemStack) -> bool {
    let Some(food) = stack.get(FOOD) else {
        return true;
    };
    user.can_eat(food.can_always_eat())
}

/// Vanilla `Consumable.startConsuming`.
pub fn start_consuming(consumable: &Consumable, context: &mut UseItemContext) -> InteractionResult {
    let stack = context
        .inv
        .with_item(|item| item.copy_with_count(item.count()));
    if !can_consume(context.player, &stack) {
        return InteractionResult::Fail;
    }

    if consumable.consume_ticks() > 0 {
        context.player.start_using_item(context.hand);
        return InteractionResult::Consume;
    }

    // Instant consumables never enter the use animation, so they resolve here.
    context.inv.with_item(|item| {
        on_consume(consumable, item, context.world, context.player);
    });
    InteractionResult::Consume
}

/// Vanilla `Consumable.onConsume`: applies the item's effects, then shrinks it.
pub fn on_consume(
    consumable: &Consumable,
    stack: &mut ItemStack,
    world: &Arc<World>,
    user: &dyn LivingEntity,
) {
    emit_particles_and_sounds(consumable, user);

    if let Some(player) = user.as_player() {
        player.award_stat(&vanilla_stat_types::ITEM_USED, stack.item());
    }

    // Vanilla dispatches to every `ConsumableListener` component on the stack.
    // `FOOD` is the only one Steel models so far.
    if let Some(food) = stack.get(FOOD)
        && let Some(player) = user.as_player()
    {
        player
            .food_data
            .lock()
            .eat_food(food.nutrition(), food.saturation());
        let pitch = 0.9 + rand::random::<f32>() * 0.1;
        world.play_sound_at(
            &sound_events::ENTITY_PLAYER_BURP,
            player.sound_source(),
            player.position(),
            0.5,
            pitch,
            None,
        );
    }

    for effect in consumable.on_consume_effects() {
        apply_consume_effect(effect, world, user);
    }

    // TODO: Vanilla emits GameEvent.EAT / GameEvent.DRINK here; Steel has no
    // vibration listeners for them yet.
    stack.shrink(1);
}

/// Vanilla `Consumable.shouldEmitParticlesAndSounds`: chewing noises start a
/// short way into the animation and repeat every four ticks.
#[must_use]
pub fn should_emit_particles_and_sounds(consumable: &Consumable, remaining_ticks: i32) -> bool {
    let consume_ticks = consumable.consume_ticks();
    let used_for_ticks = consume_ticks - remaining_ticks;
    let wait_ticks = (consume_ticks as f32 * 0.21875) as i32;
    used_for_ticks > wait_ticks && remaining_ticks % 4 == 0
}

/// Vanilla `Consumable.emitParticlesAndSounds`.
///
/// The item particles are client-local in vanilla (`Level.addParticle`), so
/// only the sound needs sending.
pub fn emit_particles_and_sounds(consumable: &Consumable, user: &dyn LivingEntity) {
    let drinking = consumable.animation() == ItemUseAnimation::Drink;
    // Vanilla rolls the eating volume even while drinking, then ignores it.
    let eat_volume = if rand::random::<bool>() { 0.5 } else { 1.0 };
    let volume = if drinking { 0.5 } else { eat_volume };
    let pitch = if drinking {
        0.9 + rand::random::<f32>() * 0.1
    } else {
        // Vanilla's `random.triangle(1.0, 0.2)`.
        1.0 + (rand::random::<f32>() - rand::random::<f32>()) * 0.2
    };

    let SoundEventHolder::Registry(sound) = consumable.sound() else {
        // TODO: Support direct sound holders once sound playback can send them.
        return;
    };
    user.play_sound(sound, volume, pitch);
}

/// Emits the periodic consuming feedback from the item-use tick.
pub fn tick_consuming(stack: &ItemStack, user: &dyn LivingEntity, remaining_ticks: i32) {
    let Some(consumable) = stack.get(CONSUMABLE) else {
        return;
    };
    if should_emit_particles_and_sounds(consumable, remaining_ticks) {
        emit_particles_and_sounds(consumable, user);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use steel_registry::{init_vanilla_registry, items::Item, vanilla_items, vanilla_mob_effects};
    use steel_utils::types::GameType;

    use super::*;
    use crate::test_support::{TestPlayerBuilder, fresh_test_world};

    /// A survival player with an empty stomach, ready to eat.
    fn hungry_player(key: &'static str) -> (Arc<World>, Arc<Player>) {
        init_vanilla_registry();
        let world = fresh_test_world(key);
        let player = TestPlayerBuilder::new(Arc::clone(&world), "Eater", 1).build();
        player.restore_game_modes(GameType::Survival, None);
        player.set_client_loaded(true);
        {
            let mut food = player.food_data.lock();
            food.food_level = 6;
            food.saturation_level = 0.0;
        }
        (world, player)
    }

    /// Eats one `item` the way finishing the use animation does.
    fn eat(world: &Arc<World>, player: &Player, item: &'static Item) {
        let mut stack = ItemStack::new(item);
        let Some(consumable) = stack.get(CONSUMABLE).cloned() else {
            panic!("{} should carry a consumable component", item.key);
        };
        on_consume(&consumable, &mut stack, world, player);
        assert!(stack.is_empty(), "one eaten item should leave nothing");
    }

    #[test]
    fn a_golden_apple_gives_vanilla_absorption_and_regeneration() {
        let (world, player) = hungry_player("consume_golden_apple");

        eat(&world, &player, &vanilla_items::GOLDEN_APPLE);

        let Some(absorption) = player.mob_effect(vanilla_mob_effects::ABSORPTION) else {
            panic!("a golden apple should grant absorption");
        };
        assert_eq!(absorption.amplifier(), 0);
        assert_eq!(absorption.duration(), 2400);

        let Some(regeneration) = player.mob_effect(vanilla_mob_effects::REGENERATION) else {
            panic!("a golden apple should grant regeneration");
        };
        assert_eq!(regeneration.amplifier(), 1);
        assert_eq!(regeneration.duration(), 100);
    }

    #[test]
    fn an_enchanted_golden_apple_gives_all_four_effects() {
        let (world, player) = hungry_player("consume_enchanted_golden_apple");

        eat(&world, &player, &vanilla_items::ENCHANTED_GOLDEN_APPLE);

        let Some(absorption) = player.mob_effect(vanilla_mob_effects::ABSORPTION) else {
            panic!("an enchanted golden apple should grant absorption");
        };
        assert_eq!(absorption.amplifier(), 3);
        assert!(player.has_mob_effect(vanilla_mob_effects::REGENERATION));
        assert!(player.has_mob_effect(vanilla_mob_effects::RESISTANCE));
        assert!(player.has_mob_effect(vanilla_mob_effects::FIRE_RESISTANCE));
    }

    #[test]
    fn eating_restores_hunger_and_saturation() {
        let (world, player) = hungry_player("consume_restores_hunger");

        eat(&world, &player, &vanilla_items::GOLDEN_APPLE);

        let food = player.food_data.lock();
        // A golden apple is worth four hunger and 9.6 saturation, clamped to
        // the new hunger level.
        assert_eq!(food.food_level, 10);
        assert!((food.saturation_level - 9.6).abs() < 1.0e-4);
    }

    #[test]
    fn a_full_player_refuses_ordinary_food_but_not_a_golden_apple() {
        let (_world, player) = hungry_player("consume_full_player");
        {
            let mut food = player.food_data.lock();
            food.food_level = 20;
            food.saturation_level = 20.0;
        }

        assert!(!can_consume(
            &player,
            &ItemStack::new(&vanilla_items::BREAD)
        ));
        // Golden apples carry `can_always_eat`.
        assert!(can_consume(
            &player,
            &ItemStack::new(&vanilla_items::GOLDEN_APPLE)
        ));
    }
}
