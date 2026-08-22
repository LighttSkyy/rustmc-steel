//! Applies the effects a consumable item carries, vanilla's `ConsumeEffect`
//! implementations under `world/item/consume_effects`.

use steel_registry::consume_effect::{
    ApplyStatusEffectsConsumeEffect, ClearAllStatusEffectsConsumeEffect, ConsumeEffectData,
    PlaySoundConsumeEffect, RemoveStatusEffectsConsumeEffect, TeleportRandomlyConsumeEffect,
};
use steel_registry::mob_effect::instance::MobEffectInstance as ComponentMobEffect;
use steel_registry::sound_event::SoundEventHolder;

use super::living_base::MobEffectInstance;
use super::living_entity::LivingEntity;
use crate::world::World;

/// Applies one consume effect to `user`.
///
/// Returns whether the effect changed anything, matching the boolean vanilla's
/// `ConsumeEffect.apply` returns.
pub fn apply_consume_effect(
    effect: &ConsumeEffectData,
    world: &World,
    user: &dyn LivingEntity,
) -> bool {
    if let Some(apply_effects) = effect.downcast_ref::<ApplyStatusEffectsConsumeEffect>() {
        return apply_status_effects(apply_effects, user);
    }

    if let Some(remove_effects) = effect.downcast_ref::<RemoveStatusEffectsConsumeEffect>() {
        return remove_status_effects(remove_effects, user);
    }

    if effect
        .downcast_ref::<ClearAllStatusEffectsConsumeEffect>()
        .is_some()
    {
        return user.living_base().remove_all_mob_effects();
    }

    if let Some(play_sound) = effect.downcast_ref::<PlaySoundConsumeEffect>() {
        return play_consume_sound(play_sound, world, user);
    }

    if effect
        .downcast_ref::<TeleportRandomlyConsumeEffect>()
        .is_some()
    {
        // TODO: Chorus fruit needs `LivingEntity.randomTeleport`, which Steel
        // does not have yet. Nothing else uses this effect in vanilla.
        return false;
    }

    false
}

/// Vanilla `ApplyStatusEffectsConsumeEffect.apply`.
fn apply_status_effects(
    apply_effects: &ApplyStatusEffectsConsumeEffect,
    user: &dyn LivingEntity,
) -> bool {
    if rand::random::<f32>() >= apply_effects.probability() {
        return false;
    }

    let mut applied_any = false;
    for effect in apply_effects.effects() {
        applied_any |= user.add_mob_effect(to_runtime_effect(effect));
    }
    applied_any
}

/// Converts a component-declared effect into the runtime instance a living
/// entity stores.
///
/// Component data never carries a hidden effect — that only appears when a
/// stronger effect temporarily overrides a weaker one at runtime.
const fn to_runtime_effect(effect: &ComponentMobEffect) -> MobEffectInstance {
    MobEffectInstance::with_duration(effect.effect(), effect.duration(), effect.amplifier())
        .with_ambient(effect.ambient())
        .with_visible(effect.show_particles())
        .with_show_icon(effect.show_icon())
}

/// Vanilla `RemoveStatusEffectsConsumeEffect.apply`.
///
/// Vanilla walks the effect holder set; Steel's holder sets only answer
/// membership, so this walks the entity's active effects instead, which removes
/// exactly the same ones.
fn remove_status_effects(
    remove_effects: &RemoveStatusEffectsConsumeEffect,
    user: &dyn LivingEntity,
) -> bool {
    let active_effects = user.living_base().active_mob_effects();
    let mut removed_any = false;
    for active in active_effects {
        if remove_effects.effects().contains(active.effect()) {
            removed_any |= user.remove_mob_effect(active.effect());
        }
    }
    removed_any
}

/// Vanilla `PlaySoundConsumeEffect.apply`.
fn play_consume_sound(
    play_sound: &PlaySoundConsumeEffect,
    world: &World,
    user: &dyn LivingEntity,
) -> bool {
    let SoundEventHolder::Registry(sound) = play_sound.sound() else {
        // TODO: Support direct sound holders once sound playback can send them.
        return false;
    };

    world.play_sound(
        sound,
        user.sound_source(),
        user.block_position(),
        1.0,
        1.0,
        None,
    );
    true
}
