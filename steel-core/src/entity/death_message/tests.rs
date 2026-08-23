use std::sync::Arc;

use steel_registry::{init_vanilla_registry, vanilla_damage_types};
use text_components::content::Content;

use crate::entity::combat_tracker::{CombatContext, CombatTracker, FallLocation};
use crate::entity::{Entity as _, EntityOwnership, SharedEntity};
use crate::player::Player;
use crate::test_support::{TestPlayerBuilder, fresh_test_world};
use crate::world::World;

use super::*;

/// Returns the translation key and argument count of a death message.
fn translation(message: &TextComponent) -> (String, usize) {
    match &message.content {
        Content::Translate(translated) => (
            translated.key.to_string(),
            translated.args.as_ref().map_or(0, |args| args.len()),
        ),
        _ => panic!("a death message is always a translated component"),
    }
}

/// A world holding one victim, ready to be handed a combat log.
fn victim(key: &'static str) -> (Arc<World>, Arc<Player>) {
    init_vanilla_registry();
    let world = fresh_test_world(key);
    let victim = TestPlayerBuilder::new(Arc::clone(&world), "Victim", 1).build();
    (world, victim)
}

/// Registers a player with the world so damage sources can resolve it by id.
fn register(world: &Arc<World>, player: &Arc<Player>) {
    let entity: SharedEntity = player.clone();
    world
        .entity_manager()
        .add_live_entity(entity, EntityOwnership::External)
        .expect("a fresh test player registers cleanly");
}

/// A hit with no fall context, from a living attacker.
fn from_attacker(tick_count: i32) -> CombatContext {
    CombatContext {
        tick_count,
        alive: true,
        fall_distance: 0.0,
        fall_location: None,
        source_is_living: true,
    }
}

#[test]
fn an_empty_log_falls_back_to_the_generic_message() {
    let (world, player) = victim("death_message_generic");
    let tracker = CombatTracker::default();

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.attack.generic");
    assert_eq!(args, 1, "only the victim is named");
}

#[test]
fn a_kill_by_another_player_names_the_killer() {
    let (world, player) = victim("death_message_player_attack");
    let killer = TestPlayerBuilder::new(Arc::clone(&world), "Killer", 2).build();
    register(&world, &killer);

    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK)
            .with_causing_entity(killer.id())
            .with_direct_entity(killer.id()),
        20.0,
        from_attacker(0),
    );

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.attack.player");
    assert_eq!(args, 2, "victim and killer are both named");
}

#[test]
fn an_unattended_fall_names_where_it_started() {
    let (world, player) = victim("death_message_fall_accident");

    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::FALL),
        20.0,
        CombatContext {
            fall_distance: 20.0,
            fall_location: Some(FallLocation::Ladder),
            ..from_attacker(0)
        },
    );

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.fell.accident.ladder");
    assert_eq!(args, 1);
}

#[test]
fn a_fall_after_a_shove_credits_the_attacker() {
    let (world, player) = victim("death_message_fall_assist");
    let shover = TestPlayerBuilder::new(Arc::clone(&world), "Shover", 2).build();
    register(&world, &shover);

    let mut tracker = CombatTracker::default();
    // The shove that started the fall.
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::PLAYER_ATTACK)
            .with_causing_entity(shover.id())
            .with_direct_entity(shover.id()),
        2.0,
        from_attacker(0),
    );
    // The landing, twenty blocks down, with nobody to blame directly.
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::FALL),
        20.0,
        CombatContext {
            fall_distance: 20.0,
            source_is_living: false,
            ..from_attacker(20)
        },
    );

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.fell.assist");
    assert_eq!(args, 2, "victim and the entity that shoved them");
}

#[test]
fn a_fall_nobody_caused_reports_only_the_victim() {
    let (world, player) = victim("death_message_fall_killer");

    let mut tracker = CombatTracker::default();
    // A hit big enough to be the significant entry, but with no attacker at all.
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::CACTUS),
        6.0,
        CombatContext {
            fall_location: Some(FallLocation::Water),
            source_is_living: false,
            ..from_attacker(0)
        },
    );
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::FALL),
        20.0,
        CombatContext {
            fall_distance: 1.0,
            source_is_living: false,
            ..from_attacker(20)
        },
    );

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.fell.killer");
    assert_eq!(args, 1);
}

#[test]
fn drowning_with_no_attacker_uses_the_plain_key() {
    let (world, player) = victim("death_message_drown");

    let mut tracker = CombatTracker::default();
    tracker.record_damage(
        &DamageSource::environment(&vanilla_damage_types::DROWN),
        20.0,
        CombatContext {
            source_is_living: false,
            ..from_attacker(0)
        },
    );

    let (key, args) = translation(&death_message(&tracker, &world, player.as_ref()));
    assert_eq!(key, "death.attack.drown");
    assert_eq!(args, 1);
}
