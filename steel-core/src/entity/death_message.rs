//! Death messages built from a living entity's combat log.
//!
//! Mirrors vanilla `CombatTracker.getDeathMessage` and
//! `DamageSource.getLocalizedDeathMessage`.

use steel_registry::damage_type::DeathMessageType;
use steel_registry::data_components::vanilla_components::CUSTOM_NAME;
use steel_registry::vanilla_damage_type_tags;
use text_components::interactivity::{ClickEvent, HoverEvent};
use text_components::translation::TranslatedMessage;
use text_components::{Modifier as _, TextComponent};

use crate::behavior::ITEM_BEHAVIORS;
use crate::inventory::equipment::EquipmentSlot;
use crate::world::World;

use super::combat_tracker::{CombatEntry, CombatTracker};
use super::damage::DamageSource;
use super::{LivingEntity, SharedEntity};

/// The bug report vanilla links from the bed/anchor explosion message.
const INTENTIONAL_GAME_DESIGN_LINK: &str = "https://bugs.mojang.com/browse/MCPE-28723";

/// Builds the death message for `victim` from its combat log.
///
/// Mirrors vanilla `CombatTracker.getDeathMessage`.
#[must_use]
pub fn death_message(
    tracker: &CombatTracker,
    world: &World,
    victim: &(impl LivingEntity + ?Sized),
) -> TextComponent {
    let Some(killing_blow) = tracker.killing_blow() else {
        return translated("death.attack.generic", vec![victim.display_name()]);
    };

    let killing_source = &killing_blow.source;
    let message_type = killing_source.damage_type.death_message_type;

    if message_type == DeathMessageType::FallVariants
        && let Some(knock_off) = tracker.most_significant_fall()
    {
        return fall_message(world, victim, knock_off, killing_source);
    }

    if message_type == DeathMessageType::IntentionalGameDesign {
        let base = format!("death.attack.{}", killing_source.damage_type.message_id);
        let link = TextComponent::plain("[")
            .add_child(
                translated(&format!("{base}.link"), Vec::new())
                    .click_event(ClickEvent::open_url(INTENTIONAL_GAME_DESIGN_LINK))
                    .hover_event(HoverEvent::show_text(TextComponent::plain("MCPE-28723"))),
            )
            .add_child(TextComponent::plain("]"));
        return translated(
            &format!("{base}.message"),
            vec![victim.display_name(), link],
        );
    }

    localized_death_message(world, victim, killing_source)
}

/// Builds the message for a fall the victim was knocked into.
///
/// Mirrors vanilla `CombatTracker.getFallMessage`.
fn fall_message(
    world: &World,
    victim: &(impl LivingEntity + ?Sized),
    knock_off: &CombatEntry,
    killing_source: &DamageSource,
) -> TextComponent {
    let knock_off_source = &knock_off.source;
    if knock_off_source.is(&vanilla_damage_type_tags::DamageTypeTag::IS_FALL)
        || knock_off_source
            .is(&vanilla_damage_type_tags::DamageTypeTag::ALWAYS_MOST_SIGNIFICANT_FALL)
    {
        let location = knock_off
            .fall_location
            .unwrap_or(super::combat_tracker::FallLocation::Generic);
        return translated(location.language_key(), vec![victim.display_name()]);
    }

    let killer = causing_entity(world, killing_source);
    let killer_name = killer.as_ref().map(|entity| entity.display_name());
    let attacker = causing_entity(world, knock_off_source);
    let attacker_name = attacker.as_ref().map(|entity| entity.display_name());

    match (attacker_name, killer_name) {
        (Some(attacker_name), killer_name) if Some(&attacker_name) != killer_name.as_ref() => {
            assisted_fall_message(
                victim,
                attacker.as_ref(),
                attacker_name,
                "death.fell.assist.item",
                "death.fell.assist",
            )
        }
        (_, Some(killer_name)) => assisted_fall_message(
            victim,
            killer.as_ref(),
            killer_name,
            "death.fell.finish.item",
            "death.fell.finish",
        ),
        (_, None) => translated("death.fell.killer", vec![victim.display_name()]),
    }
}

/// Picks the plain or `.item` variant of an assisted-fall message.
///
/// Mirrors vanilla `CombatTracker.getMessageForAssistedFall`.
fn assisted_fall_message(
    victim: &(impl LivingEntity + ?Sized),
    attacker: Option<&SharedEntity>,
    attacker_name: TextComponent,
    key_with_item: &str,
    key_without_item: &str,
) -> TextComponent {
    match attacker.and_then(named_main_hand_item) {
        Some(item_name) => translated(
            key_with_item,
            vec![victim.display_name(), attacker_name, item_name],
        ),
        None => translated(key_without_item, vec![victim.display_name(), attacker_name]),
    }
}

/// Builds the message a damage source names for its victim.
///
/// Mirrors vanilla `DamageSource.getLocalizedDeathMessage`.
fn localized_death_message(
    world: &World,
    victim: &(impl LivingEntity + ?Sized),
    source: &DamageSource,
) -> TextComponent {
    let key = format!("death.attack.{}", source.damage_type.message_id);

    if source.causing_entity_id.is_none() && source.direct_entity_id.is_none() {
        return match kill_credit(world, victim) {
            Some(killer) => translated(
                &format!("{key}.player"),
                vec![victim.display_name(), killer.display_name()],
            ),
            None => translated(&key, vec![victim.display_name()]),
        };
    }

    let named_entity = causing_entity(world, source).or_else(|| {
        source
            .direct_entity_id
            .and_then(|id| world.get_entity_by_id(id))
    });
    let Some(named_entity) = named_entity else {
        // The attacker left the world before the message was built.
        return translated(&key, vec![victim.display_name()]);
    };
    let name = named_entity.display_name();

    // Vanilla only looks at the causing entity's held item, never the direct one.
    let held = causing_entity(world, source)
        .as_ref()
        .and_then(named_main_hand_item);
    match held {
        Some(item_name) => translated(
            &format!("{key}.item"),
            vec![victim.display_name(), name, item_name],
        ),
        None => translated(&key, vec![victim.display_name(), name]),
    }
}

/// Returns the entity ultimately responsible for a damage source.
fn causing_entity(world: &World, source: &DamageSource) -> Option<SharedEntity> {
    source
        .causing_entity_id
        .and_then(|entity_id| world.get_entity_by_id(entity_id))
}

/// Returns the attacker's main-hand item name, but only when it is renamed.
///
/// Vanilla shows the `.item` message variant only for a stack carrying
/// `minecraft:custom_name`.
fn named_main_hand_item(attacker: &SharedEntity) -> Option<TextComponent> {
    let attacker = attacker.as_living_entity()?;
    let mut name = None;
    attacker.with_equipment_slot(EquipmentSlot::MainHand, &mut |stack| {
        if !stack.is_empty() && stack.get(CUSTOM_NAME).is_some() {
            name = Some(ITEM_BEHAVIORS.display_name(stack));
        }
    });
    name
}

/// Returns the entity vanilla credits with the kill.
///
/// Mirrors vanilla `LivingEntity.getKillCredit`.
#[must_use]
pub fn kill_credit(world: &World, victim: &(impl LivingEntity + ?Sized)) -> Option<SharedEntity> {
    if let Some(uuid) = victim.last_hurt_by_player_uuid() {
        return world.get_entity_by_uuid(&uuid);
    }
    victim.last_hurt_by_mob()
}

/// Shorthand for a translated component with positional arguments.
fn translated(key: &str, args: Vec<TextComponent>) -> TextComponent {
    TranslatedMessage {
        key: key.to_owned().into(),
        fallback: None,
        args: if args.is_empty() {
            None
        } else {
            Some(args.into_boxed_slice())
        },
    }
    .component()
}

#[cfg(test)]
mod tests;
